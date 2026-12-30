//! `hall engines check`: is each engine's CLI installed and signed in, what
//! is missing, and which models it offers (ADR 0104).
//!
//! It asks each CLI only what it answers without a model run (`--version`,
//! its sign-in status, its model list), so a check spends no tokens. Every
//! engine is checked on its own thread and every question has a time limit,
//! so one missing or hanging CLI doesn't hide the others.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use wait_timeout::ChildExt;

use super::{BUILTIN_API_PROVIDERS, keys, lookup_provider};
use crate::config::{Config, Tool};
use crate::integrations::Integration;

pub(crate) mod doctor;

/// How long a CLI may take to answer one question.
const LIMIT: Duration = Duration::from_secs(12);
/// Shortens [`LIMIT`] for tests, in milliseconds.
const LIMIT_ENV: &str = "HALL_ENGINE_CHECK_MS";

/// The CLI engines, in the order they are shown.
const CLIS: [Tool; 5] = [
    Tool::Claude,
    Tool::Antigravity,
    Tool::Codex,
    Tool::Gemini,
    Tool::OpenCode,
];

/// The efforts `claude --effort` takes. Hall passes an effort only to Claude.
const CLAUDE_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EngineState {
    /// Installed and signed in, or its API key is set.
    Ready,
    /// Installed, but nobody is signed in; or an API key is missing.
    SignedOut,
    /// Its program isn't on this machine.
    NotInstalled,
    /// Installed where hall doesn't look: set `tools.<name>` to `path`.
    NotFoundByHall,
    /// Installed, but whether it is signed in can't be told.
    Unknown,
}

/// One engine, as `hall engines check` found it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EngineCheck {
    pub name: String,
    /// The product's name, such as "Claude Code".
    pub title: String,
    /// `cli`, `api` or `custom`.
    pub kind: String,
    pub state: EngineState,
    /// What was found, in one sentence.
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Where its program is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `read+write`, or `read`: a read-only engine can't build or fix.
    pub access: String,
    /// What to do to make it ready, in order. Empty when it is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<SetupStep>,
    /// The models it offers, when it can list them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelChoice>,
    /// The efforts hall can ask of it. Empty: it has no such setting.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// The built-in CLIs: what they have of Hallmark's hooks, plugin and MCP
    /// server, and the command that sets it up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub integration: Option<Integration>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SetupStep {
    /// `install`, `sign_in`, `configure` or `fix_path`.
    pub kind: String,
    pub does: String,
    /// The command to run in a terminal.
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ModelChoice {
    pub id: String,
    pub label: String,
}

/// What one question to a CLI came back with.
struct Answer {
    ok: bool,
    out: String,
}

/// Checks every engine, or only the one named `only`.
pub fn check(config: &Config, only: Option<&str>) -> Vec<EngineCheck> {
    let wanted = |name: &str| only.is_none_or(|o| o.eq_ignore_ascii_case(name));
    let mut out: Vec<EngineCheck> = std::thread::scope(|s| {
        let clis: Vec<_> = CLIS
            .into_iter()
            .filter(|t| wanted(t.name()))
            .map(|t| {
                s.spawn(move || EngineCheck {
                    integration: integration(t),
                    ..check_cli(t, true)
                })
            })
            .collect();
        clis.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    for (name, c) in config.engines.custom.iter().filter(|(n, _)| wanted(n)) {
        let path = locate(c.command.trim());
        out.push(EngineCheck {
            name: name.clone(),
            title: name.clone(),
            kind: "custom".into(),
            state: if path.is_some() {
                EngineState::Unknown
            } else {
                EngineState::NotInstalled
            },
            detail: if path.is_some() {
                "Your own command. hall can't tell whether it is signed in.".into()
            } else {
                format!("`{}` isn't on this machine.", c.command)
            },
            version: None,
            path: path.as_deref().map(crate::paths::display),
            access: if c.sandbox { "read+write" } else { "read" }.into(),
            steps: Vec::new(),
            models: Vec::new(),
            efforts: Vec::new(),
            integration: None,
        });
    }
    let configured = config.engines.providers.keys().map(String::as_str);
    let mut names: Vec<&str> = BUILTIN_API_PROVIDERS.to_vec();
    for n in configured {
        if !names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
            names.push(n);
        }
    }
    for name in names.into_iter().filter(|n| wanted(n)) {
        out.extend(check_api(name, config));
    }
    out
}

fn check_api(name: &str, config: &Config) -> Option<EngineCheck> {
    let p = lookup_provider(name, config)?;
    let local =
        p.base_url.starts_with("http://127.0.0.1") || p.base_url.starts_with("http://localhost");
    let key = keys::resolve(name, &p);
    let (state, detail) = match &key {
        Some((_, src)) => (EngineState::Ready, format!("API key set ({src}).")),
        None if local => (
            EngineState::Unknown,
            format!("Runs on this machine at {}. Start it first.", p.base_url),
        ),
        None => (EngineState::SignedOut, "Needs an API key.".to_string()),
    };
    let steps = if state == EngineState::SignedOut {
        vec![step(
            "sign_in",
            "Save an API key: run this, paste the key, then press Enter and Ctrl-D",
            &format!("hall engines key set {name} --stdin"),
        )]
    } else {
        Vec::new()
    };
    Some(EngineCheck {
        name: name.into(),
        title: api_title(name).into(),
        kind: "api".into(),
        state,
        detail,
        version: None,
        path: None,
        access: "read".into(),
        steps,
        models: p
            .default_model
            .map(|m| ModelChoice {
                label: m.clone(),
                id: m,
            })
            .into_iter()
            .collect(),
        efforts: Vec::new(),
        integration: None,
    })
}

fn api_title(name: &str) -> &str {
    match name {
        "anthropic" => "Anthropic API",
        "openai" => "OpenAI API",
        "google" => "Gemini API",
        "openrouter" => "OpenRouter",
        "ollama" => "Ollama",
        "lmstudio" => "LM Studio",
        "vllm" => "vLLM",
        "xai" => "xAI API",
        "groq" => "Groq",
        other => other,
    }
}

fn title(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => "Claude Code",
        Tool::Antigravity => "Google Antigravity",
        Tool::Codex => "OpenAI Codex",
        Tool::Gemini => "Gemini CLI",
        Tool::OpenCode => "OpenCode",
        other => other.name(),
    }
}

fn step(kind: &str, does: &str, command: &str) -> SetupStep {
    SetupStep {
        kind: kind.into(),
        does: does.into(),
        command: command.into(),
    }
}

/// How each vendor's docs say to install its CLI (read 2026-12-28).
fn install_step(tool: Tool, windows: bool) -> SetupStep {
    let command = match (tool, windows) {
        (Tool::Claude, false) => "curl -fsSL https://claude.ai/install.sh | bash",
        (Tool::Claude, true) => "irm https://claude.ai/install.ps1 | iex",
        (Tool::Antigravity, false) => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        (Tool::Antigravity, true) => "irm https://antigravity.google/cli/install.ps1 | iex",
        (Tool::Codex, false) => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        (Tool::Codex, true) => "irm https://chatgpt.com/codex/install.ps1 | iex",
        (Tool::Gemini, _) => "npm install -g @google/gemini-cli",
        // No installer for Windows: its docs link the download.
        (_, false) => "curl -fsSL https://opencode.ai/v2/install | bash",
        (_, true) => "start https://opencode.ai/docs/",
    };
    let shell = if windows { "PowerShell" } else { "a terminal" };
    step(
        "install",
        &format!("Install {}: run this in {shell}", title(tool)),
        command,
    )
}

fn sign_in_step(tool: Tool) -> SetupStep {
    let (does, command) = match tool {
        Tool::Claude => (
            "Sign in with your Claude account: a browser opens",
            "claude auth login",
        ),
        Tool::Antigravity => (
            "Sign in with your Google account: a browser opens",
            "agy login",
        ),
        Tool::Codex => (
            "Sign in with your ChatGPT account: a browser opens",
            "codex login",
        ),
        Tool::Gemini => ("Open it and pick a way to sign in", "gemini"),
        _ => (
            "Open it, type /connect, and pick your AI provider",
            "opencode",
        ),
    };
    step("sign_in", does, command)
}

/// What `tool` has of Hallmark. Only Claude Code is asked: it alone knows
/// whether the plugin is installed.
fn integration(tool: Tool) -> Option<Integration> {
    let exe = crate::paths::normalize(&std::env::current_exe().ok()?);
    let installed = tool != Tool::Claude
        || locate(&tool.command())
            .and_then(|p| ask(&p, &["plugin", "list", "--json"]))
            .is_some_and(|a| a.out.contains("hallmark@hallmark"));
    Some(crate::integrations::status(tool, &exe, installed))
}

fn check_cli(tool: Tool, list_models: bool) -> EngineCheck {
    let bin = tool.command();
    let mut c = EngineCheck {
        name: tool.name().into(),
        title: title(tool).into(),
        kind: "cli".into(),
        state: EngineState::NotInstalled,
        detail: "Not installed on this machine.".into(),
        version: None,
        path: None,
        access: "read+write".into(),
        steps: Vec::new(),
        models: Vec::new(),
        efforts: Vec::new(),
        integration: None,
    };
    let Some(path) = locate(&bin) else {
        // Installers put programs in folders a running hall may not have on
        // its PATH yet.
        if let Some(p) = usual_install(tool) {
            let shown = crate::paths::display(&p);
            c.state = EngineState::NotFoundByHall;
            c.detail = format!("Installed at {shown}, but hall doesn't look there.");
            c.steps = vec![step(
                "configure",
                "Tell hall where it is",
                &format!(
                    "hall config set --user tools.{} {}",
                    tool.name(),
                    crate::commands::new::shell_quote(&shown)
                ),
            )];
            c.path = Some(shown);
            return c;
        }
        c.steps = vec![install_step(tool, cfg!(windows)), sign_in_step(tool)];
        if tool.configured().is_some() {
            // Installing changes nothing while hall is pointed elsewhere.
            let env = tool.env();
            let from_env = std::env::var(env).is_ok_and(|v| !v.trim().is_empty());
            let (source, fix) = if from_env {
                let command = if cfg!(windows) {
                    format!("Remove-Item Env:{env}")
                } else {
                    format!("unset {env}")
                };
                (
                    env.to_string(),
                    step(
                        "fix_path",
                        &format!("Remove {env} where hall is started, then restart hall"),
                        &command,
                    ),
                )
            } else {
                let key = format!("tools.{}", tool.name());
                let command = format!("hall config unset --user {key}");
                (
                    key,
                    step("fix_path", "Stop pointing hall at that path", &command),
                )
            };
            c.detail = format!("hall is set to use {bin}, which isn't there ({source}).");
            c.steps.insert(0, fix);
        }
        return c;
    };
    c.path = Some(crate::paths::display(&path));
    if tool == Tool::Claude {
        c.efforts = CLAUDE_EFFORTS.iter().map(|e| e.to_string()).collect();
    }
    c.version = ask(&path, &["--version"])
        .filter(|a| a.ok)
        .and_then(|a| a.out.lines().next().map(|l| l.trim().to_string()))
        .filter(|v| !v.is_empty());
    if c.version.is_none() {
        c.state = EngineState::Unknown;
        c.detail = "Installed, but it didn't answer when hall asked for its version.".into();
        c.steps = vec![sign_in_step(tool)];
        return c;
    }
    let answer = match tool {
        Tool::Claude => ask(&path, &["auth", "status"]),
        Tool::Antigravity => ask(&path, &["login", "--status"]),
        Tool::Codex => ask(&path, &["login", "status"]),
        _ => None,
    };
    if !list_models
        && let Some((reason, fix)) = answer.as_ref().and_then(|a| doctor::blocked(&a.out))
    {
        c.state = EngineState::Unknown;
        c.detail = reason;
        c.steps = vec![step("account", &fix, &fix)];
        return c;
    }
    (c.state, c.detail) = match signed_in(tool, answer.as_ref()) {
        Some(true) => (EngineState::Ready, "Installed and signed in.".into()),
        Some(false) => (
            EngineState::SignedOut,
            "Installed, but not signed in.".into(),
        ),
        None => (
            EngineState::Unknown,
            "Installed. hall can't tell whether it is signed in.".into(),
        ),
    };
    if c.state != EngineState::Ready {
        c.steps = vec![sign_in_step(tool)];
    }
    if list_models && c.state != EngineState::SignedOut {
        c.models = models(tool, &path);
    }
    c
}

/// Whether someone is signed in; None when it can't be told.
fn signed_in(tool: Tool, answer: Option<&Answer>) -> Option<bool> {
    match tool {
        // Prints `{"loggedIn": true, …}`, whatever it exits with.
        Tool::Claude => {
            let a = answer?;
            serde_json::from_str::<Value>(a.out.trim())
                .ok()?
                .get("loggedIn")?
                .as_bool()
        }
        Tool::Antigravity | Tool::Codex => {
            let a = answer?;
            // It also fails for reasons that say nothing about the sign-in: no
            // network, or an `agy` without the flag.
            let out = a.out.to_lowercase();
            let signed_out = ["not logged in", "not signed in", "not authenticated"]
                .iter()
                .any(|s| out.contains(s));
            match (a.ok, signed_out) {
                (_, true) => Some(false),
                (true, false) => Some(true),
                (false, false) => None,
            }
        }
        // Neither has a status command: a saved sign-in or a key says yes,
        // and its absence says nothing (it may be in the OS keychain).
        Tool::Gemini => (env_set("GEMINI_API_KEY")
            || home().is_some_and(|h| saved(&h.join(".gemini/oauth_creds.json"))))
        .then_some(true),
        Tool::OpenCode => {
            let data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| home().map(|h| h.join(".local/share")))?;
            saved(&data.join("opencode/auth.json")).then_some(true)
        }
        _ => None,
    }
}

fn env_set(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.trim().is_empty())
}

/// A credentials file with something in it.
fn saved(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().map(|o| !o.is_empty()))
        .unwrap_or(false)
}

/// Claude Code has no command that lists its models. The aliases come first:
/// each is the latest of its kind. Then every active model, read from
/// Anthropic's models page on 2026-12-29.
const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("opus", "Latest Opus: strongest for hard work"),
    ("sonnet", "Latest Sonnet: good all-round, costs less"),
    ("haiku", "Latest Haiku: fastest and cheapest"),
    ("fable", "Latest Fable: most capable, costs the most"),
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-opus-5-5", "Opus 5.5"),
    ("claude-opus-5", "Opus 5"),
    ("claude-opus-4-8", "Opus 4.8"),
    ("claude-opus-4-7", "Opus 4.7"),
    ("claude-opus-4-6", "Opus 4.6"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-sonnet-5-5", "Sonnet 5.5"),
    ("claude-sonnet-5", "Sonnet 5"),
    ("claude-sonnet-4-6", "Sonnet 4.6"),
    ("claude-haiku-5-5", "Haiku 5.5"),
    ("claude-fable-5-2", "Fable 5.2"),
    ("claude-fable-5-1", "Fable 5.1"),
    ("claude-fable-5", "Fable 5"),
];

fn models(tool: Tool, path: &Path) -> Vec<ModelChoice> {
    let ok = |args: &[&str]| ask(path, args).filter(|a| a.ok).map(|a| a.out);
    match tool {
        Tool::Claude => CLAUDE_MODELS
            .iter()
            .copied()
            .map(|(id, label)| ModelChoice {
                id: id.into(),
                label: label.into(),
            })
            .collect(),
        Tool::Antigravity => ok(&["models"]).map(|o| agy_models(&o)).unwrap_or_default(),
        Tool::Codex => ok(&["debug", "models"])
            .map(|o| codex_models(&o))
            .unwrap_or_default(),
        Tool::OpenCode => ok(&["models"])
            .map(|o| opencode_models(&o))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `agy models`: `<id>\t<label>` per line.
fn agy_models(out: &str) -> Vec<ModelChoice> {
    out.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, label)| ModelChoice {
            id: id.trim().into(),
            label: label.trim().into(),
        })
        .filter(|m| !m.id.is_empty() && !m.id.contains(' '))
        .collect()
}

/// `codex debug models`: `{"models": [{"slug", "display_name", "visibility"}]}`.
fn codex_models(out: &str) -> Vec<ModelChoice> {
    let start = out.find('{').unwrap_or(0);
    let v: Value = serde_json::from_str(out[start..].trim()).unwrap_or_default();
    let list = v["models"].as_array().cloned().unwrap_or_default();
    list.iter()
        .filter(|m| m["visibility"] != "hide")
        .filter_map(|m| {
            let id = m["slug"].as_str()?;
            Some(ModelChoice {
                id: id.into(),
                label: m["display_name"].as_str().unwrap_or(id).into(),
            })
        })
        .collect()
}

/// `opencode models`: `<provider>/<model>` per line.
fn opencode_models(out: &str) -> Vec<ModelChoice> {
    out.lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && !l.contains(char::is_whitespace) && !l.contains("://"))
        .map(|l| ModelChoice {
            id: l.into(),
            label: l.into(),
        })
        .collect()
}

/// The program `bin` names: a path as it is, a bare name from PATH.
pub(crate) fn locate(bin: &str) -> Option<PathBuf> {
    if bin.is_empty() {
        return None;
    }
    let p = Path::new(bin);
    if p.is_absolute() || p.components().count() > 1 {
        p.is_file().then(|| p.to_path_buf())
    } else {
        crate::gh::which(bin)
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Search outside PATH only when the user hasn't selected a specific CLI.
pub(crate) fn usual_install(tool: Tool) -> Option<PathBuf> {
    if tool.configured().is_some() {
        return None;
    }
    usual_places(tool).into_iter().find(|p| p.is_file())
}

/// Where the installers in [`install_step`] put a CLI.
fn usual_places(tool: Tool) -> Vec<PathBuf> {
    let bin = tool.bin_name();
    let mut out = Vec::new();
    let Some(h) = home() else {
        return out;
    };
    if cfg!(windows) {
        out.push(h.join(".local/bin").join(format!("{bin}.exe")));
        if let Some(d) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            out.push(d.join(bin).join("bin").join(format!("{bin}.exe")));
        }
        if let Some(d) = std::env::var_os("APPDATA").map(PathBuf::from) {
            out.push(d.join("npm").join(format!("{bin}.cmd")));
        }
    } else {
        out.push(h.join(".local/bin").join(bin));
        out.push(h.join(format!(".{bin}/bin")).join(bin));
        // Tests keep to the home they were given.
        if std::env::var_os(LIMIT_ENV).is_none() {
            out.push(Path::new("/opt/homebrew/bin").join(bin));
            out.push(Path::new("/usr/local/bin").join(bin));
        }
    }
    out
}

fn time_limit() -> Duration {
    std::env::var(LIMIT_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(LIMIT, Duration::from_millis)
}

/// Runs `<path> <args>` with no input and reads what it prints. None when it
/// can't start, or is still going at the limit; then it is killed.
fn ask(path: &Path, args: &[&str]) -> Option<Answer> {
    let limit = time_limit();
    let mut child = crate::process::command(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    // Read on threads of their own: a full pipe would stop the child, and a
    // grandchild that keeps one open must not keep hall waiting.
    let (tx, rx) = std::sync::mpsc::channel();
    let pipes: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|p| Box::new(p) as _),
        child.stderr.take().map(|p| Box::new(p) as _),
    ];
    for (i, mut p) in pipes.into_iter().flatten().enumerate() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = p.read_to_end(&mut b);
            let _ = tx.send((i, b));
        });
    }
    drop(tx);
    let status = child.wait_timeout(limit).ok().flatten();
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = status?;
    let mut parts = [Vec::new(), Vec::new()];
    while let Ok((i, b)) = rx.recv_timeout(Duration::from_secs(1)) {
        parts[i] = b;
    }
    // Some print their answer on stderr (`codex login status`).
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    let (out, err) = (text(&parts[0]), text(&parts[1]));
    Some(Answer {
        ok: status.success(),
        out: if out.is_empty() { err } else { out },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_clis_model_list() {
        let agy = agy_models("Fetching available models...\ngemini-x-high\tGemini X (High)\n");
        assert_eq!(agy.len(), 1);
        assert_eq!(agy[0].id, "gemini-x-high");
        assert_eq!(agy[0].label, "Gemini X (High)");

        let codex = codex_models(
            r#"{"models":[{"slug":"a","display_name":"A","visibility":"list"},
                {"slug":"b","display_name":"B","visibility":"hide"}]}"#,
        );
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].label, "A");
        assert!(codex_models("not json").is_empty());

        let oc = opencode_models("Loading\nanthropic/claude\nsee https://x.y/z\n");
        assert_eq!(oc.len(), 1);
        assert_eq!(oc[0].id, "anthropic/claude");
    }

    #[test]
    fn claude_models_list_latest_aliases_then_priced_versions() {
        let list = models(Tool::Claude, Path::new(""));
        let aliases = ["opus", "sonnet", "haiku", "fable"];
        assert!(list.len() > aliases.len());
        for (choice, alias) in list.iter().zip(aliases) {
            assert_eq!(choice.id, alias);
            assert!(
                choice.label.starts_with("Latest "),
                "{}: {:?}",
                choice.id,
                choice.label
            );
        }
        let mut seen = std::collections::HashSet::new();
        for choice in &list {
            assert!(seen.insert(choice.id.as_str()), "duplicate {}", choice.id);
        }
        for id in [
            "claude-opus-5-6",
            "claude-sonnet-5-6",
            "claude-haiku-5-5",
            "claude-fable-5-2",
        ] {
            assert!(seen.contains(id), "missing {id}");
        }
        for choice in &list[aliases.len()..] {
            assert!(
                crate::usage::price(&choice.id).is_some(),
                "no price for {}",
                choice.id
            );
        }
    }

    #[test]
    fn every_cli_says_how_to_install_it_and_sign_in_on_each_system() {
        for t in CLIS {
            for windows in [false, true] {
                let i = install_step(t, windows);
                assert_eq!(i.kind, "install");
                assert!(!i.command.is_empty());
                assert!(!(windows && i.command.contains("curl ")), "{t:?}");
            }
            assert_eq!(sign_in_step(t).kind, "sign_in");
        }
    }
}
