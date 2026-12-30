//! `hall setup`: every step of setting Hallmark up, in one command (see
//! [`all`]). `hall setup claude`: install the plugin for Claude Code at user level,
//! through a local marketplace (docs/decisions/0009), and with
//! `--statusline`, point Claude Code's status line at `hall statusline`
//! (docs/decisions/0023).

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use crate::cli::{SetupArgs, SetupTarget};
use crate::error::{ErrorCode, HallError, Result};
use crate::output::{Mode, Render, Response};
use crate::paths;
use crate::plugin::{self, MARKETPLACE, PLUGIN};
use crate::repo::user_dir;

#[derive(Debug, Serialize, JsonSchema)]
pub struct SetupOut {
    pub target: String,
    pub marketplace_dir: String,
    /// The `hall` binary the hooks call.
    pub hall: String,
    pub dry_run: bool,
    /// The files written under `marketplace_dir`, relative to it: the
    /// plugin's hooks, skills, agents and schemas, and the marketplace.
    pub plugin_files: Vec<String>,
    /// With `--statusline`: the settings file and the command written to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statusline: Option<StatusLineOut>,
    /// What the wizard set, as `key = value`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Serialize, serde::Deserialize, JsonSchema)]
pub struct StatusLineOut {
    /// Claude Code's user settings file.
    pub settings: String,
    /// The `statusLine.command` Hallmark sets.
    pub command: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Step {
    pub command: String,
    /// done, skipped, failed, planned
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Render for SetupOut {
    fn render(&self) -> String {
        let mut s = if self.target == "claude" {
            format!(
                "{} the Hallmark plugin for Claude Code (hooks call {}).\n\n",
                if self.dry_run {
                    "Would install"
                } else {
                    "Installed"
                },
                self.hall
            )
        } else {
            format!(
                "{} Hallmark integration for {} (using {}).\n\n",
                if self.dry_run {
                    "Would set up"
                } else {
                    "Set up"
                },
                self.target,
                self.hall
            )
        };
        for st in &self.steps {
            s.push_str(&format!("  [{}] {}\n", st.status, st.command));
            if let Some(d) = &st.detail {
                s.push_str(&format!("        {d}\n"));
            }
        }
        if !self.settings.is_empty() {
            s.push_str("\nSettings:\n");
            for k in &self.settings {
                s.push_str(&format!("  {k}\n"));
            }
        }
        s.push_str(&format!(
            "\nPlugin files ({}) in {}:\n",
            self.plugin_files.len(),
            self.marketplace_dir
        ));
        for f in &self.plugin_files {
            s.push_str(&format!("  {f}\n"));
        }
        if let Some(sl) = &self.statusline {
            s.push_str(&format!(
                "\nStatus line: {} (in {})\n",
                sl.command, sl.settings
            ));
        }
        s
    }
}

fn claude_bin() -> String {
    crate::config::Tool::Claude.command()
}

pub(super) fn step(command: String, status: &str, detail: Option<String>) -> Step {
    Step {
        command,
        status: status.into(),
        detail,
    }
}

pub fn setup(cwd: &Path, a: SetupArgs, mode: Mode) -> Result<Response> {
    match a.target {
        Some(_) if a.interactive => Err(HallError::usage("--interactive goes with `hall setup`")
            .next(["hall setup --interactive"])),
        Some(SetupTarget::Claude) => {
            if a.force && !a.statusline {
                return Err(HallError::usage("--force goes with --statusline")
                    .next(["hall setup claude --statusline --force"]));
            }
            claude(&a)
        }
        Some(SetupTarget::Antigravity) => antigravity(cwd, &a),
        Some(SetupTarget::Codex) => mcp_harness(cwd, &a, "codex", crate::config::Tool::Codex),
        Some(SetupTarget::OpenCode) => {
            mcp_harness(cwd, &a, "opencode", crate::config::Tool::OpenCode)
        }
        Some(SetupTarget::Mcp) => mcp_setup(cwd, &a),
        Some(SetupTarget::GitHooks) => git_hooks_setup(cwd, &a),
        None => all(cwd, &a, mode),
    }
}

fn antigravity(cwd: &Path, a: &SetupArgs) -> Result<Response> {
    let exe = paths::normalize(&std::env::current_exe()?);
    let exe_str = paths::display(&exe);
    let agy_bin = crate::config::Tool::Antigravity.command();
    let mut steps = Vec::new();
    match crate::engine::probe_cli(&agy_bin) {
        Some(v) => steps.push(step(format!("{agy_bin} --version"), "done", Some(v))),
        None => steps.push(step(
            format!("{agy_bin} --version"),
            "skipped",
            Some("not found on PATH; set `[tools] antigravity` or install `agy`".into()),
        )),
    }

    // Merge Hallmark entries into `.agents/hooks.json` in the repo root (or user
    // config dir outside a repo), preserving any existing non-Hallmark hooks.
    let base_dir = crate::repo::Repo::discover(cwd)
        .map(|r| r.main_root.join(".agents"))
        .unwrap_or_else(|_| user_dir().join("antigravity"));
    let hooks_path = base_dir.join("hooks.json");
    let cmd_prefix = if exe_str.contains(' ') {
        format!("\"{exe_str}\"")
    } else {
        exe_str.clone()
    };
    let hooks_body = merge_antigravity_hooks(&hooks_path, &cmd_prefix)?;
    let shown = format!("write {}", paths::display(&hooks_path));
    if a.dry_run {
        steps.push(step(shown, "planned", None));
    } else {
        std::fs::create_dir_all(&base_dir)?;
        std::fs::write(&hooks_path, serde_json::to_string_pretty(&hooks_body)?)?;
        steps.push(step(shown, "done", None));
    }

    let out = SetupOut {
        target: "antigravity".into(),
        marketplace_dir: paths::display(&base_dir),
        hall: exe_str,
        dry_run: a.dry_run,
        plugin_files: vec!["hooks.json".into()],
        statusline: None,
        settings: Vec::new(),
        steps,
    };
    Ok(Response::new(
        out,
        vec![
            "hall engines".into(),
            "hall setup mcp".into(),
            "hall doctor".into(),
        ],
    ))
}

fn is_hall_hook_command(cmd: &str, sub: &str) -> bool {
    let suffix = format!(" hook {sub}");
    let Some(bin) = cmd.trim().strip_suffix(&suffix) else {
        return false;
    };
    let bin = bin.trim().trim_matches('"');
    let name = bin.rsplit(['/', '\\']).next().unwrap_or(bin);
    name == "hall" || name.eq_ignore_ascii_case("hall.exe")
}

/// Merges Hallmark's Antigravity hook entries into `path`, preserving existing
/// top-level keys, other hook events, and non-Hallmark hook entries. Repeating
/// it updates any existing Hallmark entry in place without creating duplicates.
fn merge_antigravity_hooks(path: &Path, cmd_prefix: &str) -> Result<Value> {
    let mut doc: Value = match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => {
            let v: Value = serde_json::from_str(&text).map_err(|e| {
                HallError::internal(format!(
                    "{} is not valid JSON ({e}); it was left unchanged",
                    paths::display(path)
                ))
            })?;
            if !v.is_object() {
                return Err(HallError::internal(format!(
                    "{} is not a JSON object; it was left unchanged",
                    paths::display(path)
                )));
            }
            v
        }
        Ok(_) => serde_json::json!({}),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(e.into()),
    };

    if !doc.get("hooks").is_some_and(Value::is_object) {
        doc["hooks"] = serde_json::json!({});
    }
    let hooks = doc["hooks"].as_object_mut().expect("object");
    const EVENTS: [(&str, &str); 4] = [
        ("SessionStart", "session-start"),
        ("PreToolUse", "pre-tool-use"),
        ("PostToolUse", "post-tool-use"),
        ("Stop", "stop"),
    ];
    for (event, sub) in EVENTS {
        let desired_cmd = format!("{cmd_prefix} hook {sub}");
        let entry = hooks
            .entry(event.to_string())
            .or_insert_with(|| serde_json::json!([]));
        if !entry.is_array() {
            *entry = serde_json::json!([]);
        }
        let arr = entry.as_array_mut().expect("array");
        let mut updated = false;
        arr.retain_mut(|item| {
            let is_hall = item
                .get("command")
                .and_then(Value::as_str)
                .is_some_and(|c| is_hall_hook_command(c, sub));
            if !is_hall {
                return true;
            }
            if !updated {
                item["command"] = Value::String(desired_cmd.clone());
                updated = true;
                true
            } else {
                false
            }
        });
        if !updated {
            arr.push(serde_json::json!({"command": desired_cmd}));
        }
    }
    Ok(doc)
}

fn mcp_harness(
    cwd: &Path,
    a: &SetupArgs,
    name: &str,
    tool: crate::config::Tool,
) -> Result<Response> {
    let exe = paths::normalize(&std::env::current_exe()?);
    let exe_str = paths::display(&exe);
    let bin = tool.command();
    let mut steps = Vec::new();
    match crate::engine::probe_cli(&bin) {
        Some(v) => steps.push(step(format!("{bin} --version"), "done", Some(v))),
        None => steps.push(step(
            format!("{bin} --version"),
            "skipped",
            Some(format!("not found on PATH; set `[tools] {name}`")),
        )),
    }
    let mcp_path = crate::repo::Repo::discover(cwd)
        .map(|r| r.main_root.join(".mcp.json"))
        .unwrap_or_else(|_| user_dir().join("mcp.json"));
    write_mcp_file(&mcp_path, &exe_str, a.dry_run, &mut steps)?;

    let out = SetupOut {
        target: name.into(),
        marketplace_dir: paths::display(mcp_path.parent().unwrap_or(&mcp_path)),
        hall: exe_str,
        dry_run: a.dry_run,
        plugin_files: vec![
            mcp_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".mcp.json".into()),
        ],
        statusline: None,
        settings: Vec::new(),
        steps,
    };
    Ok(Response::new(
        out,
        vec![
            "hall setup git-hooks".into(),
            "hall engines".into(),
            "hall doctor".into(),
        ],
    ))
}

fn mcp_setup(cwd: &Path, a: &SetupArgs) -> Result<Response> {
    let exe = paths::normalize(&std::env::current_exe()?);
    let exe_str = paths::display(&exe);
    let mcp_path = crate::repo::Repo::discover(cwd)
        .map(|r| r.main_root.join(".mcp.json"))
        .unwrap_or_else(|_| user_dir().join("mcp.json"));
    let mut steps = Vec::new();
    write_mcp_file(&mcp_path, &exe_str, a.dry_run, &mut steps)?;
    let out = SetupOut {
        target: "mcp".into(),
        marketplace_dir: paths::display(mcp_path.parent().unwrap_or(&mcp_path)),
        hall: exe_str,
        dry_run: a.dry_run,
        plugin_files: vec![".mcp.json".into()],
        statusline: None,
        settings: Vec::new(),
        steps,
    };
    Ok(Response::new(
        out,
        vec!["hall mcp --list".into(), "hall doctor".into()],
    ))
}

fn write_mcp_file(path: &Path, exe: &str, dry_run: bool, steps: &mut Vec<Step>) -> Result<()> {
    let mut doc: Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|v: &Value| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    if !doc.get("mcpServers").is_some_and(Value::is_object) {
        doc["mcpServers"] = serde_json::json!({});
    }
    doc["mcpServers"]["hallmark"] = serde_json::json!({
        "command": exe,
        "args": ["mcp"]
    });
    let shown = format!("register hallmark MCP server in {}", paths::display(path));
    if dry_run {
        steps.push(step(shown, "planned", None));
    } else {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&doc)?)?;
        steps.push(step(shown, "done", None));
    }
    Ok(())
}

fn git_hooks_setup(cwd: &Path, a: &SetupArgs) -> Result<Response> {
    let repo = crate::repo::Repo::discover(cwd)?;
    repo.require_init()?;
    let exe = paths::normalize(&std::env::current_exe()?);
    let st = crate::git_hooks::install(&repo, &exe, a.dry_run)?;
    let step_status = if a.dry_run {
        "planned"
    } else if st.mode == "hallmark" {
        "done"
    } else {
        "skipped"
    };
    let steps = vec![step(
        "install git hooks (pre-commit, post-commit, pre-push)".into(),
        step_status,
        Some(st.detail.clone()),
    )];
    let out = SetupOut {
        target: "git-hooks".into(),
        marketplace_dir: st
            .hooks_dir
            .unwrap_or_else(|| paths::display(&repo.hall.root.join("hooks"))),
        hall: paths::display(&exe),
        dry_run: a.dry_run,
        plugin_files: st.installed,
        statusline: None,
        settings: Vec::new(),
        steps,
    };
    Ok(Response::new(
        out,
        vec!["hall doctor --factory".into(), "hall status".into()],
    ))
}

fn claude(a: &SetupArgs) -> Result<Response> {
    let exe = paths::normalize(&std::env::current_exe()?);
    let dir = user_dir().join("claude-plugin");
    let claude = claude_bin();
    let dir_s = dir.to_string_lossy().to_string();

    // Decide about the status line first, so a refusal changes nothing.
    let statusline = if a.statusline {
        let settings = settings_path()?;
        let command = statusline_command(&exe);
        let plan = plan_statusline(&settings, &command, a.force)?;
        Some((settings, command, plan))
    } else {
        None
    };

    let mut plugin_files: Vec<String> = plugin::FILES
        .iter()
        .map(|(rel, _)| format!("plugins/{PLUGIN}/{rel}"))
        .collect();
    plugin_files.push(".claude-plugin/marketplace.json".into());

    let mut steps = vec![step(
        format!("write the plugin to {}", paths::display(&dir)),
        if a.dry_run { "planned" } else { "done" },
        None,
    )];
    if !a.dry_run {
        // Start clean, so files a newer plugin dropped don't linger.
        let plugin_dir = dir.join("plugins").join(PLUGIN);
        if plugin_dir.exists() {
            std::fs::remove_dir_all(&plugin_dir)?;
        }
        plugin::extract(&dir, &exe)?;
    }

    // (arguments, required). `add` and `install` report "already" when there
    // is nothing to do; the updates refresh an existing install and may fail
    // harmlessly on a fresh one (ADR 0009).
    let plan: [(Vec<String>, bool); 4] = [
        (
            args(&["plugin", "marketplace", "add", &dir_s, "--scope", "user"]),
            true,
        ),
        (
            args(&["plugin", "marketplace", "update", MARKETPLACE]),
            false,
        ),
        (
            args(&[
                "plugin",
                "install",
                &format!("{PLUGIN}@{MARKETPLACE}"),
                "--scope",
                "user",
            ]),
            true,
        ),
        (
            args(&[
                "plugin",
                "update",
                &format!("{PLUGIN}@{MARKETPLACE}"),
                "--scope",
                "user",
            ]),
            false,
        ),
    ];
    for (argv, required) in &plan {
        let shown = format!("{claude} {}", argv.join(" "));
        if a.dry_run {
            steps.push(step(shown, "planned", None));
            continue;
        }
        let out = crate::process::command(&claude).args(argv).output();
        if !required {
            let ok = out.map(|o| o.status.success()).unwrap_or(false);
            steps.push(step(shown, if ok { "done" } else { "skipped" }, None));
            continue;
        }
        let out = out.map_err(|e| {
            HallError::new(
                ErrorCode::CommandFailed,
                format!("could not run {claude}: {e}"),
            )
            .next([
                "install Claude Code: https://claude.com/claude-code",
                "hall doctor",
            ])
        })?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let already = text.to_ascii_lowercase().contains("already");
        if out.status.success() || already {
            steps.push(step(
                shown,
                if already { "skipped" } else { "done" },
                already.then(|| "already present".into()),
            ));
        } else {
            return Err(HallError::new(
                ErrorCode::CommandFailed,
                format!("`{shown}` failed: {}", text.trim()),
            )
            .next(["hall setup claude --dry-run", "hall doctor"]));
        }
    }

    let statusline = match statusline {
        None => None,
        Some((settings, command, plan)) => {
            let shown = format!("set statusLine in {}", paths::display(&settings));
            match plan {
                StatusPlan::Unchanged => {
                    steps.push(step(shown, "skipped", Some("already set".into())))
                }
                StatusPlan::Write { text, replaced } => {
                    let detail = replaced.map(|old| format!("replaces `{old}`"));
                    if a.dry_run {
                        steps.push(step(shown, "planned", detail));
                    } else {
                        write_atomic(&settings, &text)?;
                        steps.push(step(shown, "done", detail));
                    }
                }
            }
            Some(StatusLineOut {
                settings: paths::display(&settings),
                command,
            })
        }
    };

    let out = SetupOut {
        target: "claude".into(),
        marketplace_dir: paths::display(&dir),
        hall: paths::display(&exe),
        dry_run: a.dry_run,
        plugin_files,
        statusline,
        settings: Vec::new(),
        steps,
    };
    let mut next: Vec<String> = Vec::new();
    if a.dry_run {
        next.push(
            match (a.statusline, a.force) {
                (true, true) => "hall setup claude --statusline --force",
                (true, false) => "hall setup claude --statusline",
                _ => "hall setup claude",
            }
            .into(),
        );
    }
    next.extend(
        [
            "hall init",
            "hall daemon start --at-login",
            "hall notify test",
            "hall doctor",
            "restart Claude Code to load the plugin",
        ]
        .map(String::from),
    );
    Ok(Response::new(out, next))
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

// ── the status line ────────────────────────────────────────────────────────

/// Claude Code's user settings: `HALL_CLAUDE_SETTINGS`, else
/// `$CLAUDE_CONFIG_DIR/settings.json`, else `~/.claude/settings.json`.
fn settings_path() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("HALL_CLAUDE_SETTINGS") {
        return Ok(PathBuf::from(p));
    }
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Ok(PathBuf::from(d).join("settings.json"));
    }
    dirs::home_dir()
        .map(|h| h.join(".claude").join("settings.json"))
        .ok_or_else(|| {
            HallError::internal("no home directory to find Claude Code's settings in")
                .next(["HALL_CLAUDE_SETTINGS=<path> hall setup claude --statusline"])
        })
}

/// `<abs path to hall> statusline`, quoted like the hook commands.
fn statusline_command(exe: &Path) -> String {
    let exe = exe.to_string_lossy();
    if exe.contains(' ') {
        format!("\"{exe}\" statusline")
    } else {
        format!("{exe} statusline")
    }
}

/// Whether a status line command is Hallmark's, from any install path.
fn is_hall_statusline(cmd: &str) -> bool {
    let Some(bin) = cmd.trim().strip_suffix(" statusline") else {
        return false;
    };
    let bin = bin.trim().trim_matches('"');
    let name = bin.rsplit(['/', '\\']).next().unwrap_or(bin);
    name == "hall" || name.eq_ignore_ascii_case("hall.exe")
}

#[derive(Debug, PartialEq)]
enum StatusPlan {
    Unchanged,
    /// The new settings file, and the command it replaces, if any.
    Write {
        text: String,
        replaced: Option<String>,
    },
}

fn plan_statusline(settings: &Path, command: &str, force: bool) -> Result<StatusPlan> {
    let text = match std::fs::read_to_string(settings) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let shown = paths::display(settings);
    let invalid = |why: String| {
        HallError::internal(format!("{shown} {why}; it was left unchanged"))
            .next([format!("fix {shown}"), "hall setup claude".into()])
    };
    let desired = serde_json::json!({ "type": "command", "command": command });
    if text.trim().is_empty() {
        let new = format!(
            "{}\n",
            serde_json::to_string_pretty(&serde_json::json!({ "statusLine": desired }))?
        );
        return Ok(StatusPlan::Write {
            text: new,
            replaced: None,
        });
    }
    let old: Value =
        serde_json::from_str(&text).map_err(|e| invalid(format!("is not valid JSON ({e})")))?;
    let Some(obj) = old.as_object() else {
        return Err(invalid("is not a JSON object".into()));
    };
    let mut replaced = None;
    if let Some(cur) = obj.get("statusLine") {
        let cur_cmd = cur.get("command").and_then(Value::as_str).unwrap_or("");
        if cur.get("type").and_then(Value::as_str) == Some("command") && cur_cmd == command {
            return Ok(StatusPlan::Unchanged);
        }
        if !force && !is_hall_statusline(cur_cmd) {
            return Err(HallError::new(
                ErrorCode::Usage,
                format!("{shown} already has a status line: {cur}"),
            )
            .next([
                "hall setup claude --statusline --force",
                "hall setup claude",
            ]));
        }
        replaced = Some(if cur_cmd.is_empty() {
            cur.to_string()
        } else {
            cur_cmd.to_string()
        });
    }
    let new =
        merge_status_line(&text, command).ok_or_else(|| invalid("could not be edited".into()))?;
    // Everything but statusLine must survive the edit untouched.
    let mut check: Value = serde_json::from_str(&new)
        .map_err(|e| HallError::internal(format!("editing {shown} broke it: {e}")))?;
    let got = check.as_object_mut().and_then(|o| o.remove("statusLine"));
    let mut rest = old.clone();
    if let Some(o) = rest.as_object_mut() {
        o.remove("statusLine");
    }
    if got.as_ref() != Some(&desired) || check != rest {
        return Err(HallError::internal(format!(
            "editing {shown} would change more than statusLine; it was left unchanged"
        )));
    }
    Ok(StatusPlan::Write {
        text: new,
        replaced,
    })
}

/// Sets the top-level `statusLine` in a JSON object's text, keeping every
/// other byte (key order, formatting) as it was. `None` if the text isn't a
/// JSON object.
fn merge_status_line(text: &str, command: &str) -> Option<String> {
    let cmd = serde_json::to_string(command).ok()?;
    let render = |indent: &str| {
        if indent.is_empty() {
            format!("{{\"type\":\"command\",\"command\":{cmd}}}")
        } else {
            format!(
                "{{\n{indent}{indent}\"type\": \"command\",\n{indent}{indent}\"command\": {cmd}\n{indent}}}"
            )
        }
    };
    let m = scan_object(text)?;
    if let Some(&(_, ks, vs, ve)) = m.members.iter().find(|(k, ..)| k == "statusLine") {
        let indent = line_indent(text, ks);
        return Some(format!("{}{}{}", &text[..vs], render(indent), &text[ve..]));
    }
    match m.members.last() {
        Some(&(_, ks, _, ve)) => {
            let indent = line_indent(text, ks);
            let member = if indent.is_empty() {
                format!(",\"statusLine\":{}", render(""))
            } else {
                format!(",\n{indent}\"statusLine\": {}", render(indent))
            };
            Some(format!("{}{member}{}", &text[..ve], &text[ve..]))
        }
        None => Some(format!(
            "{}{{\n  \"statusLine\": {}\n}}{}",
            &text[..m.open],
            render("  "),
            &text[m.close + 1..]
        )),
    }
}

/// The whitespace before a key on its line, or "" if the key isn't first on
/// its line.
fn line_indent(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let ind = &text[start..at];
    if ind.chars().all(|c| c == ' ' || c == '\t') {
        ind
    } else {
        ""
    }
}

struct Members {
    /// (key, key start, value start, value end), as byte offsets.
    members: Vec<(String, usize, usize, usize)>,
    open: usize,
    close: usize,
}

/// The members of the top-level JSON object in `s`, assumed valid JSON.
fn scan_object(s: &str) -> Option<Members> {
    let b = s.as_bytes();
    let open = skip_ws(b, 0);
    if b.get(open) != Some(&b'{') {
        return None;
    }
    let mut members = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return Some(Members {
            members,
            open,
            close: i,
        });
    }
    loop {
        let ks = i;
        let ke = skip_string(b, ks)?;
        let key: String = serde_json::from_str(&s[ks..ke]).ok()?;
        i = skip_ws(b, ke);
        if b.get(i) != Some(&b':') {
            return None;
        }
        let vs = skip_ws(b, i + 1);
        let ve = skip_value(b, vs)?;
        members.push((key, ks, vs, ve));
        i = skip_ws(b, ve);
        match b.get(i)? {
            b',' => i = skip_ws(b, i + 1),
            b'}' => {
                return Some(Members {
                    members,
                    open,
                    close: i,
                });
            }
            _ => return None,
        }
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// `b[i]` is a quote; returns the index just past the closing quote.
fn skip_string(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'"') {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

fn skip_value(b: &[u8], i: usize) -> Option<usize> {
    match b.get(i)? {
        b'"' => skip_string(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut j = i;
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = skip_string(b, j)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']') && !b[j].is_ascii_whitespace()
            {
                j += 1;
            }
            (j > i).then_some(j)
        }
    }
}

/// Writes through a temporary file and a rename, so Claude Code never reads
/// a half-written settings file.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".hall-tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

// ── hall setup: everything ──────────────────────────────────────────────────

/// `hall setup`: the plugin and status line, this repo, the daemon at
/// login, a phone topic, then `hall doctor`. Every step is idempotent and
/// reported; a failed step doesn't stop the others. The first time on a
/// terminal (no user config yet, or a repo without `.hallmark.toml`), and
/// with `--interactive`, the wizard asks its questions first, and nothing
/// happens if you cancel (ADR 0055).
fn all(cwd: &Path, a: &SetupArgs, mode: Mode) -> Result<Response> {
    use super::wizard::{self, Ask, Phone};
    use crate::cli::{DaemonAction, DaemonArgs, InitArgs, NotifyAction, NotifyArgs};
    let user_file = crate::config::UserConfig::path();
    let repo_before = crate::repo::Repo::discover(cwd).ok();
    let already_initialized = repo_before.as_ref().is_some_and(|r| r.initialized());
    let first = wizard::first_run(
        user_file.is_file(),
        repo_before
            .as_ref()
            .map(|r| r.main_root.join(crate::config::FILE_NAME).is_file()),
    );
    let can_ask = wizard::can_ask(mode);
    if a.interactive && !can_ask {
        return Err(HallError::usage(
            "--interactive asks questions, so it runs only on a terminal",
        )
        .next([
            "hall config list",
            "hall config set <key> <value>",
            "hall setup",
        ]));
    }
    let ask_step = "ask about every setting";
    let mut steps = Vec::new();
    let plan = if wizard::asks(a.interactive, a.defaults, first, can_ask) {
        let ctx = wizard::context(cwd);
        let plan = wizard::run(&ctx, Ask::SETUP, std::io::stdin().lock(), std::io::stderr())?;
        steps.push(if plan.skipped {
            step(
                ask_step.into(),
                "skipped",
                Some("skipped for now: the defaults; `hall setup --interactive` asks again".into()),
            )
        } else {
            step(
                ask_step.into(),
                "done",
                Some(format!("{} to write", plan.changes.len())),
            )
        });
        Some(plan)
    } else {
        let why = if a.defaults {
            "--defaults"
        } else if !first {
            "already set up; `hall setup --interactive` asks again"
        } else {
            "not on a terminal; `hall setup --interactive` asks on one, and `hall config` sets any key"
        };
        steps.push(step(ask_step.into(), "skipped", Some(why.into())));
        None
    };
    let exe = paths::normalize(&std::env::current_exe()?);
    let shown = paths::display(&exe);
    let planned = |command: &str| step(command.to_string(), "planned", None);
    let mut next: Vec<String> = Vec::new();

    // 1. Which hall the hooks and the daemon will run.
    if shown.contains("/target/debug/") || shown.contains("/target/release/") {
        steps.push(step(
            format!("use {shown}"),
            "warn",
            Some(
                "this is a build directory, and the plugin and the daemon will run this file. \
                 Install hall (`cargo install --path . --locked`) and run `hall setup` from \
                 the installed copy."
                    .into(),
            ),
        ));
    } else {
        steps.push(step(format!("use {shown}"), "done", None));
        steps.push(path_step(&exe, a.dry_run));
    }

    // 2. The Claude Code plugin, and the status line unless told not to.
    let mut claude_args = SetupArgs {
        target: Some(SetupTarget::Claude),
        dry_run: a.dry_run,
        statusline: !a.no_statusline,
        force: a.force,
        no_statusline: a.no_statusline,
        no_daemon: a.no_daemon,
        no_notify: a.no_notify,
        interactive: false,
        defaults: true,
    };
    let mut plugin_files = Vec::new();
    let mut statusline = None;
    let mut result = claude(&claude_args);
    if let Err(e) = &result
        && e.code == ErrorCode::Usage
        && claude_args.statusline
    {
        // Someone else's status line: keep it, install the rest.
        steps.push(step(
            "set Claude Code's status line to hall statusline".into(),
            "skipped",
            Some(e.message.clone()),
        ));
        next.push("hall setup claude --statusline --force".into());
        claude_args.statusline = false;
        result = claude(&claude_args);
    }
    match result {
        Ok(r) => {
            let sub = r.value["steps"].as_array().cloned().unwrap_or_default();
            let failed = sub.iter().any(|s| s["status"] == "failed");
            plugin_files =
                serde_json::from_value(r.value["plugin_files"].clone()).unwrap_or_default();
            statusline = serde_json::from_value(r.value["statusline"].clone())
                .ok()
                .flatten();
            steps.push(step(
                format!(
                    "hall setup claude{}",
                    if claude_args.statusline {
                        " --statusline"
                    } else {
                        ""
                    }
                ),
                if a.dry_run {
                    "planned"
                } else if failed {
                    "failed"
                } else {
                    "done"
                },
                Some(format!(
                    "{} plugin files; restart Claude Code to load them",
                    plugin_files.len()
                )),
            ));
        }
        Err(e) => steps.push(step("hall setup claude".into(), "failed", Some(e.message))),
    }

    // 3. This repository.
    match crate::repo::Repo::discover(cwd) {
        Err(_) => steps.push(step(
            "hall init".into(),
            "skipped",
            Some("not in a git repository".into()),
        )),
        Ok(_) if a.dry_run => steps.push(planned("hall init")),
        Ok(_) => match super::init::init(
            cwd,
            InitArgs {
                capture: None,
                base: None,
                no_claude_md: false,
                defaults: true,
                git_hooks: false,
            },
            mode,
        ) {
            Ok(r) => {
                let created: Vec<String> =
                    serde_json::from_value(r.value["created"].clone()).unwrap_or_default();
                let detail = if created.is_empty() {
                    "already set up".to_string()
                } else {
                    next.push(format!(
                        "git add {} && git commit -m \"Adopt Hallmark\"",
                        created.join(" ")
                    ));
                    format!("wrote {}", created.join(", "))
                };
                steps.push(step("hall init".into(), "done", Some(detail)));
            }
            Err(e) => steps.push(step("hall init".into(), "failed", Some(e.message))),
        },
    }

    // 3a. Your user config, with the defaults, once. The wizard's answers
    // are edits to it, so its comments survive them.
    let write_user = format!("write {}", paths::display(&user_file));
    if user_file.is_file() {
        steps.push(step(write_user, "skipped", Some("already present".into())));
    } else if a.dry_run {
        steps.push(planned(&write_user));
    } else {
        let dir = user_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        match std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&user_file, crate::config::render_initial_user()))
        {
            Ok(()) => steps.push(step(write_user, "done", Some("the defaults".into()))),
            Err(e) => steps.push(step(write_user, "failed", Some(e.to_string()))),
        }
    }

    // 3b. The wizard's answers, written once the files exist.
    let mut settings = Vec::new();
    if let Some(plan) = &plan
        && !plan.changes.is_empty()
    {
        let mut failed = Vec::new();
        for c in &plan.changes {
            let res = super::config::file_for(cwd, c.scope).and_then(|path| {
                if a.dry_run {
                    Ok(true)
                } else {
                    super::config::write(c.scope, &path, &c.key, c.value.clone())
                }
            });
            match res {
                Ok(_) => settings.push(c.shown()),
                Err(e) => failed.push(format!("{}: {}", c.key, e.message)),
            }
        }
        let keys: Vec<&str> = plan.changes.iter().map(|c| c.key.as_str()).collect();
        steps.push(step(
            "hall config set".into(),
            if !failed.is_empty() {
                "failed"
            } else if a.dry_run {
                "planned"
            } else {
                "done"
            },
            Some(if failed.is_empty() {
                keys.join(", ")
            } else {
                failed.join("; ")
            }),
        ));
    }
    let no_daemon = a.no_daemon || plan.as_ref().is_some_and(|p| !p.daemon);
    let no_notify = a.no_notify || plan.as_ref().is_some_and(|p| p.phone == Phone::Off);

    // 4. The daemon, at login; restarted when this hall is newer than it.
    if no_daemon {
        steps.push(step("hall daemon start --at-login".into(), "skipped", None));
    } else if a.dry_run {
        steps.push(planned("hall daemon start --at-login"));
    } else {
        let mut detail = Vec::new();
        if daemon_is_stale(&exe) {
            let _ = super::daemon::daemon(
                cwd,
                DaemonArgs {
                    action: DaemonAction::Stop { at_login: false },
                },
            );
            detail.push("restarted it on the new hall".to_string());
        }
        match super::daemon::daemon(
            cwd,
            DaemonArgs {
                action: DaemonAction::Start { at_login: true },
            },
        ) {
            Ok(r) => {
                if let Some(n) = r.value["note"].as_str() {
                    detail.push(n.to_string());
                }
                steps.push(step(
                    "hall daemon start --at-login".into(),
                    "done",
                    (!detail.is_empty()).then(|| detail.join("; ")),
                ));
            }
            Err(e) => steps.push(step(
                "hall daemon start --at-login".into(),
                "failed",
                Some(e.message),
            )),
        }
    }

    // 5. A private phone topic, once.
    let has_phone = crate::repo::Repo::discover(cwd)
        .ok()
        .map(|r| r.config.notify())
        .or_else(|| {
            crate::config::UserConfig::load()
                .ok()
                .and_then(|u| u.notify)
        })
        .is_some_and(|n| n.phone.is_some());
    if no_notify || has_phone {
        steps.push(step(
            "hall notify test".into(),
            "skipped",
            has_phone.then(|| "a phone channel is already set".into()),
        ));
    } else if a.dry_run {
        steps.push(planned("hall notify test"));
    } else {
        match super::notify::notify(
            cwd,
            NotifyArgs {
                action: NotifyAction::Test { channel: None },
            },
        ) {
            Ok(r) => steps.push(step(
                "hall notify test".into(),
                "done",
                r.value["subscribe"].as_str().map(String::from),
            )),
            Err(e) => steps.push(step("hall notify test".into(), "failed", Some(e.message))),
        }
    }

    // 6. Check everything.
    if !a.dry_run {
        match super::doctor::doctor_with_repo_probes(
            cwd,
            crate::cli::DoctorArgs::default(),
            already_initialized,
        ) {
            Ok(r) => {
                let failing: Vec<String> = r.value["checks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["ok"] == false)
                    .filter_map(|c| c["name"].as_str().map(String::from))
                    .collect();
                for f in r.value["next"].as_array().into_iter().flatten() {
                    if let Some(f) = f.as_str() {
                        next.push(f.to_string());
                    }
                }
                steps.push(step(
                    "hall doctor".into(),
                    if failing.is_empty() { "done" } else { "warn" },
                    (!failing.is_empty()).then(|| format!("not yet: {}", failing.join(", "))),
                ));
            }
            Err(e) => steps.push(step("hall doctor".into(), "failed", Some(e.message))),
        }
    }

    next.push("restart Claude Code to load the plugin".into());
    next.push("hall new \"<request>\"".into());
    next.dedup();
    let out = SetupOut {
        target: "all".into(),
        marketplace_dir: paths::display(&user_dir().join("claude-plugin")),
        hall: shown,
        dry_run: a.dry_run,
        plugin_files,
        statusline,
        settings,
        steps,
    };
    Ok(Response::new(out, next))
}

/// Makes sure the shell finds this `hall`. Hooks and the daemon use its
/// absolute path, but you type `hall`: `cargo install` puts it in
/// `~/.cargo/bin`, which isn't on PATH on a machine whose Rust comes from
/// Nix rather than rustup. Links it into `~/.local/bin` when that is on
/// PATH, or says which line to add to the shell profile.
fn path_step(exe: &Path, dry_run: bool) -> Step {
    let command = "put hall on PATH".to_string();
    let found = crate::gh::which("hall").map(|p| paths::normalize(&p));
    if found.as_deref() == Some(exe) {
        return step(command, "done", Some("already on PATH".into()));
    }
    let dir = exe.parent().map(paths::display).unwrap_or_default();
    let profile_line = format!("export PATH=\"{dir}:$PATH\"");
    #[cfg(unix)]
    if let Some(bin) = local_bin_on_path() {
        let link = bin.join("hall");
        let ours = std::fs::read_link(&link).is_ok_and(|t| paths::normalize(&t) == exe);
        if link.exists() && !ours && std::fs::symlink_metadata(&link).is_ok_and(|m| !m.is_symlink())
        {
            return step(
                command,
                "warn",
                Some(format!(
                    "{} is another hall; remove it, or add `{profile_line}` to your shell profile",
                    paths::display(&link)
                )),
            );
        }
        let what = format!("link {} → {}", paths::display(&link), paths::display(exe));
        if dry_run {
            return step(command, "planned", Some(what));
        }
        let _ = std::fs::remove_file(&link);
        return match std::fs::create_dir_all(&bin)
            .and_then(|_| std::os::unix::fs::symlink(exe, &link))
        {
            Ok(()) => step(command, "done", Some(what)),
            Err(e) => step(
                command,
                "warn",
                Some(format!(
                    "could not {what}: {e}; add `{profile_line}` to your shell profile"
                )),
            ),
        };
    }
    let _ = dry_run;
    step(
        command,
        "warn",
        Some(match found {
            Some(other) => format!(
                "`hall` on PATH is {}, not this one; add `{profile_line}` to your shell profile",
                paths::display(&other)
            ),
            None => format!("{dir} isn't on PATH; add `{profile_line}` to your shell profile"),
        }),
    )
}

/// `~/.local/bin` when PATH lists it: the usual home for user programs.
#[cfg(unix)]
fn local_bin_on_path() -> Option<PathBuf> {
    let bin = dirs::home_dir()?.join(".local").join("bin");
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .any(|p| p == bin)
        .then_some(bin)
}

/// True when a daemon runs but started before this binary was built, so it
/// runs an older hall.
fn daemon_is_stale(exe: &Path) -> bool {
    if !crate::daemon::state::instance_running() {
        return false;
    }
    let started = crate::daemon::state::load().and_then(|s| s.started_at);
    let built = std::fs::metadata(exe)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| jiff::Timestamp::try_from(t).ok());
    matches!((started, built), (Some(s), Some(b)) if b > s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: &str = "/opt/hall/bin/hall statusline";

    #[test]
    fn inserts_after_the_last_member_keeping_order_and_style() {
        let text =
            "{\n  \"model\": \"opus\",\n  \"env\": {\"A\": \"1\"},\n  \"alpha\": [1, 2]\n}\n";
        let got = merge_status_line(text, CMD).unwrap();
        assert_eq!(
            got,
            "{\n  \"model\": \"opus\",\n  \"env\": {\"A\": \"1\"},\n  \"alpha\": [1, 2],\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"/opt/hall/bin/hall statusline\"\n  }\n}\n"
        );
    }

    #[test]
    fn replaces_in_place() {
        let text =
            "{\n    \"statusLine\": {\"type\": \"command\", \"command\": \"x\"},\n    \"z\": 1\n}";
        let got = merge_status_line(text, CMD).unwrap();
        assert!(got.starts_with("{\n    \"statusLine\": {\n        \"type\": \"command\",\n"));
        assert!(got.ends_with("\n    },\n    \"z\": 1\n}"), "{got}");
        let v: Value = serde_json::from_str(&got).unwrap();
        assert_eq!(v["statusLine"]["command"], CMD);
    }

    #[test]
    fn minified_and_empty_objects() {
        let got = merge_status_line(r#"{"a":"}\"{","b":null}"#, CMD).unwrap();
        assert_eq!(
            got,
            r#"{"a":"}\"{","b":null,"statusLine":{"type":"command","command":"/opt/hall/bin/hall statusline"}}"#
        );
        let got = merge_status_line(" {} \n", CMD).unwrap();
        let v: Value = serde_json::from_str(&got).unwrap();
        assert_eq!(v["statusLine"]["type"], "command");
        assert!(got.ends_with("} \n"));
        assert_eq!(merge_status_line("[1]", CMD), None);
    }

    #[test]
    fn recognises_its_own_status_line() {
        assert!(is_hall_statusline("hall statusline"));
        assert!(is_hall_statusline("/old/place/hall statusline"));
        assert!(is_hall_statusline(
            r#""C:\Program Files\hall\hall.exe" statusline"#
        ));
        assert!(!is_hall_statusline("~/.claude/statusline.sh"));
        assert!(!is_hall_statusline("npx ccstatusline"));
        assert!(!is_hall_statusline("hall status"));
    }

    #[test]
    fn quotes_paths_with_spaces() {
        assert_eq!(
            statusline_command(Path::new("/opt/hall bin/hall")),
            "\"/opt/hall bin/hall\" statusline"
        );
        assert_eq!(
            statusline_command(Path::new("/usr/bin/hall")),
            "/usr/bin/hall statusline"
        );
    }

    #[test]
    fn merge_antigravity_hooks_preserves_custom_entries_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hooks.json");
        std::fs::write(
            &path,
            r#"{
                "version": 1,
                "hooks": {
                    "PreToolUse": [
                        {"command": "/usr/local/bin/my-audit-hook"},
                        {"command": "/old/bin/hall hook pre-tool-use"}
                    ],
                    "CustomEvent": [
                        {"command": "echo hi"}
                    ]
                }
            }"#,
        )
        .unwrap();

        let merged = merge_antigravity_hooks(&path, "/new/bin/hall").unwrap();
        assert_eq!(merged["version"], 1);
        assert_eq!(merged["hooks"]["CustomEvent"][0]["command"], "echo hi");
        let pre = merged["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 2, "{pre:?}");
        assert_eq!(pre[0]["command"], "/usr/local/bin/my-audit-hook");
        assert_eq!(pre[1]["command"], "/new/bin/hall hook pre-tool-use");
        assert_eq!(
            merged["hooks"]["SessionStart"][0]["command"],
            "/new/bin/hall hook session-start"
        );

        // Second run is idempotent and does not duplicate Hallmark entries.
        std::fs::write(&path, serde_json::to_string_pretty(&merged).unwrap()).unwrap();
        let again = merge_antigravity_hooks(&path, "/new/bin/hall").unwrap();
        assert_eq!(again, merged);
    }
}
