//! Multi-provider engine layer (ADR 0078): routes every headless run to a
//! subscription CLI (`claude`, `antigravity`, `codex`, `gemini`, `opencode`,
//! or a `[engines.custom.<name>]` adapter) or a direct API provider
//! (`openai`, `anthropic`, `google`, `openrouter`, `ollama`, `lmstudio`,
//! `vllm`, `xai`, `groq`, or `[engines.providers.<name>]`).
//!
//! Every engine writes Hallmark's standard trace lines (`system/init`,
//! `assistant`, `user`, `result`) and returns a [`RunOutcome`] with a
//! [`PrintResult`], so `hall trace`, budgets, the TUI, the web app, and the
//! Gazette work identically across all providers.

pub mod antigravity;
pub mod api;
pub mod check;
pub mod cli_adapters;
pub mod codex;
pub mod keys;
pub mod schema;

use std::collections::BTreeMap;
use std::path::Path;

use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use crate::config::{ApiKind, ApiProvider, Config, ModelTier, Role, Tool};
use crate::runner::{ClaudeRunner, RunOutcome, RunRequest, Runner};
use crate::usage::{ModelUsage, PrintResult, price_with_overrides};

/// Built-in engine names that do not require a `[engines.providers]` or
/// `[engines.custom]` entry.
pub const BUILTIN_CLI_ENGINES: &[&str] = &["claude", "antigravity", "codex", "gemini", "opencode"];

/// Built-in direct API provider aliases.
pub const BUILTIN_API_PROVIDERS: &[&str] = &[
    "anthropic",
    "openai",
    "google",
    "openrouter",
    "ollama",
    "lmstudio",
    "vllm",
    "xai",
    "groq",
];

/// A resolved engine + model + limits for one role.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedRole {
    pub role: String,
    pub engine: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<ModelTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<f64>,
    pub timeout_secs: u64,
    /// Legacy same-engine fallback model (`--fallback-model` on Claude).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    /// Ordered cross-provider fallback list (`engine:model` or `model`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<String>,
}

/// Splits `"engine:model"` into `(Some(engine), model)`, leaving bare models
/// (or OpenRouter-style `"openai/gpt-5"` without a leading engine) as
/// `(None, spec)`.
///
/// Only treats the prefix before `:` as an engine name when it looks like an
/// engine identifier (lowercase ASCII letters, digits, `-`, `_`) and is NOT a
/// local Ollama tag on a bare model like `llama3:8b` unless the left side is a
/// known engine or configured provider/custom engine.
pub fn parse_model_spec(spec: &str, config: &Config) -> (Option<String>, String) {
    let s = spec.trim();
    if let Some((left, right)) = s.split_once(':') {
        let engine = left.trim();
        let model = right.trim();
        if !engine.is_empty() && !model.is_empty() && is_known_engine(engine, config) {
            return (Some(engine.to_ascii_lowercase()), model.to_string());
        }
    }
    (None, s.to_string())
}

/// Whether `name` is a built-in engine, built-in API provider, or configured
/// in `[engines.providers]` / `[engines.custom]`.
pub fn is_known_engine(name: &str, config: &Config) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "api"
        || BUILTIN_CLI_ENGINES.contains(&lower.as_str())
        || BUILTIN_API_PROVIDERS.contains(&lower.as_str())
        || config
            .engines
            .providers
            .keys()
            .any(|k| k.eq_ignore_ascii_case(&lower))
        || config
            .engines
            .custom
            .keys()
            .any(|k| k.eq_ignore_ascii_case(&lower))
}

/// Default capability tier for a role (ADR 0078).
pub fn default_tier(role: Role) -> ModelTier {
    match role {
        Role::Reviewer | Role::Intake => ModelTier::Strong,
        Role::Fixer | Role::Builder => ModelTier::Standard,
        Role::Librarian => ModelTier::Fast,
    }
}

/// Maps a `(vendor, tier)` pair to `(engine, model, default_effort)`.
pub fn vendor_tier(
    vendor: &str,
    tier: ModelTier,
) -> Option<(&'static str, &'static str, Option<&'static str>)> {
    match (vendor.trim().to_ascii_lowercase().as_str(), tier) {
        ("claude" | "anthropic", ModelTier::Strong) => Some(("claude", "opus", Some("high"))),
        ("claude" | "anthropic", ModelTier::Standard) => Some(("claude", "sonnet", None)),
        ("claude" | "anthropic", ModelTier::Fast) => Some(("claude", "haiku", None)),

        ("google" | "gemini" | "antigravity", ModelTier::Strong) => {
            Some(("antigravity", "gemini-4-carbon-high", Some("high")))
        }
        ("google" | "gemini" | "antigravity", ModelTier::Standard) => {
            Some(("antigravity", "gemini-4-carbon-medium", None))
        }
        ("google" | "gemini" | "antigravity", ModelTier::Fast) => {
            Some(("antigravity", "gemini-3.8-flash-medium", None))
        }

        ("openai" | "codex", ModelTier::Strong) => Some(("codex", "gpt-5", Some("high"))),
        ("openai" | "codex", ModelTier::Standard) => Some(("codex", "gpt-5", None)),
        ("openai" | "codex", ModelTier::Fast) => Some(("codex", "gpt-5-mini", None)),

        _ => None,
    }
}

/// Resolves the effective engine, model, effort, budget, timeout, and fallback
/// chain for `role`.
///
/// Priority:
/// 1. `[roles.<role>]` overrides
/// 2. Legacy `[budget.<role>]` and `[budget] <role>_model` (when set or when
///    no vendor profile overrides it)
/// 3. `[engines] vendor` profile for the role's tier
pub fn resolve_role(config: &Config, role: Role) -> ResolvedRole {
    let re = config.roles.for_role(role);
    let b = &config.budget;
    let tier = re.and_then(|r| r.tier);
    let vendor = config.engines.vendor.as_deref();

    // Base (engine, model, effort) from vendor profile when set, else legacy
    // `[budget]` defaults (Claude).
    let (mut engine, mut model, mut effort) = if let Some(v) = vendor {
        let effective_tier = tier.unwrap_or_else(|| default_tier(role));
        if let Some((e, m, eff)) = vendor_tier(v, effective_tier) {
            (e.to_string(), m.to_string(), eff.map(String::from))
        } else {
            ("claude".to_string(), b.model(role), b.effort(role))
        }
    } else if let Some(t) = tier {
        let (e, m, eff) = vendor_tier("claude", t).unwrap_or(("claude", "sonnet", None));
        (e.to_string(), m.to_string(), eff.map(String::from))
    } else {
        ("claude".to_string(), b.model(role), b.effort(role))
    };

    // Legacy `[budget]` model override when it differs from default or carries
    // an explicit `engine:model` prefix.
    let legacy_model = b.model(role);
    let (legacy_eng, legacy_mod) = parse_model_spec(&legacy_model, config);
    if let Some(e) = legacy_eng {
        engine = e;
        model = legacy_mod;
    } else if vendor.is_none() && tier.is_none() {
        model = legacy_mod;
    }

    if let Some(eff) = b.effort(role) {
        effort = Some(eff);
    }

    // `[roles.<role>]` overrides win over both vendor profile and `[budget]`.
    if let Some(r) = re {
        if let Some(e) = &r.engine
            && !e.trim().is_empty()
        {
            let prev_engine = engine.clone();
            engine = e.trim().to_ascii_lowercase();
            // If no explicit model was set for this role, resolve a default
            // matching the chosen engine: direct API providers use their own
            // `default_model` (never CLI aliases like `opus`), while CLI
            // engines use their matching vendor tier table entry.
            if r.model.is_none() && engine != prev_engine {
                let effective_tier = tier.unwrap_or_else(|| default_tier(role));
                if let Some(prov) = lookup_provider(&engine, config)
                    && let Some(dm) = prov.default_model
                {
                    model = dm;
                } else if let Some((ve, m, eff)) = vendor_tier(&engine, effective_tier)
                    && ve == engine
                {
                    model = m.to_string();
                    if r.effort.is_none() && b.effort(role).is_none() {
                        effort = eff.map(String::from);
                    }
                }
            }
        }
        if let Some(m) = &r.model
            && !m.trim().is_empty()
        {
            let (parsed_e, parsed_m) = parse_model_spec(m, config);
            if let Some(pe) = parsed_e {
                engine = pe;
            }
            model = parsed_m;
        }
        if let Some(eff) = &r.effort {
            effort = Some(eff.clone());
        }
    }

    let max_usd = match re.and_then(|r| r.max_usd) {
        Some(crate::config::MaxUsd::Usd(u)) => Some(u),
        Some(crate::config::MaxUsd::None) => None,
        None => b.max_usd(role),
    };

    let timeout_secs = re
        .and_then(|r| r.timeout.as_deref())
        .and_then(crate::config::parse_duration)
        .unwrap_or_else(|| b.timeout_secs(role))
        .max(0) as u64;

    // Build fallback chain: role-specific fallbacks, legacy `[budget.<role>] fallback`,
    // then global `[engines] fallback`.
    let mut fallbacks = Vec::new();
    if let Some(r) = re {
        for f in &r.fallback {
            if !f.trim().is_empty() && !fallbacks.contains(f) {
                fallbacks.push(f.trim().to_string());
            }
        }
    }
    let legacy_fb = b.fallback(role);
    if let Some(fb) = &legacy_fb
        && !fb.trim().is_empty()
        && !fallbacks.contains(fb)
    {
        fallbacks.push(fb.trim().to_string());
    }
    for f in &config.engines.fallback {
        if !f.trim().is_empty() && !fallbacks.contains(f) {
            fallbacks.push(f.trim().to_string());
        }
    }

    // Only pass `--fallback-model` to `claude -p` when it targets the same
    // engine (bare model name or `claude:<model>`).
    let fallback_model = legacy_fb.and_then(|fb| {
        let (fe, fm) = parse_model_spec(&fb, config);
        if fe.is_none() || fe.as_deref() == Some(engine.as_str()) {
            Some(fm)
        } else {
            None
        }
    });

    ResolvedRole {
        role: role.as_str().into(),
        engine,
        model,
        tier,
        effort,
        max_usd,
        timeout_secs,
        fallback_model,
        fallbacks,
    }
}

/// Built-in default definitions for standard direct API providers.
pub fn lookup_provider(name: &str, config: &Config) -> Option<ApiProvider> {
    let lower = name.trim().to_ascii_lowercase();
    if let Some((_, p)) = config
        .engines
        .providers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(&lower))
    {
        return Some(p.clone());
    }
    match lower.as_str() {
        "anthropic" => Some(ApiProvider {
            kind: ApiKind::Anthropic,
            base_url: "https://api.anthropic.com".into(),
            api_key_env: Some("ANTHROPIC_API_KEY".into()),
            default_model: Some("claude-sonnet-4-5".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "openai" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "https://api.openai.com/v1".into(),
            api_key_env: Some("OPENAI_API_KEY".into()),
            default_model: Some("gpt-5".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "google" => Some(ApiProvider {
            kind: ApiKind::Gemini,
            base_url: "https://generativelanguage.googleapis.com".into(),
            api_key_env: Some("GEMINI_API_KEY".into()),
            default_model: Some("gemini-2.5-pro".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "openrouter" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "https://openrouter.ai/api/v1".into(),
            api_key_env: Some("OPENROUTER_API_KEY".into()),
            default_model: Some("anthropic/claude-sonnet-4.5".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "ollama" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "http://127.0.0.1:11434/v1".into(),
            api_key_env: None,
            default_model: Some("qwen2.5-coder:32b".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "lmstudio" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "http://127.0.0.1:1234/v1".into(),
            api_key_env: None,
            default_model: None,
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "vllm" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "http://127.0.0.1:8000/v1".into(),
            api_key_env: Some("VLLM_API_KEY".into()),
            default_model: None,
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "xai" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "https://api.x.ai/v1".into(),
            api_key_env: Some("XAI_API_KEY".into()),
            default_model: Some("grok-4".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        "groq" => Some(ApiProvider {
            kind: ApiKind::OpenaiCompatible,
            base_url: "https://api.groq.com/openai/v1".into(),
            api_key_env: Some("GROQ_API_KEY".into()),
            default_model: Some("llama-3.3-70b-versatile".into()),
            headers: BTreeMap::new(),
            max_turns: None,
        }),
        _ => None,
    }
}

/// Renders an embedded plugin agent file (`agents/<name>.md`) as plain system
/// instructions for non-Claude engines by stripping its YAML frontmatter.
pub fn render_agent_instructions(agent: &str) -> Option<String> {
    let bare = agent.rsplit(':').next().unwrap_or(agent);
    let rel = format!("agents/{bare}.md");
    let raw = crate::plugin::FILES
        .iter()
        .find(|(p, _)| *p == rel)
        .map(|(_, c)| *c)?;
    Some(strip_frontmatter(raw).trim().to_string())
}

/// Removes a leading `--- ... ---` YAML frontmatter block if present.
pub fn strip_frontmatter(text: &str) -> &str {
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        return &rest[end + 5..];
    }
    if let Some(rest) = trimmed.strip_prefix("---\r\n")
        && let Some(end) = rest.find("\r\n---\r\n")
    {
        return &rest[end + 7..];
    }
    text
}

/// Combines system instructions and user prompt for CLI engines that do not
/// have a separate `--system-prompt` flag, appending the JSON schema contract
/// when `include_schema` is true.
pub fn compose_prompt(req: &RunRequest, include_schema: bool) -> String {
    let mut parts = Vec::new();
    if let Some(sys) = &req.system_prompt
        && !sys.trim().is_empty()
    {
        parts.push(format!("<instructions>\n{}\n</instructions>", sys.trim()));
    }
    parts.push(req.prompt.clone());
    if include_schema && let Some(schema) = &req.json_schema {
        parts.push(format!(
            "Return ONLY a single valid JSON object matching this JSON Schema (no markdown fences, no extra prose):\n{schema}"
        ));
    }
    parts.join("\n\n")
}

/// Multi-engine [`Runner`] that dispatches each [`RunRequest`] based on its
/// resolved `engine` (default `"claude"`).
pub struct MultiRunner;

impl Runner for MultiRunner {
    fn run(&self, req: &RunRequest) -> RunOutcome {
        let engine = req
            .engine
            .as_deref()
            .unwrap_or("claude")
            .trim()
            .to_ascii_lowercase();
        match engine.as_str() {
            "" | "claude" => ClaudeRunner {
                bin: Tool::Claude.command(),
            }
            .run(req),
            "antigravity" => antigravity::run(req),
            "codex" => codex::run(req),
            "gemini" => cli_adapters::run_gemini(req),
            "opencode" => cli_adapters::run_opencode(req),
            other => {
                if let Some((_, custom)) = req
                    .custom_engines
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(other))
                {
                    cli_adapters::run_custom(req, other, custom)
                } else {
                    api::run(req, other)
                }
            }
        }
    }
}

/// Builds a synthetic [`PrintResult`] from normalized engine outputs and prices
/// token usage with `[prices]` overrides when the engine did not report cost.
#[allow(clippy::too_many_arguments)]
pub fn build_print_result(
    model: &str,
    session_id: Option<String>,
    text: Option<String>,
    structured_output: Option<Value>,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    reported_cost_usd: Option<f64>,
    num_turns: Option<u32>,
    duration_ms: u64,
    is_error: bool,
    subtype: &str,
    prices: &BTreeMap<String, crate::config::PriceOverride>,
) -> PrintResult {
    let cost_usd = reported_cost_usd.unwrap_or_else(|| {
        price_with_overrides(model, prices)
            .map(|p| {
                p.cost(
                    input_tokens,
                    output_tokens,
                    cache_read_tokens,
                    cache_write_tokens,
                    0,
                )
            })
            .unwrap_or(0.0)
    });
    let mut model_usage = BTreeMap::new();
    if !model.is_empty()
        && (input_tokens > 0
            || output_tokens > 0
            || cache_read_tokens > 0
            || cache_write_tokens > 0
            || cost_usd > 0.0)
    {
        model_usage.insert(
            model.to_string(),
            ModelUsage {
                input_tokens,
                output_tokens,
                cache_read_input_tokens: cache_read_tokens,
                cache_creation_input_tokens: cache_write_tokens,
                cost_usd,
            },
        );
    }
    PrintResult {
        session_id,
        subtype: Some(subtype.to_string()),
        is_error,
        result: text,
        structured_output,
        total_cost_usd: Some(cost_usd),
        num_turns,
        duration_ms: Some(duration_ms),
        model_usage,
        permission_denials: Vec::new(),
        terminal_reason: Some(if is_error { "error" } else { "completed" }.into()),
    }
}

/// Formats a normalized trace `init` line compatible with `crate::trace`.
pub fn trace_init(model: &str, cwd: &Path, session_id: Option<&str>) -> String {
    json!({
        "type": "system",
        "subtype": "init",
        "model": model,
        "cwd": crate::paths::display(cwd),
        "session_id": session_id.unwrap_or(""),
        "timestamp": now_iso(),
    })
    .to_string()
}

/// Formats a normalized trace `assistant` text line.
pub fn trace_text(text: &str, session_id: Option<&str>) -> String {
    json!({
        "type": "assistant",
        "message": {
            "role": "assistant",
            "content": [{"type": "text", "text": text}]
        },
        "parent_tool_use_id": null,
        "session_id": session_id.unwrap_or(""),
        "timestamp": now_iso(),
    })
    .to_string()
}

/// Formats a normalized trace `tool_use` line.
pub fn trace_tool(name: &str, input: Value, session_id: Option<&str>) -> String {
    json!({
        "type": "assistant",
        "message": {
            "role": "assistant",
            "content": [{"type": "tool_use", "name": name, "input": input}]
        },
        "parent_tool_use_id": null,
        "session_id": session_id.unwrap_or(""),
        "timestamp": now_iso(),
    })
    .to_string()
}

/// Formats a normalized trace `tool_result` line.
pub fn trace_tool_result(output: &str, is_error: bool, session_id: Option<&str>) -> String {
    json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [{"type": "tool_result", "content": output, "is_error": is_error}]
        },
        "parent_tool_use_id": null,
        "session_id": session_id.unwrap_or(""),
        "timestamp": now_iso(),
    })
    .to_string()
}

/// Formats a normalized trace `result` line from a [`PrintResult`].
pub fn trace_result(r: &PrintResult) -> String {
    let mut mu = serde_json::Map::new();
    for (m, u) in &r.model_usage {
        mu.insert(
            m.clone(),
            json!({
                "inputTokens": u.input_tokens,
                "outputTokens": u.output_tokens,
                "cacheReadInputTokens": u.cache_read_input_tokens,
                "cacheCreationInputTokens": u.cache_creation_input_tokens,
                "costUSD": u.cost_usd,
                "costBasis": "list"
            }),
        );
    }
    json!({
        "type": "result",
        "subtype": r.subtype.as_deref().unwrap_or("success"),
        "is_error": r.is_error,
        "result": r.result,
        "structured_output": r.structured_output,
        "session_id": r.session_id,
        "num_turns": r.num_turns,
        "duration_ms": r.duration_ms,
        "total_cost_usd": r.total_cost_usd,
        "modelUsage": mu,
        "terminal_reason": r.terminal_reason,
        "timestamp": now_iso(),
    })
    .to_string()
}

fn now_iso() -> String {
    Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// Checks whether `engine` can run right now: CLI binary found, custom CLI
/// command found, or direct API provider has a key (or is a local endpoint).
pub fn is_available(engine: &str, config: &Config) -> bool {
    let lower = engine.trim().to_ascii_lowercase();
    let has_bin = |bin: &str| {
        let p = Path::new(bin);
        if p.is_absolute() || p.components().count() > 1 {
            p.is_file()
        } else {
            crate::gh::which(bin).is_some()
        }
    };
    match lower.as_str() {
        "" | "claude" => has_bin(&Tool::Claude.command()),
        "antigravity" => has_bin(&Tool::Antigravity.command()),
        "codex" => has_bin(&Tool::Codex.command()),
        "gemini" => has_bin(&Tool::Gemini.command()),
        "opencode" => has_bin(&Tool::OpenCode.command()),
        other => {
            if let Some((_, c)) = config
                .engines
                .custom
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(other))
            {
                return !c.command.trim().is_empty() && has_bin(&c.command);
            }
            if other == "api" {
                return true;
            }
            if let Some(p) = lookup_provider(other, config) {
                let local = p.base_url.starts_with("http://127.0.0.1")
                    || p.base_url.starts_with("http://localhost");
                return local || keys::resolve(other, &p).is_some() || p.api_key_env.is_none();
            }
            false
        }
    }
}

/// Checks whether a CLI tool is runnable (`--version`) and returns its version string.
pub fn probe_cli(bin: &str) -> Option<String> {
    let out = crate::process::command(bin)
        .arg("--version")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
        (!e.is_empty())
            .then_some(e)
            .or_else(|| Some("installed".into()))
    } else {
        Some(s.lines().next().unwrap_or(&s).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_claude_roles_unchanged() {
        let c = Config::default();
        let rev = resolve_role(&c, Role::Reviewer);
        assert_eq!(rev.engine, "claude");
        assert_eq!(rev.model, "opus");
        assert_eq!(rev.max_usd, Some(6.0));
        let fix = resolve_role(&c, Role::Fixer);
        assert_eq!(fix.engine, "claude");
        assert_eq!(fix.model, "sonnet");
    }

    #[test]
    fn resolves_vendor_profiles_and_per_role_overrides() {
        let c = Config::parse(
            r#"
[engines]
vendor = "google"
fallback = ["claude:opus"]

[roles.review]
engine = "codex"
model = "gpt-5"
effort = "high"
max_usd = 4.5
timeout = "15m"
fallback = ["antigravity:gemini-4-carbon-high"]

[roles.fix]
model = "claude:sonnet"
"#,
        )
        .unwrap();
        let rev = resolve_role(&c, Role::Reviewer);
        assert_eq!(rev.engine, "codex");
        assert_eq!(rev.model, "gpt-5");
        assert_eq!(rev.effort.as_deref(), Some("high"));
        assert_eq!(rev.max_usd, Some(4.5));
        assert_eq!(rev.timeout_secs, 900);
        assert_eq!(
            rev.fallbacks,
            vec!["antigravity:gemini-4-carbon-high", "claude:opus"]
        );

        let fix = resolve_role(&c, Role::Fixer);
        assert_eq!(fix.engine, "claude");
        assert_eq!(fix.model, "sonnet");

        // Unspecified roles inherit the vendor profile.
        let lib = resolve_role(&c, Role::Librarian);
        assert_eq!(lib.engine, "antigravity");
        assert_eq!(lib.model, "gemini-3.8-flash-medium");
    }

    #[test]
    fn parse_model_spec_distinguishes_engines_from_ollama_tags() {
        let c = Config::default();
        assert_eq!(
            parse_model_spec("antigravity:gemini-4-carbon-medium", &c),
            (Some("antigravity".into()), "gemini-4-carbon-medium".into())
        );
        assert_eq!(
            parse_model_spec("openrouter:deepseek/deepseek-r1", &c),
            (Some("openrouter".into()), "deepseek/deepseek-r1".into())
        );
        assert_eq!(
            parse_model_spec("qwen2.5-coder:32b", &c),
            (None, "qwen2.5-coder:32b".into())
        );
    }

    #[test]
    fn strip_frontmatter_removes_yaml_header() {
        let src = "---\nname: principal-engineer\nmodel: opus\n---\n\nYou are a reviewer.";
        assert_eq!(strip_frontmatter(src).trim(), "You are a reviewer.");
        assert_eq!(strip_frontmatter("plain body"), "plain body");
    }

    #[test]
    fn render_agent_instructions_loads_embedded_agents() {
        let body = render_agent_instructions("hallmark:principal-engineer").unwrap();
        assert!(!body.starts_with("---"));
        assert!(!body.is_empty());
    }

    #[test]
    fn role_engine_override_without_model_picks_engine_default_not_claude() {
        let c = Config::parse("[roles.review]\nengine = \"codex\"\n").unwrap();
        let rev = resolve_role(&c, Role::Reviewer);
        assert_eq!(rev.engine, "codex");
        assert_eq!(rev.model, "gpt-5");

        let c2 =
            Config::parse("[engines]\nvendor = \"google\"\n[roles.review]\nengine = \"claude\"\n")
                .unwrap();
        let rev2 = resolve_role(&c2, Role::Reviewer);
        assert_eq!(rev2.engine, "claude");
        assert_eq!(rev2.model, "opus");

        // Direct API providers (`anthropic`, `google`) must pick their API
        // `default_model`, never CLI-only aliases (`opus`, `gemini-4-carbon-high`).
        let c3 = Config::parse("[roles.review]\nengine = \"anthropic\"\n").unwrap();
        let rev3 = resolve_role(&c3, Role::Reviewer);
        assert_eq!(rev3.engine, "anthropic");
        assert_eq!(rev3.model, "claude-sonnet-4-5");

        let c4 = Config::parse("[roles.review]\nengine = \"google\"\n").unwrap();
        let rev4 = resolve_role(&c4, Role::Reviewer);
        assert_eq!(rev4.engine, "google");
        assert_eq!(rev4.model, "gemini-2.5-pro");
    }
}
