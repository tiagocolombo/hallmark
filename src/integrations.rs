//! What Hallmark puts in each coding tool: hooks, the plugin (skills and
//! instructions) and the MCP server (ADR 0108). [`wanted`] works out every
//! file as it should be, from what is there now. `hall setup <engine>` writes
//! the ones that differ; `hall doctor` and the web app's settings only
//! compare. No engine is started for either.

use std::fs;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::commands::setup::{line_indent, scan_object};
use crate::config::Tool;
use crate::error::{HallError, Result};
use crate::paths;
use crate::plugin;
use crate::repo::user_dir;

/// The instructions each engine gets, for every repository that has Hallmark.
pub const RULES: &str = include_str!("integrations/AGENTS.md");
const OPENCODE_PLUGIN: &str = include_str!("integrations/opencode.js");

/// The engines besides Claude Code, which installs through its own CLI.
pub const OTHERS: [Tool; 4] = [Tool::Antigravity, Tool::Codex, Tool::Gemini, Tool::OpenCode];

/// How much of Hallmark one engine has.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Integration {
    pub engine: String,
    /// Every part is there, up to date, and calls this hall.
    pub ok: bool,
    /// `hooks`, `plugin` (skills and instructions) and `mcp`.
    pub parts: Vec<Part>,
    /// The command that installs or updates it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Part {
    pub name: String,
    /// `ok`, `missing`, `outdated`, `disabled`, or `broken`: a file hall can't read.
    pub state: String,
    pub detail: String,
}

/// One file: what it holds, and what it should.
pub struct Wanted {
    pub part: &'static str,
    pub path: PathBuf,
    before: Option<String>,
    /// Empty: the file goes. An error: it can't be merged into.
    after: std::result::Result<String, String>,
}

impl Wanted {
    fn new(
        part: &'static str,
        path: PathBuf,
        merge: impl FnOnce(&str) -> std::result::Result<String, String>,
    ) -> Wanted {
        let (before, after) = match fs::read_to_string(&path) {
            Ok(t) => {
                let after = merge(&t);
                (Some(t), after)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, merge("")),
            Err(e) => (None, Err(format!("can't be read ({e})"))),
        };
        Wanted {
            part,
            path,
            before,
            after,
        }
    }

    fn fixed(part: &'static str, path: PathBuf, text: &str) -> Wanted {
        Wanted::new(part, path, |_| Ok(text.to_string()))
    }

    fn rules(path: PathBuf, header: &str) -> Wanted {
        Wanted::new("plugin", path, |text| {
            let body = text.strip_prefix(header).unwrap_or(text);
            // Earlier installs wrote the rules without markers.
            let body = if body == RULES { "" } else { body };
            let merged = crate::commands::init::upsert(body, RULES.trim_end())?;
            Ok(format!("{header}{merged}"))
        })
    }

    pub fn is_current(&self) -> bool {
        matches!(&self.after, Ok(a) if self.before.as_ref() == Some(a))
    }

    fn disabled(&self, tool: Tool) -> bool {
        let Some(text) = &self.before else {
            return false;
        };
        match tool {
            Tool::Codex => text
                .parse::<toml_edit::DocumentMut>()
                .ok()
                .is_some_and(|doc| {
                    doc.get("mcp_servers")
                        .and_then(|m| m.get("hallmark"))
                        .and_then(|h| h.get("enabled"))
                        .and_then(|v| v.as_bool())
                        == Some(false)
                }),
            Tool::OpenCode => serde_json::from_str::<Value>(text)
                .is_ok_and(|v| v["mcp"]["hallmark"]["enabled"] == false),
            _ => false,
        }
    }

    /// Whether Hallmark ever wrote to the file.
    fn has_ours(&self) -> bool {
        self.before
            .as_ref()
            .is_some_and(|b| b.contains("hallmark") || b.contains(" hook ") || self.is_current())
    }

    /// Look at Hallmark's commands individually. One current hook mustn't
    /// hide another that still runs an older copy.
    fn wrong_binary(&self, bin: &str) -> bool {
        let Some(text) = &self.before else {
            return false;
        };
        if self.is_current() {
            return false;
        }
        match self.path.extension().and_then(|s| s.to_str()) {
            Some("js") => !text.contains(&format!("const HALL = {};", json!(bin))),
            Some("toml") => text
                .parse::<toml_edit::DocumentMut>()
                .ok()
                .is_some_and(|doc| {
                    doc.get("mcp_servers")
                        .and_then(|s| s.get("hallmark"))
                        .and_then(|h| h.get("command"))
                        .and_then(|c| c.as_str())
                        .is_some_and(|cmd| cmd != bin)
                }),
            _ => {
                let Ok(v) = serde_json::from_str::<Value>(text) else {
                    return false;
                };
                if self.part == "hooks" {
                    return stale_hook(&v, bin);
                }
                v.pointer("/mcpServers/hallmark/command")
                    .or_else(|| v.pointer("/mcp/hallmark/command/0"))
                    .and_then(Value::as_str)
                    .is_some_and(|cmd| cmd != bin)
            }
        }
    }
}

/// Where the engines keep their settings: your home directory, or
/// `HALL_ENGINE_HOME`.
fn home(var: &str, default: &str) -> PathBuf {
    if let Some(h) = std::env::var_os("HALL_ENGINE_HOME") {
        return PathBuf::from(h).join(default);
    }
    match std::env::var_os(var).filter(|v| !v.is_empty()) {
        // These two name the directory above.
        Some(v) if var == "GEMINI_CLI_HOME" => PathBuf::from(v).join(default),
        Some(v) if var == "XDG_CONFIG_HOME" => PathBuf::from(v).join("opencode"),
        Some(v) => PathBuf::from(v),
        None => dirs::home_dir().unwrap_or_default().join(default),
    }
}

/// The directory Hallmark's files go in, or are merged into.
pub fn root(tool: Tool) -> PathBuf {
    match tool {
        Tool::Antigravity => home("", ".gemini/config/plugins/hallmark"),
        Tool::Codex => home("CODEX_HOME", ".codex"),
        Tool::Gemini => home("GEMINI_CLI_HOME", ".gemini/extensions/hallmark"),
        Tool::OpenCode => home("XDG_CONFIG_HOME", ".config/opencode"),
        _ => user_dir()
            .join("claude-plugin")
            .join("plugins")
            .join(plugin::PLUGIN),
    }
}

/// Whether the engine is installed, or has settings on this machine.
pub fn present(tool: Tool) -> bool {
    let up = |n: usize| root(tool).ancestors().nth(n).map(Path::to_path_buf);
    let configured = match tool {
        Tool::Antigravity => {
            up(2).is_some_and(|p| p.is_dir())
                || up(3).is_some_and(|p| p.join("antigravity-cli").is_dir())
        }
        Tool::Gemini => {
            up(1).is_some_and(|p| p.is_dir())
                || up(2).is_some_and(|p| p.join("settings.json").is_file())
        }
        _ => root(tool).is_dir(),
    };
    configured
        || crate::engine::check::locate(&tool.command()).is_some()
        || crate::engine::check::usual_install(tool).is_some()
}

/// Every file of `tool`'s integration, for hooks and MCP that call `exe`.
pub fn wanted(tool: Tool, exe: &Path) -> Vec<Wanted> {
    let dir = root(tool);
    let bin = exe.to_string_lossy().into_owned();
    let quoted = crate::commands::new::shell_quote(&bin);
    let version = env!("CARGO_PKG_VERSION");
    let command = |sub: &str| format!("{quoted} hook {sub} --engine {}", tool.name());
    let servers = |t: &str| {
        merge_json(t, |v| {
            server(object(v, "mcpServers")?, json!(bin), &["mcp"])
        })
    };
    let mut out = Vec::new();
    if tool == Tool::Claude {
        for (rel, text) in plugin::FILES {
            out.push(if *rel == "hooks/hooks.json" {
                Wanted::fixed("hooks", dir.join(rel), &plugin::hooks_json(exe))
            } else {
                Wanted::fixed("plugin", dir.join(rel), text)
            });
        }
        out.push(Wanted::new("mcp", dir.join(".mcp.json"), servers));
        return out;
    }
    for (rel, text) in plugin::FILES
        .iter()
        .filter(|(p, _)| p.starts_with("skills/"))
    {
        if matches!(tool, Tool::Codex | Tool::OpenCode) {
            const OWNER: &str = "\n<!-- managed by hall setup -->\n";
            let mut skill = Wanted::fixed("plugin", dir.join(rel), &format!("{text}{OWNER}"));
            if skill.path.is_symlink()
                || skill
                    .before
                    .as_deref()
                    .is_some_and(|old| old != *text && !old.ends_with(OWNER))
            {
                skill.after = Err("already exists and is not managed by Hallmark".into());
            }
            out.push(skill);
        } else {
            out.push(Wanted::fixed("plugin", dir.join(rel), text));
        }
    }
    match tool {
        Tool::Antigravity => {
            out.push(Wanted::new("plugin", dir.join("plugin.json"), |t| {
                merge_json(t, |v| {
                    v["name"] = json!("hallmark");
                    v["version"] = json!(version);
                    v["description"] =
                        json!("Hallmark: agentic development, automated review, a full record.");
                    Ok(())
                })
            }));
            out.push(Wanted::rules(
                dir.join("rules").join("AGENTS.md"),
                "---\ntrigger: always_on\n---\n\n",
            ));
            let h =
                |sub: &str| json!({ "type": "command", "command": command(sub), "timeout": 10 });
            let edits = "write_to_file|replace_file_content|multi_replace_file_content|write_file|edit_file";
            let named = json!({
                "PreInvocation": [h("pre-invocation")],
                "PreToolUse": [{ "matcher": format!("run_command|{edits}"), "hooks": [h("pre-tool-use")] }],
                "PostToolUse": [{ "matcher": "run_command", "hooks": [h("post-tool-use")] }],
                "Stop": [h("stop")],
            });
            out.push(Wanted::new("hooks", dir.join("hooks.json"), |t| {
                merge_json(t, |v| {
                    v["hallmark"] = named;
                    Ok(())
                })
            }));
            out.push(Wanted::new("mcp", dir.join("mcp_config.json"), servers));
        }
        Tool::Gemini => {
            out.push(Wanted::rules(dir.join("GEMINI.md"), ""));
            out.push(Wanted::new(
                "hooks",
                dir.join("hooks").join("hooks.json"),
                |t| {
                    let events = [
                        ("SessionStart", "session-start", ""),
                        ("BeforeAgent", "user-prompt-submit", ""),
                        (
                            "BeforeTool",
                            "pre-tool-use",
                            "run_shell_command|write_file|replace",
                        ),
                        ("AfterTool", "post-tool-use", "run_shell_command"),
                        ("AfterAgent", "stop", ""),
                        ("Notification", "notification", ""),
                    ];
                    // Gemini CLI counts in milliseconds.
                    merge_json(t, |v| merge_hooks(v, &events, &command, 10_000))
                },
            ));
            out.push(Wanted::new("mcp", dir.join("gemini-extension.json"), |t| {
                merge_json(t, |v| {
                    v["name"] = json!("hallmark");
                    v["version"] = json!(version);
                    v["contextFileName"] = json!("GEMINI.md");
                    server(object(v, "mcpServers")?, json!(bin), &["mcp"])
                })
            }));
        }
        Tool::Codex => {
            out.push(Wanted::rules(dir.join("AGENTS.md"), ""));
            out.push(Wanted::new("hooks", dir.join("hooks.json"), |t| {
                let shells = "Bash|shell|shell_command|local_shell|exec_command";
                let tools = format!("{shells}|apply_patch|Edit|Write");
                let events = [
                    ("SessionStart", "session-start", ""),
                    ("UserPromptSubmit", "user-prompt-submit", ""),
                    ("PreToolUse", "pre-tool-use", tools.as_str()),
                    ("PostToolUse", "post-tool-use", shells),
                    ("Stop", "stop", ""),
                ];
                merge_json(t, |v| merge_hooks(v, &events, &command, 10))
            }));
            out.push(Wanted::new("mcp", dir.join("config.toml"), |t| {
                merge_toml(t, &bin)
            }));
        }
        _ => {
            let rules = dir.join("hallmark").join("AGENTS.md");
            let shown = paths::display(&rules);
            out.push(Wanted::rules(rules, ""));
            let js = OPENCODE_PLUGIN.replace("\"__HALL__\"", &json!(bin).to_string());
            let mut plugin = Wanted::fixed("hooks", dir.join("plugins").join("hallmark.js"), &js);
            if plugin.path.is_symlink()
                || plugin.before.as_deref().is_some_and(|old| {
                    !old.starts_with(
                        "// Hallmark's hooks for OpenCode. Written by `hall setup opencode`",
                    )
                })
            {
                plugin.after = Err("already exists and is not managed by Hallmark".into());
            }
            out.push(plugin);
            out.push(Wanted::new("mcp", dir.join("opencode.json"), |t| {
                merge_json(t, |v| {
                    if t.trim().is_empty() {
                        v["$schema"] = json!("https://opencode.ai/config.json");
                    }
                    let mcp = object(v, "mcp")?;
                    let h = object_in(mcp, "hallmark")?;
                    h.insert("type".into(), json!("local"));
                    h.insert("command".into(), json!([bin, "mcp"]));
                    h.entry("enabled").or_insert(json!(true));
                    let list = v
                        .as_object_mut()
                        .and_then(|o| o.entry("instructions").or_insert(json!([])).as_array_mut())
                        .ok_or("has `instructions` that aren't a list")?;
                    if !list.iter().any(|x| x == &json!(shown)) {
                        list.push(json!(shown));
                    }
                    Ok(())
                })
            }));
        }
    }
    out
}

/// What `tool` has of Hallmark now. `installed` says whether Claude Code
/// lists the plugin; the other engines read their files directly.
pub fn status(tool: Tool, exe: &Path, installed: bool) -> Integration {
    let files = wanted(tool, exe);
    let bin = exe.to_string_lossy();
    let mut parts = Vec::new();
    for name in ["hooks", "plugin", "mcp"] {
        let of: Vec<&Wanted> = files.iter().filter(|f| f.part == name).collect();
        let broken = of
            .iter()
            .find_map(|f| f.after.as_ref().err().map(|e| (f, e)));
        let (state, detail) = if let Some((f, e)) = broken {
            ("broken", format!("{} {e}", paths::display(&f.path)))
        } else if !of.iter().any(|f| f.has_ours()) || (name == "plugin" && !installed) {
            ("missing", "not installed".to_string())
        } else if name == "mcp"
            && let Some(f) = of.iter().find(|f| f.disabled(tool))
        {
            (
                "disabled",
                format!(
                    "disabled; set enabled to true for hallmark in {}",
                    paths::display(&f.path)
                ),
            )
        } else if of.iter().all(|f| f.is_current()) {
            ("ok", "up to date".to_string())
        } else if name != "plugin" && of.iter().any(|f| f.wrong_binary(&bin)) {
            ("outdated", "calls a different hall binary".to_string())
        } else {
            ("outdated", "from another version of hall".to_string())
        };
        parts.push(Part {
            name: name.into(),
            state: state.into(),
            detail,
        });
    }
    let ok = parts.iter().all(|p| p.state == "ok");
    // Setup keeps a disabled server disabled, so it is no fix for one.
    let fixable = parts
        .iter()
        .any(|p| p.state != "ok" && p.state != "disabled");
    Integration {
        engine: tool.name().into(),
        ok,
        parts,
        fix: fixable.then(|| format!("hall setup {}", tool.name())),
    }
}

/// Holds off other setups until dropped, so two at once don't undo each
/// other's merge.
pub fn lock() -> Result<fs::File> {
    fs::create_dir_all(user_dir())?;
    let f = fs::File::create(user_dir().join("setup.lock"))?;
    fs4::FileExt::lock(&f)?;
    Ok(f)
}

/// Writes the files that differ, or only says which would be. Nothing is
/// written when one can't be merged into. Returns (path, status).
pub fn install(
    tool: Tool,
    exe: &Path,
    cwd: &Path,
    dry_run: bool,
) -> Result<Vec<(PathBuf, &'static str)>> {
    let _lock = if dry_run { None } else { Some(lock()?) };
    let mut files = wanted(tool, exe);
    if tool == Tool::Antigravity {
        files.extend(old_antigravity(cwd)?);
    }
    for f in &files {
        if let Err(e) = &f.after {
            let shown = paths::display(&f.path);
            return Err(
                HallError::internal(format!("{shown} {e}; nothing was changed")).next([
                    format!("fix {shown}"),
                    format!("hall setup {}", tool.name()),
                ]),
            );
        }
    }
    let mut out = Vec::new();
    for f in files {
        let status = if f.is_current() {
            "skipped"
        } else if dry_run {
            "planned"
        } else {
            match f.after.as_deref() {
                Ok("") => fs::remove_file(&f.path)?,
                Ok(text) => write_atomic(&f.path, text)?,
                Err(_) => {}
            }
            "done"
        };
        out.push((f.path, status));
    }
    Ok(out)
}

/// Before ADR 0108 the hooks went in the repository's `.agents/hooks.json`,
/// in a shape Antigravity doesn't read. Takes them out, and only them.
fn old_antigravity(cwd: &Path) -> Result<Option<Wanted>> {
    let Ok(repo) = crate::repo::Repo::discover(cwd) else {
        return Ok(None);
    };
    let path = repo.main_root.join(".agents").join("hooks.json");
    let w = Wanted::new("hooks", path.clone(), |t| {
        let Ok(mut v) = serde_json::from_str::<Value>(t) else {
            return Ok(t.to_string());
        };
        let before = v.clone();
        let Some(hooks) = v.get_mut("hooks").and_then(Value::as_object_mut) else {
            return Ok(t.to_string());
        };
        for list in hooks.values_mut().filter_map(Value::as_array_mut) {
            list.retain(|h| !is_ours(h));
        }
        hooks.retain(|_, l| l.as_array().is_none_or(|a| !a.is_empty()));
        if v == before {
            Ok(t.to_string())
        } else if v == json!({ "hooks": {} }) {
            Ok(String::new())
        } else {
            Ok(pretty(&v))
        }
    });
    if w.before.is_none() || w.is_current() {
        return Ok(None);
    }
    // Only a file about to be rewritten has to be inside the checkout.
    check_path(&repo.main_root, &path)?;
    Ok(Some(w))
}

/// Where `path` under `root` really is: itself, or what its links lead to.
/// Checked before reading, writing or pruning in a checkout or the
/// marketplace; a link that leads out of `root` is refused.
pub fn check_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| HallError::usage("outside setup root"))?;
    let real_root = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut current = root.to_path_buf();
    let mut real = real_root.clone();
    for part in rel.iter() {
        current.extend([part]);
        real.extend([part]);
        match real.symlink_metadata() {
            Ok(m) if m.is_symlink() => {
                // A link to a file not made yet is followed by hand.
                let target = dunce::canonicalize(&real).ok().or_else(|| {
                    let to = real.parent()?.join(fs::read_link(&real).ok()?);
                    Some(
                        dunce::canonicalize(to.parent()?)
                            .ok()?
                            .join(to.file_name()?),
                    )
                });
                match target {
                    Some(t) if t.starts_with(&real_root) && !t.is_symlink() => real = t,
                    _ => {
                        return Err(HallError::usage(format!(
                            "refusing symbolic link {}: it leads out of {}",
                            paths::display(&current),
                            paths::display(root)
                        )));
                    }
                }
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(real)
}

/// Writes through a temporary file and a rename, so no reader sees half a
/// file. A link stays a link, and the file keeps its permissions.
pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::Builder::new().prefix(".hall-").tempfile_in(dir)?;
    std::io::Write::write_all(&mut tmp, text.as_bytes())?;
    match fs::metadata(&path) {
        Ok(m) => fs::set_permissions(tmp.path(), m.permissions())?,
        // A temporary file is private; a new settings file is an ordinary one.
        #[cfg(unix)]
        Err(_) => {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o644))?;
        }
        #[cfg(not(unix))]
        Err(_) => {}
    }
    tmp.persist(&path).map_err(|e| e.error)?;
    Ok(())
}

// ── merging ────────────────────────────────────────────────────────────────

type Merge<T> = std::result::Result<T, String>;

fn pretty(v: &Value) -> String {
    format!("{v:#}\n")
}

/// Edits a JSON object's text through `f`. Only the top-level members that
/// changed are rewritten: the rest keeps its order and layout.
pub fn merge_json(text: &str, f: impl FnOnce(&mut Value) -> Merge<()>) -> Merge<String> {
    let old: Value = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).map_err(|e| format!("is not valid JSON ({e})"))?
    };
    if !old.is_object() {
        return Err("is not a JSON object".into());
    }
    let mut new = old.clone();
    f(&mut new)?;
    if new == old {
        return Ok(text.to_string());
    }
    let mut out = text.to_string();
    for (k, v) in new.as_object().into_iter().flatten() {
        if old.get(k) != Some(v) {
            out = match set_member(&out, k, v) {
                Some(t) => t,
                None => return Ok(pretty(&new)),
            };
        }
    }
    let same = serde_json::from_str::<Value>(&out).is_ok_and(|v| v == new);
    Ok(if same { out } else { pretty(&new) })
}

fn set_member(text: &str, key: &str, v: &Value) -> Option<String> {
    let m = scan_object(text)?;
    let at = |indent: &str| format!("{v:#}").replace('\n', &format!("\n{indent}"));
    if let Some(&(_, ks, vs, ve)) = m.members.iter().find(|(k, ..)| k == key) {
        let value = at(line_indent(text, ks));
        return Some(format!("{}{value}{}", &text[..vs], &text[ve..]));
    }
    let &(_, ks, _, ve) = m.members.last()?;
    let indent = line_indent(text, ks);
    let member = format!(",\n{indent}{}: {}", json!(key), at(indent));
    Some(format!("{}{member}{}", &text[..ve], &text[ve..]))
}

fn object<'a>(v: &'a mut Value, key: &str) -> Merge<&'a mut Map<String, Value>> {
    object_in(v.as_object_mut().ok_or("is not a JSON object")?, key)
}

fn object_in<'a>(m: &'a mut Map<String, Value>, key: &str) -> Merge<&'a mut Map<String, Value>> {
    m.entry(key)
        .or_insert(json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("has a `{key}` that isn't an object"))
}

/// Registers `hall mcp`, keeping what else its entry says.
fn server(servers: &mut Map<String, Value>, command: Value, args: &[&str]) -> Merge<()> {
    let h = object_in(servers, "hallmark")?;
    h.insert("command".into(), command);
    h.insert("args".into(), json!(args));
    Ok(())
}

/// `.mcp.json`, for any tool that reads it (`hall setup mcp`).
pub fn merge_mcp(text: &str, exe: &str) -> Merge<String> {
    merge_json(text, |v| {
        server(object(v, "mcpServers")?, json!(exe), &["mcp"])
    })
}

/// Whether a hook handler is `<any hall> hook …`.
fn is_ours(handler: &Value) -> bool {
    hook_binary(handler).is_some()
}

fn hook_binary(handler: &Value) -> Option<String> {
    let (raw, suffix) = handler.get("command")?.as_str()?.rsplit_once(" hook ")?;
    let raw = raw.trim();
    let bin = if cfg!(windows) {
        raw.trim_matches('"').to_string()
    } else {
        let words = shlex::split(raw)?;
        if words.len() != 1 {
            return None;
        }
        words.into_iter().next()?
    };
    let name = bin.rsplit(['/', '\\']).next()?;
    // Engine-qualified hooks identify our installer even after a rename.
    let generated = matches!(
        suffix.split_whitespace().collect::<Vec<_>>().as_slice(),
        [
            "session-start"
                | "pre-invocation"
                | "user-prompt-submit"
                | "pre-tool-use"
                | "post-tool-use"
                | "stop"
                | "notification",
            "--engine",
            "codex" | "gemini" | "antigravity"
        ]
    );
    (generated || name == "hall" || name.eq_ignore_ascii_case("hall.exe")).then_some(bin)
}

fn stale_hook(v: &Value, bin: &str) -> bool {
    match v {
        Value::Array(a) => a.iter().any(|h| stale_hook(h, bin)),
        Value::Object(o) => {
            hook_binary(v).is_some_and(|b| b != bin) || o.values().any(|h| stale_hook(h, bin))
        }
        _ => false,
    }
}

/// Puts one group per event under `hooks`, in the place an older one had,
/// and takes every other Hallmark handler out.
fn merge_hooks(
    v: &mut Value,
    events: &[(&str, &str, &str)],
    command: &dyn Fn(&str) -> String,
    timeout: u64,
) -> Merge<()> {
    let hooks = object(v, "hooks")?;
    for (event, sub, matcher) in events {
        let mut group = json!({ "hooks": [
            { "type": "command", "command": command(sub), "timeout": timeout }
        ] });
        if !matcher.is_empty() {
            group["matcher"] = json!(matcher);
        }
        let groups = hooks
            .entry(*event)
            .or_insert(json!([]))
            .as_array_mut()
            .ok_or_else(|| format!("has `{event}` hooks that aren't a list"))?;
        let mut place = None;
        let mut kept = Vec::new();
        for mut g in std::mem::take(groups) {
            if let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                let n = list.len();
                list.retain(|h| !is_ours(h));
                if list.len() < n {
                    place = place.or(Some(kept.len()));
                    if list.is_empty() {
                        continue;
                    }
                }
            }
            kept.push(g);
        }
        kept.insert(place.unwrap_or(kept.len()), group);
        *groups = kept;
    }
    Ok(())
}

/// `[mcp_servers.hallmark]` in Codex's config, with its comments kept.
fn merge_toml(text: &str, bin: &str) -> Merge<String> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| format!("is not valid TOML ({})", e.message()))?;
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        toml_edit::Item::Table(t)
    });
    let hallmark = servers
        .as_table_like_mut()
        .ok_or("has an `mcp_servers` that isn't a table")?
        .entry("hallmark")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .ok_or("has an `mcp_servers.hallmark` that isn't a table")?;
    if hallmark.get("command").and_then(|c| c.as_str()) != Some(bin) {
        hallmark.insert("command", toml_edit::value(bin));
    }
    let args = hallmark.get("args").and_then(|a| a.as_array());
    if !args.is_some_and(|a| a.len() == 1 && a.get(0).and_then(|x| x.as_str()) == Some("mcp")) {
        let list: toml_edit::Array = ["mcp"].into_iter().collect();
        hallmark.insert("args", toml_edit::value(list));
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_keeps_the_rest_as_it_was() {
        let text = "{\n  \"z\": 1,\n  \"mcp\": {\"mine\": {}},\n  \"a\": [1,2]\n}\n";
        let set = |t: &str| {
            merge_json(t, |v| {
                object(v, "mcp")?.insert("hallmark".into(), json!(1));
                Ok(())
            })
        };
        let out = set(text).unwrap();
        assert!(out.starts_with("{\n  \"z\": 1,\n"), "{out}");
        assert!(out.ends_with("\"a\": [1,2]\n}\n"), "{out}");
        assert_eq!(set(&out).unwrap(), out);
        assert!(set("{ // mine\n}").unwrap_err().contains("not valid JSON"));
        assert!(set("[]").is_err());
    }

    #[test]
    fn toml_keeps_comments_and_your_keys() {
        let text = "# mine\nmodel = \"x\"\n\n[mcp_servers.hallmark]\ncommand = \"/old/hall\"\nenabled = false # off\n";
        let out = merge_toml(text, "/new/hall").unwrap();
        assert!(out.contains("# mine") && out.contains("enabled = false # off"));
        assert!(out.contains("command = \"/new/hall\"") && !out.contains("/old/hall"));
        assert_eq!(merge_toml(&out, "/new/hall").unwrap(), out);
    }

    #[test]
    fn old_hooks_are_replaced_in_place() {
        let mut v = json!({ "hooks": { "Stop": [
            { "hooks": [{ "command": "\"/old bin/hall\" hook stop" }] },
            { "hooks": [{ "command": "mine" }, { "command": "/older/hall hook stop" }] },
        ] } });
        let cmd = |s: &str| format!("/new/hall hook {s} --engine codex");
        merge_hooks(&mut v, &[("Stop", "stop", "")], &cmd, 10).unwrap();
        let stop = v["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2, "{v}");
        assert_eq!(
            stop[0]["hooks"][0]["command"],
            "/new/hall hook stop --engine codex"
        );
        assert_eq!(stop[1]["hooks"], json!([{ "command": "mine" }]));
    }
}
