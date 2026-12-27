//! `hall engines` and `hall explain`: inspect and manage multi-provider
//! engines, API keys, and resolved role prompts without spending model usage.

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::{EnginesAction, EnginesArgs, ExplainArgs, KeyAction};
use crate::config::{Config, Role, Tool};
use crate::engine::{self, BUILTIN_API_PROVIDERS, keys, lookup_provider, probe_cli, resolve_role};
use crate::error::{HallError, Result};
use crate::output::{Render, Response};
use crate::repo::Repo;

#[derive(Debug, Serialize, JsonSchema)]
pub struct EnginesOut {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engines: Vec<EngineStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<RoleRoute>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EngineStatus {
    pub name: String,
    /// `cli`, `api`, or `custom`.
    pub kind: String,
    pub available: bool,
    pub detail: String,
    /// `read+write` or `read`.
    pub access: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RoleRoute {
    pub role: String,
    pub engine: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<f64>,
    pub timeout_secs: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct KeyEntry {
    pub provider: String,
    pub source: String,
    pub masked: String,
}

impl Render for EnginesOut {
    fn render(&self) -> String {
        let mut s = String::new();
        if let Some(d) = &self.detail {
            let _ = writeln!(s, "{d}");
        }
        if !self.engines.is_empty() {
            if let Some(v) = &self.vendor {
                let _ = writeln!(s, "Vendor profile: {v}\n");
            }
            let _ = writeln!(s, "Engines:");
            for e in &self.engines {
                let mark = if e.available { "✓" } else { "·" };
                let _ = writeln!(
                    s,
                    "  {mark} {:<14} {:<7} {:<11} {}",
                    e.name, e.kind, e.access, e.detail
                );
            }
        }
        if !self.roles.is_empty() {
            let _ = writeln!(s, "\nRoles:");
            for r in &self.roles {
                let fb = if r.fallbacks.is_empty() {
                    String::new()
                } else {
                    format!("  fallback: {}", r.fallbacks.join(", "))
                };
                let _ = writeln!(
                    s,
                    "  {:<10} {}:{}  ({}s){fb}",
                    r.role, r.engine, r.model, r.timeout_secs
                );
            }
        }
        if !self.keys.is_empty() {
            let _ = writeln!(s, "\nAPI keys:");
            for k in &self.keys {
                let _ = writeln!(s, "  {:<14} {}  ({})", k.provider, k.masked, k.source);
            }
        }
        s
    }
}

pub fn engines(cwd: &Path, a: EnginesArgs) -> Result<Response> {
    match a.action.unwrap_or(EnginesAction::List) {
        EnginesAction::List => list_engines(cwd),
        EnginesAction::Key { action } => handle_keys(cwd, action),
    }
}

fn load_config(cwd: &Path) -> Config {
    Repo::discover(cwd).map(|r| r.config).unwrap_or_default()
}

fn list_engines(cwd: &Path) -> Result<Response> {
    let config = load_config(cwd);
    let mut list = Vec::new();

    for (tool, name) in [
        (Tool::Claude, "claude"),
        (Tool::Antigravity, "antigravity"),
        (Tool::Codex, "codex"),
        (Tool::Gemini, "gemini"),
        (Tool::OpenCode, "opencode"),
    ] {
        let bin = tool.command();
        match probe_cli(&bin) {
            Some(ver) => list.push(EngineStatus {
                name: name.into(),
                kind: "cli".into(),
                available: true,
                detail: format!("{ver} ({bin})"),
                access: "read+write".into(),
            }),
            None => list.push(EngineStatus {
                name: name.into(),
                kind: "cli".into(),
                available: false,
                detail: format!("not found ({bin})"),
                access: "read+write".into(),
            }),
        }
    }

    // Custom subscription CLI adapters from `.hallmark.toml`.
    for (name, c) in &config.engines.custom {
        let found = !c.command.trim().is_empty() && probe_cli(&c.command).is_some();
        list.push(EngineStatus {
            name: name.clone(),
            kind: "custom".into(),
            available: found,
            detail: format!("{} (sandbox: {})", c.command, c.sandbox),
            access: if c.sandbox {
                "read+write".into()
            } else {
                "read".into()
            },
        });
    }

    // Built-in + configured direct API providers.
    let mut provider_names: Vec<String> = BUILTIN_API_PROVIDERS
        .iter()
        .map(|s| s.to_string())
        .collect();
    for k in config.engines.providers.keys() {
        if !provider_names.iter().any(|n| n.eq_ignore_ascii_case(k)) {
            provider_names.push(k.clone());
        }
    }
    for name in provider_names {
        if let Some(p) = lookup_provider(&name, &config) {
            let local = p.base_url.starts_with("http://127.0.0.1")
                || p.base_url.starts_with("http://localhost");
            let resolved_key = keys::resolve(&name, &p);
            let available = local || resolved_key.is_some();
            let detail = match resolved_key {
                Some((_, src)) => format!("{} (key: {src})", p.base_url),
                None if local => format!("{} (local endpoint)", p.base_url),
                None => format!(
                    "{} (set {} or `hall engines key set {name}`)",
                    p.base_url,
                    p.api_key_env.as_deref().unwrap_or("API key")
                ),
            };
            list.push(EngineStatus {
                name,
                kind: "api".into(),
                available,
                detail,
                access: "read".into(),
            });
        }
    }

    let roles: Vec<RoleRoute> = crate::budget::ROLES
        .iter()
        .map(|&r| {
            let res = resolve_role(&config, r);
            RoleRoute {
                role: res.role,
                engine: res.engine,
                model: res.model,
                effort: res.effort,
                max_usd: res.max_usd,
                timeout_secs: res.timeout_secs,
                fallbacks: res.fallbacks,
            }
        })
        .collect();

    let out = EnginesOut {
        action: "list".into(),
        vendor: config.engines.vendor.clone(),
        engines: list,
        roles,
        keys: Vec::new(),
        detail: None,
    };
    Ok(Response::new(
        out,
        vec![
            "hall explain reviewer".into(),
            "hall engines key list".into(),
            "hall config list engines".into(),
        ],
    ))
}

fn handle_keys(cwd: &Path, action: KeyAction) -> Result<Response> {
    let config = load_config(cwd);
    match action {
        KeyAction::List => {
            let stored = keys::load_all()?;
            let mut entries = Vec::new();
            for (provider, secret) in &stored {
                entries.push(KeyEntry {
                    provider: provider.clone(),
                    source: "store".into(),
                    masked: keys::mask(secret),
                });
            }
            // Also list active env-var keys for built-in and configured providers.
            let mut names: Vec<String> = BUILTIN_API_PROVIDERS
                .iter()
                .map(|s| s.to_string())
                .collect();
            for k in config.engines.providers.keys() {
                if !names.iter().any(|n| n.eq_ignore_ascii_case(k)) {
                    names.push(k.clone());
                }
            }
            for name in names {
                if let Some(p) = lookup_provider(&name, &config)
                    && let Some(env_var) = &p.api_key_env
                    && let Ok(v) = std::env::var(env_var)
                    && !v.trim().is_empty()
                {
                    entries.push(KeyEntry {
                        provider: name,
                        source: format!("env:{env_var}"),
                        masked: keys::mask(v.trim()),
                    });
                }
            }
            let detail = if entries.is_empty() {
                Some("No API keys configured yet.".into())
            } else {
                None
            };
            let out = EnginesOut {
                action: "key list".into(),
                vendor: None,
                engines: Vec::new(),
                roles: Vec::new(),
                keys: entries,
                detail,
            };
            Ok(Response::new(
                out,
                vec!["hall engines key set openai --stdin".into()],
            ))
        }
        KeyAction::Set {
            provider,
            value,
            stdin,
        } => {
            let secret = if stdin {
                let mut buf = String::new();
                std::io::stdin().read_to_string(&mut buf)?;
                buf.trim().to_string()
            } else if let Some(v) = value {
                v
            } else {
                return Err(HallError::usage(
                    "pass `--value <key>` or `--stdin` to store an API key",
                )
                .next([format!("hall engines key set {provider} --stdin")]));
            };
            keys::set(&provider, &secret)?;
            let masked = keys::mask(&secret);
            let out = EnginesOut {
                action: "key set".into(),
                vendor: None,
                engines: Vec::new(),
                roles: Vec::new(),
                keys: vec![KeyEntry {
                    provider: provider.to_ascii_lowercase(),
                    source: "store".into(),
                    masked: masked.clone(),
                }],
                detail: Some(format!("Stored API key for `{provider}` ({masked}).")),
            };
            Ok(Response::new(
                out,
                vec!["hall engines".into(), "hall engines key list".into()],
            ))
        }
        KeyAction::Unset { provider } => {
            let removed = keys::unset(&provider)?;
            let detail = if removed {
                format!("Removed stored API key for `{provider}`.")
            } else {
                format!("No stored API key for `{provider}`.")
            };
            let out = EnginesOut {
                action: "key unset".into(),
                vendor: None,
                engines: Vec::new(),
                roles: Vec::new(),
                keys: Vec::new(),
                detail: Some(detail),
            };
            Ok(Response::new(out, vec!["hall engines key list".into()]))
        }
    }
}

// --- `hall explain` ---------------------------------------------------------

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExplainOut {
    pub role: String,
    pub room: String,
    pub access: String,
    pub engine: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<f64>,
    pub timeout_secs: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<String>,
    pub sandbox_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
}

impl Render for ExplainOut {
    fn render(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "Role:     {} ({}, {})",
            self.role, self.room, self.access
        );
        let _ = writeln!(s, "Engine:   {}:{}", self.engine, self.model);
        if let Some(e) = &self.effort {
            let _ = writeln!(s, "Effort:   {e}");
        }
        let cap = self
            .max_usd
            .map(|u| format!("${u:.2}"))
            .unwrap_or_else(|| "none".into());
        let _ = writeln!(
            s,
            "Limits:   max_usd={cap} · timeout={}s",
            self.timeout_secs
        );
        if !self.fallbacks.is_empty() {
            let _ = writeln!(s, "Fallback: {}", self.fallbacks.join(" -> "));
        }
        let _ = writeln!(s, "Sandbox:  {}", self.sandbox_mode);
        if let Some(a) = &self.agent {
            let _ = writeln!(s, "Agent:    {a}");
        }
        if let Some(sc) = &self.schema {
            let _ = writeln!(s, "Schema:   {sc}");
        }
        if !self.rules.is_empty() {
            let _ = writeln!(s, "Rules:    {}", self.rules.join(", "));
        }
        if !self.skills.is_empty() {
            let _ = writeln!(s, "Skills:   {}", self.skills.join(", "));
        }
        if let Some(sp) = &self.system_prompt {
            let _ = writeln!(s, "\n--- System instructions ---\n{sp}");
        }
        s
    }
}

pub fn explain(cwd: &Path, a: ExplainArgs) -> Result<Response> {
    let role = parse_role(a.role.as_deref().unwrap_or("reviewer"))?;
    let repo = Repo::discover(cwd).ok();
    let config = repo.as_ref().map(|r| r.config.clone()).unwrap_or_default();
    let mut resolved = resolve_role(&config, role);
    if let Some(e) = a.engine {
        resolved.engine = e.trim().to_ascii_lowercase();
    }
    if let Some(m) = a.model {
        let (pe, pm) = engine::parse_model_spec(&m, &config);
        if let Some(e) = pe {
            resolved.engine = e;
        }
        resolved.model = pm;
    }

    let (agent, schema_name, read_only) = match role {
        Role::Reviewer => ("principal-engineer", Some("schemas/verdict.json"), true),
        Role::Fixer => ("fixer", Some("schemas/fix.json"), false),
        Role::Intake => ("intake", Some("schemas/plan.json"), true),
        Role::Librarian => ("librarian", Some("schemas/learnings.json"), true),
        Role::Builder => ("builder", None, false),
    };

    let skills = repo
        .as_ref()
        .and_then(|r| crate::assayer::base::Base::resolve(r, &r.config.base).ok())
        .map(|b| {
            let listing = crate::skills::list(&repo.as_ref().unwrap().main_root, &b.sha);
            listing
                .found
                .into_iter()
                .map(|(n, m)| format!("{n} ({})", m.as_str()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let system_prompt = if a.prompt {
        engine::render_agent_instructions(agent)
    } else {
        None
    };

    let out = ExplainOut {
        role: role.as_str().into(),
        room: role.room().into(),
        access: if read_only { "read" } else { "write" }.into(),
        engine: resolved.engine,
        model: resolved.model,
        effort: resolved.effort,
        max_usd: resolved.max_usd,
        timeout_secs: resolved.timeout_secs,
        fallbacks: resolved.fallbacks,
        sandbox_mode: format!("{:?}", config.sandbox.mode).to_ascii_lowercase(),
        agent: Some(agent.into()),
        schema: schema_name.map(String::from),
        rules: config.rules.clone(),
        skills,
        system_prompt,
    };
    Ok(Response::new(
        out,
        vec![
            "hall engines".into(),
            "hall explain reviewer --prompt".into(),
            "hall doctor --factory".into(),
        ],
    ))
}

fn parse_role(s: &str) -> Result<Role> {
    match s.trim().to_ascii_lowercase().as_str() {
        "reviewer" | "review" => Ok(Role::Reviewer),
        "fixer" | "fix" => Ok(Role::Fixer),
        "intake" | "lead" | "pm" => Ok(Role::Intake),
        "librarian" | "library" => Ok(Role::Librarian),
        "builder" | "build" => Ok(Role::Builder),
        other => Err(HallError::usage(format!(
            "unknown role `{other}`; use reviewer, fixer, intake, librarian, or builder"
        ))),
    }
}
