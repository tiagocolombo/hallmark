//! Antigravity CLI (`agy -p`) engine adapter (ADR 0078, docs/spikes.md S2).
//!
//! Translates `agy -p --output-format stream-json` NDJSON events into
//! Hallmark's normalized trace stream and [`RunOutcome`].

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::NamedTempFile;

use crate::config::Tool;
use crate::engine::{
    build_print_result, compose_prompt, schema, trace_init, trace_result, trace_text, trace_tool,
    trace_tool_result,
};
use crate::runner::{Failure, GATE_BLOCKED, PERMISSION_DENIED, RunOutcome, RunRequest, rate_limit};

const ARG_PROMPT_MAX: usize = 16_000;

/// Gemini rejects empty strings inside JSON Schema `enum` arrays (e.g.
/// `learnings.json`'s `lens`). Rewrite any such enum on the wire as nullable
/// (`anyOf: [{type: "string", enum: non_empty}, {type: "null"}]`) so Hall's
/// shared schemas stay unchanged; [`restore_empty_enums`] maps `null` back to
/// `""` before validation.
fn sanitize_schema(schema: &mut Value) {
    if let Some(items) = schema.get_mut("items") {
        sanitize_schema(items);
    }
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for field in properties.values_mut() {
            sanitize_schema(field);
        }
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && values.iter().any(|v| v.as_str() == Some(""))
    {
        let non_empty: Vec<Value> = values
            .iter()
            .filter(|v| v.as_str() != Some(""))
            .cloned()
            .collect();
        let desc = schema
            .get("description")
            .and_then(Value::as_str)
            .map(|d| format!("{d} Use null for an empty string."));
        let mut replacement = json!({
            "anyOf": [
                {"type": "string", "enum": non_empty},
                {"type": "null"}
            ]
        });
        if let Some(d) = desc {
            replacement["description"] = json!(d);
        }
        *schema = replacement;
    }
}

/// Restores `null` back to `""` for enum fields rewritten by [`sanitize_schema`].
fn restore_empty_enums(schema: &Value, value: &mut Value) {
    if value.is_null()
        && schema
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|vals| vals.iter().any(|v| v.as_str() == Some("")))
    {
        *value = Value::String(String::new());
        return;
    }
    if let Some(fields) = value.as_object_mut()
        && let Some(properties) = schema.get("properties").and_then(Value::as_object)
    {
        for (name, field) in properties {
            if let Some(v) = fields.get_mut(name) {
                restore_empty_enums(field, v);
            }
        }
    } else if let Some(items) = value.as_array_mut()
        && let Some(item_schema) = schema.get("items")
    {
        for item in items {
            restore_empty_enums(item_schema, item);
        }
    }
}

fn write_schema(source: &str) -> std::io::Result<NamedTempFile> {
    let mut wire: Value = serde_json::from_str(source)?;
    sanitize_schema(&mut wire);
    let mut file = tempfile::Builder::new()
        .prefix("hallmark-agy-")
        .suffix(".json")
        .tempfile()?;
    serde_json::to_writer(&mut file, &wire)?;
    Ok(file)
}

fn stream_input(prompt: &str) -> String {
    format!(
        "{}\n",
        json!({
            "event": "user",
            "message": { "content": prompt }
        })
    )
}

/// The `command(...)` rules for one tool rule. `agy` searches with shell
/// commands, so `Grep` and `Glob` become ones that can only read: not `find`,
/// `rg` or `git grep`, whose `-exec`, `--pre` and `-O` run other programs.
fn command_rules(tool: &str) -> Vec<String> {
    let prefix = |p: &str| [format!("command({p})"), format!("command({p} *)")];
    match tool {
        "Grep" => return prefix("grep").into(),
        "Glob" => return [prefix("ls"), prefix("git ls-files")].concat(),
        _ => {}
    }
    let Some(spec) = tool.strip_prefix("Bash(").and_then(|s| s.strip_suffix(')')) else {
        return Vec::new();
    };
    let cmd = spec.strip_suffix(":*").unwrap_or(spec).trim();
    if cmd.is_empty() {
        Vec::new()
    } else if spec.ends_with(":*") {
        prefix(cmd).into()
    } else {
        vec![format!("command({cmd})")]
    }
}

/// A `[sandbox]` path with `~` expanded.
fn expand(path: &str) -> String {
    match (dirs::home_dir(), path.strip_prefix('~')) {
        (Some(h), Some(rest)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            crate::paths::display(&h.join(rest.trim_start_matches(['/', '\\'])))
        }
        _ => path.to_string(),
    }
}

/// The `action` rules for a `[sandbox]` path: itself and what is in it.
fn path_rules(action: &str, path: &str) -> [String; 3] {
    let full = expand(path);
    let base = full.trim_end_matches("/**").trim_end_matches("/*");
    let base = base.trim_end_matches('/');
    [
        format!("{action}({base})"),
        format!("{action}({base}/)"),
        format!("{action}({base}/*)"),
    ]
}

/// The configured gates and `dev_commands` this run is allowed to run.
fn permitted_commands(req: &RunRequest) -> impl Iterator<Item = &str> {
    req.commands
        .iter()
        .map(|c| c.trim())
        .filter(|c| req.allowed_tools.contains(&format!("Bash({c}:*)")))
}

/// The program a command starts: its first word past any `VAR=value`.
fn program_of(cmd: &str) -> Option<&str> {
    cmd.split_whitespace().find(|w| !w.contains('='))
}

fn take_word<'a>(cursor: &mut &'a str) -> Option<&'a str> {
    let trimmed = cursor.trim_start();
    let word = trimmed.split_whitespace().next()?;
    *cursor = &trimmed[word.len()..];
    Some(word)
}

/// The inner command wrapped by a default-shell `nix develop --command <inner>`
/// (or `-c`, optionally with `.` as the flake target), past any leading
/// `VAR=value` assignments. Non-default targets (such as `.#ci`) return `None`.
fn nix_develop_inner(cmd: &str) -> Option<&str> {
    let mut cursor = unassigned(cmd);
    let prog = take_word(&mut cursor)?;
    if Path::new(prog).file_name().and_then(|f| f.to_str()) != Some("nix") {
        return None;
    }
    if take_word(&mut cursor)? != "develop" {
        return None;
    }
    let flag = match take_word(&mut cursor)? {
        "." => take_word(&mut cursor)?,
        w => w,
    };
    if matches!(flag, "--command" | "-c") {
        let inner = cursor.trim();
        (!inner.is_empty()).then_some(inner)
    } else {
        None
    }
}

/// What the sandbox must open for `req`'s commands: the repo's `[sandbox]`
/// lists, as Claude Code gets them, and what its permitted gates and
/// `dev_commands` need to start. `agy`'s sandbox takes its paths, sockets and
/// hosts from the permission rules. Nothing is run here to find out (the
/// optional Nix dev-shell pre-load in [`prepare_nix_shim`] is separate; ADR
/// 0110).
fn sandbox_rules(req: &RunRequest, s: &crate::config::Sandbox) -> Vec<String> {
    let mut read: Vec<&str> = s.allow_read.iter().map(String::as_str).collect();
    let mut write: Vec<&str> = s.allow_write.iter().map(String::as_str).collect();
    let mut sockets: Vec<&str> = s.unix_sockets.iter().map(String::as_str).collect();
    let mut programs = Vec::new();
    // A reader permitted no gate only reads: it gets no writes and no hosts.
    let reads_only = req.read_only && permitted_commands(req).next().is_none();
    for cmd in permitted_commands(req) {
        let uses = |name: &str| {
            cmd.split_whitespace()
                .any(|w| Path::new(w).file_name().is_some_and(|f| f == name))
        };
        if uses("nix") {
            read.extend([
                "/nix/store",
                "/nix/var/nix/profiles",
                "~/.nix-profile",
                "~/.cache/nix",
            ]);
            write.push("~/.cache/nix");
            sockets.push("/nix/var/nix/daemon-socket/socket");
            // What the path above leads to there.
            if cfg!(target_os = "macos") {
                sockets.push("/private/var/run/nix-daemon.socket");
            }
        }
        if uses("cargo") {
            // Never `~/.cargo` itself: it holds registry tokens (ADR 0088).
            read.extend([
                "~/.cargo/bin",
                "~/.cargo/registry",
                "~/.cargo/git",
                "~/.rustup",
            ]);
            if req.cache_dir.is_none() {
                write.extend(["~/.cargo/registry", "~/.cargo/git"]);
            }
        }
        // The program itself, wherever PATH has it, and what a link leads to.
        if let Some(found) = program_of(cmd).and_then(crate::gh::which) {
            programs.extend(dunce::canonicalize(&found).ok());
            programs.push(found);
        }
    }
    // The run's own package caches (ADR 0109), never the git directory above.
    let caches = req.cache_dir.as_deref().map(crate::paths::display);
    read.extend(caches.as_deref());
    write.extend(caches.as_deref());
    let mut rules: Vec<String> = Vec::new();
    rules.extend(read.iter().flat_map(|p| path_rules("read_file", p)));
    if !reads_only {
        rules.extend(write.iter().flat_map(|p| path_rules("write_file", p)));
        // Connecting to a socket writes to it.
        let socket_rule = |p: &&str| format!("write_file({})", expand(p));
        rules.extend(sockets.iter().map(socket_rule));
        rules.extend(s.domains.iter().map(|d| format!("read_url({d})")));
    }
    let program_rule = |p: &std::path::PathBuf| format!("read_file({})", crate::paths::display(p));
    rules.extend(programs.iter().map(program_rule));
    let mut seen = std::collections::HashSet::new();
    rules.retain(|r| seen.insert(r.clone()));
    rules
}

/// The Git paths a run in `cwd` must read for `git` to work there: its `.git`,
/// and for a linked worktree the main checkout's Git directory (ADR 0112).
///
/// An agent can edit its worktree's `.git` file, so the file alone opens
/// nothing: the directory it names must be a `worktrees/<name>` entry whose
/// `gitdir` names this worktree back, as Git writes it.
fn git_dirs(cwd: &Path) -> Vec<PathBuf> {
    let dot_git = cwd.join(".git");
    let Ok(meta) = std::fs::symlink_metadata(&dot_git) else {
        return Vec::new();
    };
    if !cwd.is_absolute() || meta.file_type().is_symlink() {
        return Vec::new();
    }
    if meta.is_dir() {
        return vec![dot_git];
    }
    let common = || {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let named = cwd.join(text.strip_prefix("gitdir:")?.trim());
        let entry = dunce::canonicalize(named).ok()?;
        let back = std::fs::read_to_string(entry.join("gitdir")).ok()?;
        let back = dunce::canonicalize(entry.join(back.trim())).ok()?;
        let worktrees = entry.parent()?;
        (back == dunce::canonicalize(&dot_git).ok()? && worktrees.file_name()? == "worktrees")
            .then(|| worktrees.parent().map(Path::to_path_buf))?
    };
    match common() {
        Some(dir) => vec![dot_git, dir],
        None => Vec::new(),
    }
}

/// `part` of a typed line without the `VAR=value` words that lead it.
fn unassigned(part: &str) -> &str {
    let mut rest = part.trim();
    while let Some((word, tail)) = rest.split_once(char::is_whitespace)
        && word.contains('=')
    {
        rest = tail.trim_start();
    }
    rest
}

fn line_runs_command(line: &str, cmd: &str) -> bool {
    let starts = |part: &str, cmd: &str| {
        part.strip_prefix(cmd)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    };
    let runs = |part: &str, cmd: &str| starts(part.trim(), cmd) || starts(unassigned(part), cmd);
    runs(line, cmd)
        || line
            .split(['&', ';', '|', '\n'])
            .any(|part| runs(part, cmd))
}

/// The permitted command that `line`, what the model typed, runs: the longest
/// that starts it or one of its parts (`cd x && cargo test 2>&1 | tail`),
/// whatever variables are set in front. Only a loaded default shell makes
/// its inner command equivalent to the configured Nix gate.
fn gate_in<'a>(req: &'a RunRequest, line: &str, loaded: bool) -> Option<&'a str> {
    permitted_commands(req)
        .filter_map(|cmd| {
            if line_runs_command(line, cmd) {
                Some((cmd.len(), cmd))
            } else if loaded
                && let Some(inner) = nix_develop_inner(cmd)
                && line_runs_command(line, inner)
            {
                Some((inner.len(), cmd))
            } else {
                None
            }
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, cmd)| cmd)
}

/// Programs started by permitted commands, including the inner program of any
/// default-shell `nix develop --command <inner>` gate.
fn permitted_programs(req: &RunRequest, loaded: bool) -> Vec<&str> {
    let mut progs = Vec::new();
    for cmd in permitted_commands(req) {
        if let Some(p) = program_of(cmd) {
            progs.push(p);
        }
        if loaded && let Some(p) = nix_develop_inner(cmd).and_then(program_of) {
            progs.push(p);
        }
    }
    progs
}

/// The programs that start a permitted command, and that `line` starts too or
/// the shell's `refusal` names: a gate typed some other way (`nix develop -c`).
fn gate_programs<'a>(permitted: &[&'a str], line: &str, refusal: Option<&str>) -> Vec<&'a str> {
    let mut typed: Vec<&str> = Vec::new();
    for part in line.split(['&', ';', '|', '\n']) {
        if let Some(p) = program_of(part) {
            typed.push(p);
        }
        if let Some(p) = nix_develop_inner(part).and_then(program_of) {
            typed.push(p);
        }
    }
    typed.extend(
        refusal
            .into_iter()
            .flat_map(|r| r.split(':'))
            .map(str::trim),
    );
    permitted
        .iter()
        .copied()
        .filter(|p| {
            let name = Path::new(p).file_name();
            typed.iter().any(|t| Path::new(t).file_name() == name)
        })
        .collect()
}

/// The line of a gate's output that says the sandbox kept it from running: a
/// shell that couldn't start the program (`zsh:1: operation not permitted:
/// nix`), or nix's or cargo's own error, wherever it stands: the typed line may
/// print more after it (`; echo $?`). A shell line that names none of
/// `programs` counts only as the last thing printed: a gate that went on to say
/// more did run. A failing test that merely prints the words isn't one.
fn sandbox_refusal<'a>(output: &'a str, programs: &[&str]) -> Option<&'a str> {
    const SHELLS: [&str; 6] = [
        "zsh:",
        "bash:",
        "sh:",
        "/bin/zsh:",
        "/bin/bash:",
        "/bin/sh:",
    ];
    // Past the shell's own name, which leads the line.
    let names_one = |line: &str| {
        line.split(':').skip(1).any(|word| {
            let name = Path::new(word.trim()).file_name();
            programs.iter().any(|p| Path::new(p).file_name() == name)
        })
    };
    let lines = output.lines().map(str::trim).filter(|l| !l.is_empty());
    let last = lines.clone().next_back()?;
    // As nix and cargo print it: a test's own `Error:` isn't theirs.
    let error = |line: &str| line.starts_with("error:");
    let first_error = lines.clone().position(error);
    let refusal = |(at, line): &(usize, &str)| {
        let l = line.to_ascii_lowercase();
        // Cargo's cause, under its own error.
        (l.starts_with("operation not permitted (os error 1)")
            && first_error.is_some_and(|e| e < *at))
            || (l.contains("operation not permitted")
                && (error(line)
                    || (SHELLS.iter().any(|p| l.starts_with(p))
                        && (*line == last || names_one(line)))))
    };
    let found = lines.enumerate().filter(refusal).last();
    found.map(|(_, line)| line)
}

/// Notes in `blocked` whether a finished tool call was a gate the sandbox or
/// the permissions refused. A later call that does run clears it.
fn note_gate<'a>(
    req: &'a RunRequest,
    blocked: &mut BTreeMap<&'a str, String>,
    info: &Value,
    loaded: bool,
) {
    let text = |key: &str| info.get(key).and_then(Value::as_str);
    let Some(line) = info
        .pointer("/parameters/CommandLine")
        .and_then(Value::as_str)
    else {
        return;
    };
    let gate = gate_in(req, line, loaded);
    // `agy` puts its own refusal of a call first in the error. It counts only
    // for a command as configured: others are denied on purpose.
    let denied = || {
        let configured = gate?;
        let inner = nix_develop_inner(configured);
        line.split(['&', ';', '|', '\n'])
            .any(|part| {
                let trimmed = part.trim();
                trimmed.starts_with(configured) || inner.is_some_and(|i| trimmed.starts_with(i))
            })
            .then_some(())?;
        text("error")?
            .lines()
            .next()
            .filter(|l| l.to_ascii_lowercase().contains("permission denied"))
    };
    let started = permitted_programs(req, loaded);
    let sandboxed = [text("output"), text("error")]
        .into_iter()
        .flatten()
        .find_map(|output| sandbox_refusal(output, &started));
    let programs = gate_programs(&started, line, sandboxed);
    match sandboxed.or_else(denied) {
        Some(why) => {
            if let Some(key) = gate.or_else(|| programs.first().copied()) {
                blocked.insert(key, why.to_string());
            }
        }
        // `agy` denied this spelling, so nothing ran and the note stands.
        None if text("error")
            .is_some_and(|e| e.to_ascii_lowercase().starts_with("permission denied")) => {}
        None => {
            for key in gate.into_iter().chain(programs) {
                blocked.remove(key);
            }
            // If `nix develop --command <inner>` was blocked earlier and a
            // later call ran `<inner>` directly without refusal, clear it.
            if loaded {
                blocked.retain(|k, _| {
                    !nix_develop_inner(k).is_some_and(|inner| line_runs_command(line, inner))
                });
            }
        }
    }
}

/// Whether `req` may edit its worktree: the Builder, the fixer and rebases.
fn is_writer(req: &RunRequest) -> bool {
    !req.read_only && req.permission_mode.as_deref() == Some("acceptEdits")
}

/// Whether `agy --sandbox` confines anything on this machine. It silently does
/// nothing where the OS can't run it (docs/spikes.md S2), so this tries what
/// it is built on. For tests, `HALL_AGY_SANDBOX` set to `works` or `broken`
/// answers without the probe.
fn sandbox_works() -> bool {
    match std::env::var("HALL_AGY_SANDBOX").as_deref() {
        Ok("works") => return true,
        Ok("broken") => return false,
        _ => {}
    }
    let probe = |bin: &str, args: &[&str]| {
        crate::process::command(bin)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if cfg!(target_os = "macos") {
        let profile = "(version 1)(allow default)";
        probe("sandbox-exec", &["-p", profile, "/usr/bin/true"]).is_some()
    } else if cfg!(target_os = "linux") {
        probe("unshare", &["--user", "--map-root-user", "true"]).is_some()
    } else if cfg!(windows) {
        probe("cmd", &["/C", "ver"]).is_some_and(|v| is_windows_11(&v))
    } else {
        false
    }
}

/// Reads `ver`'s "Microsoft Windows [Version 10.0.22631.1]": Windows 11 starts
/// at build 22000.
fn is_windows_11(ver: &str) -> bool {
    ver.split('.')
        .nth(2)
        .and_then(|b| b.trim_end().trim_end_matches(']').parse::<u32>().ok())
        .is_some_and(|build| build >= 22_000)
}

/// Builds the `agy` command-line arguments for `req`.
///
/// A sandboxed writer runs in `--mode auto`, held in by the sandbox and the
/// deny rules. Every run also gets allow rules for its tools and for what
/// `[sandbox]` opens: headless `agy` denies what would need a person's
/// approval.
///
/// `agy` takes `-p=<prompt>` as a value flag, so short prompts are attached
/// with `=` after all other flags; prompts over `ARG_PROMPT_MAX` switch to
/// `--input-format stream-json` and stream the user event over stdin.
pub fn args(req: &RunRequest, prompt: &str, schema_path: Option<&Path>) -> Vec<String> {
    args_with_extra(req, prompt, schema_path, None)
}

fn args_with_extra(
    req: &RunRequest,
    prompt: &str,
    schema_path: Option<&Path>,
    extra_allow: Option<&[String]>,
) -> Vec<String> {
    let mut a = Vec::new();
    if let Some(m) = &req.model
        && !m.trim().is_empty()
    {
        a.extend(["--model".into(), m.clone()]);
    }
    if let Some(r) = &req.resume {
        a.extend(["--conversation".into(), r.clone()]);
    }
    let writer = is_writer(req);
    // Auto mode accepts commands too, so only inside the sandbox.
    let auto = writer && !req.sandbox_off;
    if writer {
        let mode = if auto { "auto" } else { "accept-edits" };
        a.extend(["--mode".into(), mode.into()]);
    }
    if prompt.len() > ARG_PROMPT_MAX {
        a.extend(["--input-format".into(), "stream-json".into()]);
    }
    a.extend([
        "--output-format".into(),
        "stream-json".into(),
        "--disable-slash-commands".into(),
    ]);
    if let Some(sp) = schema_path {
        a.extend(["--json-schema".into(), crate::paths::display(sp)]);
    } else if let Some(s) = &req.json_schema {
        a.extend(["--json-schema".into(), s.clone()]);
    }
    if !req.sandbox_off {
        a.push("--sandbox".into());
    }
    let mut allow = Vec::new();
    let mut deny = Vec::new();
    for dir in &req.add_dirs {
        let d = crate::paths::display(dir);
        a.extend(["--add-dir".into(), d.clone()]);
        let base = d.trim_end_matches('/');
        allow.push(format!("read_file({base}/)"));
        allow.push(format!("read_file({base}/*)"));
        for tool in ["write_file", "edit_file"] {
            deny.push(format!("{tool}({base}/)"));
            deny.push(format!("{tool}({base}/*)"));
        }
    }
    if auto {
        // An account without auto mode runs in the default one, which would
        // deny the edits (docs/spikes.md S2).
        let wt = crate::paths::display(&req.cwd);
        let base = wt.trim_end_matches('/');
        if !base.is_empty() {
            allow.push(format!("write_file({base}/*)"));
            allow.push(format!("edit_file({base}/*)"));
        }
    }
    allow.extend(req.allowed_tools.iter().flat_map(|t| command_rules(t)));
    if extra_allow.is_some() {
        for inner in permitted_commands(req).filter_map(nix_develop_inner) {
            allow.extend(command_rules(&format!("Bash({inner}:*)")));
        }
    }
    deny.extend(req.denied_tools.iter().flat_map(|t| command_rules(t)));
    if !req.sandbox_off
        && let Some(s) = &req.sandbox
    {
        allow.extend(sandbox_rules(req, s));
        allow.extend(extra_allow.unwrap_or_default().iter().cloned());
        // Read only: Hall commits a sandboxed writer's changes.
        for dir in git_dirs(&req.cwd) {
            allow.extend(path_rules("read_file", &crate::paths::display(&dir)));
        }
        // No command may ask to run outside the sandbox.
        deny.push("unsandboxed(*)".into());
    }
    let mut seen = std::collections::HashSet::new();
    allow.retain(|r| seen.insert(r.clone()));
    deny.extend(
        req.deny_read
            .iter()
            .flat_map(|p| path_rules("read_file", p)),
    );
    if !allow.is_empty() || !deny.is_empty() {
        a.extend([
            "--settings".into(),
            json!({
                "permissions": {
                    "allow": allow,
                    "deny": deny,
                }
            })
            .to_string(),
        ]);
    }
    if prompt.len() <= ARG_PROMPT_MAX {
        a.push(format!("-p={prompt}"));
    }
    a
}

/// Host-resolved Nix dev-shell environment and a read-only `nix` shim for
/// sandboxed `agy` runs (ADR 0110).
///
/// `agy --sandbox` (macOS Seatbelt) cannot connect to Unix domain sockets such
/// as `/nix/var/nix/daemon-socket/socket` via `write_file(...)` rules, so
/// `nix develop --command <cmd>` fails inside the sandbox even when `/nix/store`
/// is readable. Pre-entering the dev shell on the host from the trusted main
/// checkout and installing a small `nix` shim lets default-shell
/// `nix develop --command <cmd>` exec `<cmd>` directly inside `agy --sandbox`
/// with the Nix toolchain already on `PATH` and no sandbox bypass.
struct NixShim {
    #[cfg(unix)]
    _dir: tempfile::TempDir,
    allow_rules: Vec<String>,
    env: Vec<(String, String)>,
    path: String,
}

#[cfg(unix)]
const NIX_SHIM_TIMEOUT_SECS: u64 = 120;
#[cfg(unix)]
const NIX_ENV_SENTINEL: &[u8] = b"\0__HALL_NIX_ENV_START__\0";

#[cfg(unix)]
fn flakes_match(trusted_dir: &Path, cwd: &Path) -> bool {
    use std::io::{ErrorKind, Read};
    use std::os::unix::fs::OpenOptionsExt;

    fn regular(path: &Path) -> std::io::Result<std::fs::File> {
        if !path.symlink_metadata()?.is_file() {
            return Err(ErrorKind::InvalidData.into());
        }
        let file = std::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(file)
    }

    for name in ["flake.nix", "flake.lock"] {
        match (regular(&trusted_dir.join(name)), regular(&cwd.join(name))) {
            (Ok(mut trusted), Ok(branch)) => {
                let mut expected = Vec::new();
                let mut actual = Vec::new();
                if trusted.read_to_end(&mut expected).is_err()
                    || branch
                        .take(expected.len() as u64 + 1)
                        .read_to_end(&mut actual)
                        .is_err()
                    || actual != expected
                {
                    return false;
                }
            }
            (Err(a), Err(b))
                if name == "flake.lock"
                    && a.kind() == ErrorKind::NotFound
                    && b.kind() == ErrorKind::NotFound => {}
            _ => return false,
        }
    }
    true
}

#[cfg(unix)]
fn parse_nix_env(stdout: &[u8], env_remove: &[String]) -> Option<(Vec<(String, String)>, String)> {
    let pos = stdout
        .windows(NIX_ENV_SENTINEL.len())
        .position(|w| w == NIX_ENV_SENTINEL)?;
    let env_bytes = &stdout[pos + NIX_ENV_SENTINEL.len()..];
    let mut env = Vec::new();
    let mut nix_path = String::new();
    for entry in env_bytes.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        let Ok(s) = std::str::from_utf8(entry) else {
            continue;
        };
        let Some((k, v)) = s.split_once('=') else {
            continue;
        };
        if k.is_empty() || k.bytes().any(|b| matches!(b, b'\n' | b'\r' | 0)) {
            continue;
        }
        // `nix develop` points the temporary directories at one of its own,
        // which the sandbox can't write; the run keeps its own.
        if matches!(
            k,
            "PWD"
                | "OLDPWD"
                | "SHLVL"
                | "_"
                | "TMPDIR"
                | "TMP"
                | "TEMP"
                | "TEMPDIR"
                | "NIX_BUILD_TOP"
        ) || env_remove.iter().any(|r| r == k)
        {
            continue;
        }
        if k == "PATH" {
            nix_path = v.to_string();
        } else {
            env.push((k.to_string(), v.to_string()));
        }
    }
    Some((env, nix_path))
}

/// `value` with every path in `from` moved to the same place in `to`: a
/// `shellHook` that exports `$PWD/target` names the main checkout, and the run
/// works in its own worktree.
#[cfg(unix)]
fn rebase_paths(value: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find(from) {
        let (before, found) = rest.split_at(at);
        let after = &found[from.len()..];
        out.push_str(before);
        // `/src/app` is not a part of `/src/app-2`.
        let whole = after.is_empty() || after.starts_with(['/', ':', ' ', ';', '"', '\'']);
        out.push_str(if whole { to } else { from });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn remaining(req: &RunRequest, start: Instant) -> Option<Duration> {
    (req.timeout_secs > 0)
        .then(|| Duration::from_secs(req.timeout_secs).saturating_sub(start.elapsed()))
}

#[cfg(all(test, unix))]
fn prepare_nix_shim_with_bin(req: &RunRequest, nix_bin: &Path) -> Option<NixShim> {
    preload(req, nix_bin, Instant::now())
}

#[cfg(not(unix))]
fn preload(_req: &RunRequest, _nix_bin: &Path, _start: Instant) -> Option<NixShim> {
    None
}

#[cfg(unix)]
fn preload(req: &RunRequest, nix_bin: &Path, start: Instant) -> Option<NixShim> {
    use std::os::unix::fs::PermissionsExt;

    if req.sandbox_off || req.sandbox.is_none() {
        return None;
    }
    if !permitted_commands(req).any(|c| nix_develop_inner(c).is_some()) {
        return None;
    }
    let trusted_root = req.trusted_root.as_deref()?;
    if !flakes_match(trusted_root, &req.cwd) {
        return None;
    }

    let req_path = req
        .env
        .iter()
        .rev()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.as_str());

    let mut cmd = crate::process::command(nix_bin);
    cmd.args([
        "develop",
        "--no-write-lock-file",
        "--command",
        "sh",
        "-c",
        r#"printf '\000__HALL_NIX_ENV_START__\000'; exec env -0"#,
    ])
    .current_dir(trusted_root)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    for k in &req.env_remove {
        cmd.env_remove(k);
    }
    if let Some(p) = req_path {
        cmd.env("PATH", p);
    }

    let cap = Duration::from_secs(NIX_SHIM_TIMEOUT_SECS);
    if remaining(req, start).is_some_and(|left| left.is_zero()) {
        return None;
    }
    let child = spawn_group(&mut cmd).ok()?;
    let limit = remaining(req, start).unwrap_or(cap).min(cap);
    let waited = wait_output_with_limit(child, Some(limit), req.lease.as_ref()).ok()?;
    if let Some(stop) = waited.stopped {
        eprintln!("hallmark: skipping nix shim: {stop:?}");
        return None;
    }
    if !waited.output.status.success() {
        let stderr = String::from_utf8_lossy(&waited.output.stderr);
        let detail = crate::output::clip(stderr.trim(), 200);
        eprintln!(
            "hallmark: skipping nix shim (exit {:?}): {detail}",
            waited.output.status.code()
        );
        return None;
    }

    let (mut env, nix_path) = parse_nix_env(&waited.output.stdout, &req.env_remove)?;
    let (from, to) = (
        crate::paths::display(trusted_root),
        crate::paths::display(&req.cwd),
    );
    let from = from.trim_end_matches('/');
    if !from.is_empty() {
        // PATH also starts host processes. Keep the trusted checkout's tools.
        for (_, v) in &mut env {
            *v = rebase_paths(v, from, &to);
        }
    }

    let dir = tempfile::Builder::new()
        .prefix("hallmark-nix-shim-")
        .tempdir()
        .ok()?;
    let real_nix = crate::paths::display(nix_bin).replace('\'', "'\\''");
    let script = format!(
        "#!/bin/sh\n\
         if [ \"${{1:-}}\" = \"develop\" ]; then\n\
           if {{ [ \"${{2:-}}\" = \"--command\" ] || [ \"${{2:-}}\" = \"-c\" ]; }} && [ \"$#\" -ge 3 ]; then\n\
             shift 2\n\
             exec \"$@\"\n\
           fi\n\
           if [ \"${{2:-}}\" = \".\" ] && {{ [ \"${{3:-}}\" = \"--command\" ] || [ \"${{3:-}}\" = \"-c\" ]; }} && [ \"$#\" -ge 4 ]; then\n\
             shift 3\n\
             exec \"$@\"\n\
           fi\n\
         fi\n\
         exec '{real_nix}' \"$@\"\n"
    );
    let shim_path = dir.path().join("nix");
    std::fs::write(&shim_path, script).ok()?;
    std::fs::set_permissions(&shim_path, std::fs::Permissions::from_mode(0o755)).ok()?;

    let mut allow_rules = Vec::new();
    let raw_dir = crate::paths::display(dir.path());
    allow_rules.extend(path_rules("read_file", &raw_dir));
    if let Ok(canon) = dunce::canonicalize(dir.path()) {
        let canon_str = crate::paths::display(&canon);
        if canon_str != raw_dir {
            allow_rules.extend(path_rules("read_file", &canon_str));
        }
    }

    let path = merge_paths(&raw_dir, &nix_path, req_path);

    Some(NixShim {
        _dir: dir,
        allow_rules,
        env,
        path,
    })
}

#[cfg(unix)]
fn merge_paths(shim_dir: &str, nix_path: &str, req_path: Option<&str>) -> String {
    let mut parts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for seg in std::iter::once(shim_dir)
        .chain(nix_path.split(':'))
        .chain(req_path.into_iter().flat_map(|p| p.split(':')))
    {
        if Path::new(seg).is_absolute() && seen.insert(seg) {
            parts.push(seg);
        }
    }
    parts.join(":")
}

pub fn run(req: &RunRequest) -> RunOutcome {
    run_with_bin(req, &Tool::Antigravity.command())
}

pub(crate) fn run_with_bin(req: &RunRequest, bin: &str) -> RunOutcome {
    run_checked(req, bin, sandbox_works)
}

fn run_checked(req: &RunRequest, bin: &str, sandbox_works: impl Fn() -> bool) -> RunOutcome {
    run_checked_with_nix(
        req,
        bin,
        sandbox_works,
        || crate::gh::which("nix"),
        Instant::now(),
    )
}

/// The program a bare name starts on the host: the first executable in an
/// absolute directory of `path`.
fn host_program(name: &str, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    let dirs = std::env::split_paths(path).filter(|d| d.is_absolute());
    crate::gh::which_in(name, dirs)
}

/// `start` is when the run began: its time limit covers the preload and the
/// engine together.
fn run_checked_with_nix(
    req: &RunRequest,
    bin: &str,
    sandbox_works: impl Fn() -> bool,
    find_nix: impl FnOnce() -> Option<std::path::PathBuf>,
    start: Instant,
) -> RunOutcome {
    // Auto mode outside a working sandbox would run any command (ADR 0078).
    if is_writer(req) && !req.sandbox_off && !sandbox_works() {
        return failed_with_stream(
            req,
            Failure::Error {
                message: "could not prepare agy: its sandbox doesn't run on this machine, \
                          so a write run would be unconfined. Use another engine for this \
                          role, or set [sandbox] mode = \"off\""
                    .into(),
            },
            String::new(),
            String::new(),
            0,
        );
    }
    let prompt = compose_prompt(req, false);
    let via_stdin = prompt.len() > ARG_PROMPT_MAX;
    let ms = |s: Instant| s.elapsed().as_millis() as u64;

    let schema_file = match req.json_schema.as_deref().map(write_schema).transpose() {
        Ok(file) => file,
        Err(e) => {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not prepare agy JSON schema: {e}"),
                },
                String::new(),
                String::new(),
                ms(start),
            );
        }
    };

    let nix_shim = find_nix().and_then(|nix_bin| preload(req, &nix_bin, start));
    if req.lease.as_ref().is_some_and(|l| l.lost()) {
        return failed_with_stream(
            req,
            Failure::TakenOver,
            String::new(),
            String::new(),
            ms(start),
        );
    }
    let argv = args_with_extra(
        req,
        &prompt,
        schema_file.as_ref().map(|t| t.path()),
        nix_shim.as_ref().map(|s| s.allow_rules.as_slice()),
    );

    // Resolve bare engine names before giving the child the shell's PATH.
    let engine = if nix_shim.is_some() && !bin.contains('/') {
        let Some(path) = std::env::var_os("PATH").and_then(|p| host_program(bin, &p)) else {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not find {bin} on the host PATH"),
                },
                String::new(),
                String::new(),
                ms(start),
            );
        };
        path
    } else {
        bin.into()
    };
    let mut cmd = crate::process::command(engine);
    cmd.args(&argv)
        .current_dir(&req.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if via_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    if let Some(shim) = &nix_shim {
        for (k, v) in &shim.env {
            cmd.env(k, v);
        }
    }
    for k in &req.env_remove {
        cmd.env_remove(k);
    }
    for (k, v) in &req.env {
        if nix_shim.is_some() && k == "PATH" {
            continue;
        }
        cmd.env(k, v);
    }
    if let Some(shim) = &nix_shim {
        cmd.env("PATH", &shim.path);
    }

    if remaining(req, start).is_some_and(|left| left.is_zero()) {
        return failed_with_stream(
            req,
            Failure::Timeout,
            String::new(),
            String::new(),
            ms(start),
        );
    }
    let mut child = match spawn_group(&mut cmd) {
        Ok(c) => c,
        Err(e) => {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not run {bin}: {e}"),
                },
                String::new(),
                String::new(),
                ms(start),
            );
        }
    };

    if via_stdin && let Some(mut stdin) = child.stdin() {
        let body = stream_input(&prompt);
        std::thread::spawn(move || {
            let _ = stdin.write_all(body.as_bytes());
        });
    }

    let waited = wait_output_with_limit(child, remaining(req, start), req.lease.as_ref());

    let elapsed = ms(start);
    let waited = match waited {
        Ok(w) => w,
        Err(e) => {
            return failed_with_stream(
                req,
                Failure::Error {
                    message: format!("could not wait for {bin}: {e}"),
                },
                String::new(),
                String::new(),
                elapsed,
            );
        }
    };

    let stdout = String::from_utf8_lossy(&waited.output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&waited.output.stderr).into_owned();
    let outcome = waited.mark(parse_stream_with_shell(
        req,
        &stdout,
        &stderr,
        waited.output.status.code(),
        elapsed,
        nix_shim.is_some(),
    ));
    write_stream_file(req, &outcome);
    outcome
}

/// Parses `agy -p --output-format stream-json` (or single JSON) stdout into
/// a normalized [`RunOutcome`] with Hallmark trace lines.
pub fn parse_stream(
    req: &RunRequest,
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
    duration_ms: u64,
) -> RunOutcome {
    parse_stream_with_shell(req, stdout, stderr, exit_code, duration_ms, false)
}

fn parse_stream_with_shell(
    req: &RunRequest,
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
    duration_ms: u64,
    loaded: bool,
) -> RunOutcome {
    let mut model = req.model.clone().unwrap_or_else(|| "gemini".into());
    let mut session_id: Option<String> = None;
    let mut response_text = String::new();
    let mut structured: Option<Value> = None;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read_tokens = 0u64;
    let mut num_turns: Option<u32> = None;
    let mut status_ok = exit_code == Some(0);
    let mut error_msg: Option<String> = None;
    let mut denied_actions: Vec<String> = Vec::new();
    let mut trace_lines = Vec::new();
    let mut saw_init = false;
    let mut saw_json = false;
    let mut blocked = BTreeMap::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        saw_json = true;
        let kind = v
            .get("event")
            .or_else(|| v.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let payload = match kind {
            "init" => v.get("init").unwrap_or(&v),
            "step_update" => v.get("step_update").unwrap_or(&v),
            "result" => v.get("result").unwrap_or(&v),
            _ => &v,
        };
        if session_id.is_none() {
            session_id = v
                .get("conversation_id")
                .or_else(|| payload.get("conversation_id"))
                .or_else(|| v.get("session_id"))
                .or_else(|| payload.get("session_id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from);
        }
        match kind {
            "init" => {
                if let Some(m) = payload
                    .get("model")
                    .or_else(|| v.get("model"))
                    .and_then(Value::as_str)
                {
                    model = m.to_string();
                }
                trace_lines.push(trace_init(&model, &req.cwd, session_id.as_deref()));
                saw_init = true;
            }
            "step_update" => {
                if !saw_init {
                    trace_lines.push(trace_init(&model, &req.cwd, session_id.as_deref()));
                    saw_init = true;
                }
                if let Some(delta) = payload
                    .get("text_delta")
                    .or_else(|| payload.pointer("/agent_response/text_delta"))
                    .or_else(|| payload.pointer("/agent_response/text"))
                    .and_then(Value::as_str)
                    && !delta.trim().is_empty()
                {
                    trace_lines.push(trace_text(delta, session_id.as_deref()));
                }
                if payload.get("step_type").and_then(Value::as_str) == Some("tool") {
                    if payload.get("state").and_then(Value::as_str) != Some("ACTIVE") {
                        let info = payload.get("tool_info").unwrap_or(payload);
                        note_gate(req, &mut blocked, info, loaded);
                    }
                    // Emit once when the tool finishes so parameters and output stay paired.
                    if payload.get("state").and_then(Value::as_str) == Some("DONE") {
                        let info = payload.get("tool_info").unwrap_or(payload);
                        let name = info
                            .get("name")
                            .or_else(|| payload.get("tool_name"))
                            .and_then(Value::as_str)
                            .unwrap_or("tool");
                        let params = info.get("parameters").cloned().unwrap_or_else(|| json!({}));
                        trace_lines.push(trace_tool(name, params, session_id.as_deref()));
                        if let Some(err) = info.get("error").and_then(Value::as_str) {
                            trace_lines.push(trace_tool_result(err, true, session_id.as_deref()));
                        } else if let Some(out) = info.get("output").and_then(Value::as_str) {
                            trace_lines.push(trace_tool_result(out, false, session_id.as_deref()));
                        }
                    }
                } else if let Some(tool) = payload.get("tool") {
                    let name = tool
                        .pointer("/tool_info/name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool");
                    let params = tool.get("parameters").cloned().unwrap_or_else(|| json!({}));
                    trace_lines.push(trace_tool(name, params, session_id.as_deref()));
                    if let Some(err) = tool.pointer("/tool_info/error").and_then(Value::as_str) {
                        trace_lines.push(trace_tool_result(err, true, session_id.as_deref()));
                    } else if let Some(out) = tool.get("output").and_then(Value::as_str) {
                        trace_lines.push(trace_tool_result(out, false, session_id.as_deref()));
                    }
                }
            }
            "result" | "" => {
                if let Some(m) = payload
                    .get("model")
                    .or_else(|| v.get("model"))
                    .and_then(Value::as_str)
                {
                    model = m.to_string();
                }
                if let Some(st) = payload.get("status").and_then(Value::as_str) {
                    status_ok = st.eq_ignore_ascii_case("SUCCESS") || st.eq_ignore_ascii_case("OK");
                    if !status_ok {
                        error_msg = payload
                            .get("error")
                            .and_then(Value::as_str)
                            .or_else(|| payload.get("message").and_then(Value::as_str))
                            .map(String::from)
                            .or_else(|| Some(format!("status {st}")));
                    }
                }
                if let Some(r) = payload.get("response").and_then(Value::as_str) {
                    response_text = r.to_string();
                }
                if let Some(so) = payload.get("structured_output")
                    && !so.is_null()
                {
                    structured = Some(so.clone());
                }
                if let Some(n) = payload.get("num_turns").and_then(Value::as_u64) {
                    num_turns = Some(n as u32);
                }
                if let Some(denied) = payload.get("denied_actions").and_then(Value::as_array) {
                    denied_actions.extend(
                        denied
                            .iter()
                            .filter_map(|d| d.get("action").and_then(Value::as_str))
                            .map(String::from),
                    );
                }
                if let Some(u) = payload.get("usage") {
                    input_tokens = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                    let out_t = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                    let think_t = u
                        .get("thinking_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    output_tokens = out_t + think_t;
                    cache_read_tokens = u
                        .get("cache_read_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                }
            }
            _ => {}
        }
    }

    if !saw_init {
        trace_lines.push(trace_init(&model, &req.cwd, session_id.as_deref()));
    }
    if !response_text.trim().is_empty() && trace_lines.len() == 1 {
        trace_lines.push(trace_text(&response_text, session_id.as_deref()));
    }

    // Check rate limits / quota errors before classifying other failures.
    let combined_err = format!(
        "{response_text} {} {stderr}",
        error_msg.as_deref().unwrap_or("")
    );
    if (!status_ok || !saw_json)
        && let Some(until) = rate_limit(&combined_err)
    {
        let pr = build_print_result(
            &model,
            session_id,
            Some(combined_err.trim().to_string()),
            None,
            input_tokens,
            output_tokens,
            cache_read_tokens,
            0,
            None,
            num_turns,
            duration_ms,
            true,
            "error_rate_limit",
            &req.prices,
        );
        trace_lines.push(trace_result(&pr));
        return RunOutcome {
            result: Some(pr),
            raw: format!("{}\n", trace_lines.join("\n")),
            stderr: stderr.to_string(),
            exit_code,
            duration_ms,
            failure: Some(Failure::RateLimited { until }),
            left_running: None,
        };
    }

    // Validate or extract structured output when a JSON schema was requested.
    let mut failure = None;
    // A writer whose gate couldn't start hasn't checked its work, whatever it
    // says, so another engine takes over. A reader's answer needs no gate.
    let refused = blocked.pop_first().filter(|_| !req.read_only);
    if let Some((gate, why)) = refused {
        structured = None;
        failure = Some(Failure::Error {
            message: format!("{GATE_BLOCKED}`{gate}`: {}", crate::output::clip(&why, 200)),
        });
    } else if !saw_json {
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        failure = Some(Failure::Error {
            message: format!(
                "unreadable agy -p output: {}",
                crate::output::clip(detail, 200)
            ),
        });
    } else if !status_ok {
        let msg = error_msg.unwrap_or_else(|| "agy -p failed".into());
        if !denied_actions.is_empty() {
            failure = Some(Failure::Error {
                message: format!("{PERMISSION_DENIED}{}", denied_actions.join(", ")),
            });
        } else if msg.to_ascii_lowercase().contains("model")
            && input_tokens == 0
            && output_tokens == 0
        {
            failure = Some(Failure::ModelUnavailable {
                model: model.clone(),
            });
        } else {
            failure = Some(Failure::Error {
                message: format!("agy -p failed: {}", crate::output::clip(&msg, 200)),
            });
        }
    } else if let Some(schema_str) = &req.json_schema {
        if structured.is_none() {
            structured = schema::extract_json(&response_text);
        }
        if let Some(ref mut val) = structured {
            if let Ok(schema_val) = serde_json::from_str::<Value>(schema_str) {
                restore_empty_enums(&schema_val, val);
                if schema::validate(&schema_val, val).is_err() {
                    structured = None;
                    failure = Some(Failure::NoStructuredOutput);
                }
            }
        } else if !denied_actions.is_empty() {
            failure = Some(Failure::Error {
                message: format!("{PERMISSION_DENIED}{}", denied_actions.join(", ")),
            });
        } else {
            failure = Some(Failure::NoStructuredOutput);
        }
    } else if response_text.trim().is_empty() && !denied_actions.is_empty() {
        // Without a schema there is no answer to miss: a run that was denied
        // an action and then said nothing was cut short.
        failure = Some(Failure::Error {
            message: format!("{PERMISSION_DENIED}{}", denied_actions.join(", ")),
        });
    }

    let is_err = failure.is_some();
    let pr = build_print_result(
        &model,
        session_id,
        (!response_text.is_empty()).then_some(response_text),
        structured,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        0,
        None,
        num_turns,
        duration_ms,
        is_err,
        if is_err { "error" } else { "success" },
        &req.prices,
    );
    trace_lines.push(trace_result(&pr));
    RunOutcome {
        result: Some(pr),
        raw: format!("{}\n", trace_lines.join("\n")),
        stderr: stderr.to_string(),
        exit_code,
        duration_ms,
        failure,
        left_running: None,
    }
}

/// What a CLI engine's child left behind: its output (partial when it was
/// stopped), and why it was stopped, if it was.
pub(crate) struct Waited {
    pub output: std::process::Output,
    /// `TakenOver` when the lease was lost (even if the child ended on its
    /// own just after), `Timeout` when the time limit killed it.
    pub stopped: Option<Failure>,
    /// The stopped child's pid, when something it started left its group and
    /// still held its output after the stop.
    pub left_running: Option<u32>,
}

impl Waited {
    /// Sets the stop reason on the parsed outcome, so spend from the partial
    /// output is still charged and a taken-over run is never a failed one.
    pub(crate) fn mark(&self, mut outcome: RunOutcome) -> RunOutcome {
        if let Some(f) = &self.stopped {
            outcome.failure = Some(f.clone());
        }
        outcome.left_running = self.left_running;
        outcome
    }
}

/// A CLI engine's child, in its own process group. Only [`spawn_group`] makes
/// one and [`wait_output`] takes nothing else, so no engine can skip it.
pub(crate) struct Group(std::process::Child);

impl Group {
    pub(crate) fn stdin(&mut self) -> Option<std::process::ChildStdin> {
        self.0.stdin.take()
    }
}

/// Starts a CLI engine in its own process group, so a stop reaches what the
/// launcher started (npm's codex, a sandboxed gemini, a wrapper script).
pub(crate) fn spawn_group(cmd: &mut std::process::Command) -> std::io::Result<Group> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn().map(Group)
}

/// Kills the child and everything it started.
fn kill_group(child: &std::process::Child) {
    #[cfg(unix)]
    // SAFETY: plain signal to the group `spawn_group` made; a pid that is not a
    // group leader just fails.
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(windows)]
    let _ = crate::process::command("taskkill")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Waits for the child and collects its output, for every CLI engine. A child
/// that outlives its time limit or its lease is killed; the lease is looked
/// at every few seconds, and once more when the child ends.
pub(crate) fn wait_output(child: Group, req: &RunRequest) -> std::io::Result<Waited> {
    let limit = (req.timeout_secs > 0).then(|| Duration::from_secs(req.timeout_secs));
    wait_output_with_limit(child, limit, req.lease.as_ref())
}

fn wait_output_with_limit(
    Group(mut child): Group,
    limit: Option<Duration>,
    lease: Option<&crate::lease::Watch>,
) -> std::io::Result<Waited> {
    use std::io::Read;
    use wait_timeout::ChildExt;
    let start = Instant::now();

    // The readers fill shared buffers, so a descendant that still holds the
    // pipes after a stop cannot hold the wait: what was read is taken.
    type Shared = std::sync::Arc<std::sync::Mutex<Vec<u8>>>;
    fn reader(mut p: impl Read + Send + 'static) -> (Shared, std::thread::JoinHandle<()>) {
        let buf: Shared = Default::default();
        let b = buf.clone();
        let h = std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = p.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                if let Ok(mut g) = b.lock() {
                    g.extend_from_slice(&chunk[..n]);
                }
            }
        });
        (buf, h)
    }
    let out_h = child.stdout.take().map(reader);
    let err_h = child.stderr.take().map(reader);

    let lost = || lease.is_some_and(|l| l.lost());
    let stop_reason = || {
        if lost() {
            Some(Failure::TakenOver)
        } else if limit.is_some_and(|l| start.elapsed() >= l) {
            Some(Failure::Timeout)
        } else {
            None
        }
    };
    let mut stopped = None;
    let status = loop {
        let left = match limit {
            Some(l) => match l.checked_sub(start.elapsed()) {
                Some(left) if !left.is_zero() => left,
                _ => Duration::ZERO,
            },
            None => crate::runner::LEASE_POLL,
        };
        // Without a lease and without a limit, wait as long as it takes.
        let slice = if lease.is_some() {
            left.min(crate::runner::LEASE_POLL)
        } else {
            left
        };
        let waited = if limit.is_none() && lease.is_none() {
            child.wait().map(Some)?
        } else {
            child.wait_timeout(slice)?
        };
        if let Some(s) = waited {
            if lost() {
                stopped = Some(Failure::TakenOver);
            }
            break s;
        }
        if let Some(reason) = stop_reason() {
            stopped = Some(reason);
            kill_group(&child);
            let _ = child.kill();
            break child.wait()?;
        }
    };
    // After a stop, give the readers a moment, then take what they have.
    let mut grace = Instant::now() + Duration::from_secs(2);
    let mut left_running = None;
    let mut take = |h: Option<(Shared, std::thread::JoinHandle<()>)>| {
        let Some((buf, h)) = h else {
            return Vec::new();
        };
        while !h.is_finished() {
            if stopped.is_some() {
                if Instant::now() >= grace {
                    break;
                }
            } else if let Some(reason) = stop_reason() {
                // A successful launcher may leave a descendant holding either pipe.
                stopped = Some(reason);
                kill_group(&child);
                grace = Instant::now() + Duration::from_secs(2);
            }
            crate::daemon::nap(Duration::from_millis(10));
        }
        if !h.is_finished() {
            left_running = Some(child.id());
        }
        buf.lock().map(|g| g.clone()).unwrap_or_default()
    };
    let stdout = take(out_h);
    let stderr = take(err_h);
    Ok(Waited {
        output: std::process::Output {
            status,
            stdout,
            stderr,
        },
        stopped,
        left_running,
    })
}

pub(crate) fn write_stream_file(req: &RunRequest, outcome: &RunOutcome) {
    if let Some(path) = &req.stream {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, outcome.stream_text());
    }
}

pub(crate) fn failed_with_stream(
    req: &RunRequest,
    failure: Failure,
    raw: String,
    stderr: String,
    duration_ms: u64,
) -> RunOutcome {
    let outcome = RunOutcome {
        result: None,
        raw,
        stderr,
        exit_code: None,
        duration_ms,
        failure: Some(failure),
        left_running: None,
    };
    write_stream_file(req, &outcome);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn private_caches_open_only_their_folder_and_close_cargos() {
        let cache = "/repo/.git/worktrees/x/hall-cache";
        let mut req = RunRequest {
            commands: vec!["cargo test".into()],
            allowed_tools: vec!["Bash(cargo test:*)".into()],
            ..Default::default()
        };
        let sandbox = crate::config::Sandbox::default();
        let shared: Vec<String> = ["~/.cargo/registry", "~/.cargo/git"]
            .iter()
            .flat_map(|p| path_rules("write_file", p))
            .collect();
        let rules = sandbox_rules(&req, &sandbox);
        assert!(shared.iter().all(|r| rules.contains(r)), "{rules:?}");
        req.cache_dir = Some(cache.into());
        let rules = sandbox_rules(&req, &sandbox);
        assert!(!shared.iter().any(|r| rules.contains(r)), "{rules:?}");
        for kind in ["read_file", "write_file"] {
            assert!(rules.contains(&format!("{kind}({cache})")), "{rules:?}");
            let above = format!("{kind}(/repo/.git/worktrees/x)");
            assert!(!rules.contains(&above), "{rules:?}");
        }
    }

    #[test]
    fn parses_agy_stream_json_and_prices_thinking_tokens() {
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("gemini-4-carbon-medium".into()),
            json_schema: Some(
                r#"{"type":"object","required":["verdict"],"properties":{"verdict":{"type":"string"}}}"#
                    .into(),
            ),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let stream = concat!(
            r#"{"type":"init","conversation_id":"conv-1","model":"gemini-4-carbon-medium"}"#,
            "\n",
            r#"{"type":"step_update","tool":{"tool_info":{"name":"read_file"},"parameters":{"path":"src/lib.rs"},"output":"ok"}}"#,
            "\n",
            r#"{"type":"result","conversation_id":"conv-1","status":"SUCCESS","response":"{\"verdict\":\"approve\"}","structured_output":{"verdict":"approve"},"num_turns":2,"usage":{"input_tokens":1000,"output_tokens":200,"thinking_tokens":300,"cache_read_tokens":500}}"#,
            "\n"
        );
        let o = parse_stream(&req, stream, "", Some(0), 2500);
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(o.session_id(), Some("conv-1"));
        assert_eq!(o.structured().unwrap()["verdict"], "approve");
        let u = o.result.as_ref().unwrap().usage("assay", "reviewer");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].input_tokens, 1000);
        assert_eq!(u[0].output_tokens, 500); // 200 + 300 thinking
        assert!(u[0].cost_usd > 0.0);
        // Normalized trace reads cleanly via crate::trace::steps.
        let steps: Vec<_> = o.raw.lines().flat_map(crate::trace::steps).collect();
        assert!(
            steps
                .iter()
                .any(|s| s.kind == crate::trace::StepKind::Start)
        );
        assert!(steps.iter().any(|s| s.kind == crate::trace::StepKind::Tool));
        assert!(steps.iter().any(|s| s.kind == crate::trace::StepKind::Done));
    }

    #[test]
    fn parses_agy_event_envelopes_for_init_tools_and_result() {
        let req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("gemini-4-neon-high".into()),
            json_schema: Some(
                r#"{"type":"object","required":["ok"],"properties":{"ok":{"type":"boolean"}}}"#
                    .into(),
            ),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let stream = concat!(
            r#"{"event":"init","conversation_id":"conv-2","init":{"model":"gemini-4-neon-high","cwd":"/tmp/repo"}}"#,
            "\n",
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-2","step_index":2,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"git diff"}}}}"#,
            "\n",
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-2","step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"git diff"},"output":"+hi"}}}"#,
            "\n",
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-2","step_index":3,"state":"DONE","step_type":"agent_response","text_delta":"{\"ok\":true}\n"}}"#,
            "\n",
            r#"{"event":"result","result":{"conversation_id":"conv-2","status":"SUCCESS","response":"{\"ok\":true}\n","structured_output":{"ok":true},"num_turns":1,"usage":{"input_tokens":1500,"output_tokens":70,"thinking_tokens":50,"cache_read_tokens":400}}}"#,
            "\n"
        );
        let o = parse_stream(&req, stream, "", Some(0), 2000);
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(o.session_id(), Some("conv-2"));
        assert_eq!(o.structured().unwrap()["ok"], true);
        let u = o.result.as_ref().unwrap().usage("assay", "reviewer");
        assert_eq!(u[0].input_tokens, 1500);
        assert_eq!(u[0].output_tokens, 120);
        assert_eq!(u[0].cache_read_tokens, 400);
        let steps: Vec<_> = o.raw.lines().flat_map(crate::trace::steps).collect();
        assert_eq!(
            steps
                .iter()
                .filter(|s| s.kind == crate::trace::StepKind::Tool)
                .count(),
            1
        );

        let rl = parse_stream(
            &req,
            r#"{"event":"result","result":{"conversation_id":"","status":"ERROR","response":"","error":"You've hit your usage limit"}}"#,
            "",
            Some(1),
            100,
        );
        assert!(matches!(rl.failure, Some(Failure::RateLimited { .. })));
    }

    #[test]
    fn sanitizes_empty_string_enums_for_gemini_and_restores_them() {
        let source = crate::plugin::file("schemas/learnings.json");
        let file = write_schema(source).unwrap();
        let wire: Value = serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        let lens = &wire["properties"]["learnings"]["items"]["properties"]["lens"];
        assert!(lens.get("enum").is_none(), "{lens}");
        let any_of = lens["anyOf"].as_array().unwrap();
        assert_eq!(any_of[0]["type"], "string");
        assert!(
            !any_of[0]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some(""))
        );
        assert_eq!(any_of[1]["type"], "null");

        let req = RunRequest {
            role: "librarian".into(),
            room: "library".into(),
            model: Some("gemini-4-neon-high".into()),
            json_schema: Some(source.into()),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let make_stream = |lens_val: Value| {
            let structured = json!({
                "learnings": [{
                    "updates": "",
                    "kind": "map",
                    "scope": ["src/**"],
                    "lens": lens_val,
                    "source": ["H-0001"],
                    "title": "Module map",
                    "body": "Explains the module."
                }],
                "retire": [],
                "gazette": {
                    "kicker": "Engines",
                    "headline": "Schema sanitized",
                    "deck": "Null restores to empty string.",
                    "story": ["Paragraph."],
                    "rounds": [],
                    "findings": [],
                    "diagram": {"caption": "", "nodes": [], "edges": []}
                }
            });
            json!({
                "event": "result",
                "result": {
                    "conversation_id": "conv-l",
                    "status": "SUCCESS",
                    "response": structured.to_string(),
                    "structured_output": structured,
                    "num_turns": 1,
                    "usage": {"input_tokens": 100, "output_tokens": 20, "thinking_tokens": 0, "cache_read_tokens": 0}
                }
            })
            .to_string()
        };

        let out_null = parse_stream(&req, &make_stream(Value::Null), "", Some(0), 50);
        assert!(out_null.failure.is_none(), "{:?}", out_null.failure);
        assert_eq!(out_null.structured().unwrap()["learnings"][0]["lens"], "");

        let out_named = parse_stream(&req, &make_stream(json!("correctness")), "", Some(0), 50);
        assert!(out_named.failure.is_none(), "{:?}", out_named.failure);
        assert_eq!(
            out_named.structured().unwrap()["learnings"][0]["lens"],
            "correctness"
        );

        let out_bad = parse_stream(&req, &make_stream(json!("bogus")), "", Some(0), 50);
        assert_eq!(out_bad.failure, Some(Failure::NoStructuredOutput));
    }

    #[test]
    fn builds_agy_args_with_attached_prompt_or_stream_json_stdin() {
        let req = RunRequest {
            model: Some("gemini-4-carbon-high".into()),
            json_schema: Some("{}".into()),
            resume: Some("c-9".into()),
            read_only: true,
            permission_mode: Some("acceptEdits".into()),
            ..Default::default()
        };
        let short = args(&req, "review this", Some(Path::new("/tmp/schema.json")));
        assert!(!short.contains(&"-p".to_string()));
        assert_eq!(short.last().map(String::as_str), Some("-p=review this"));
        assert!(short.contains(&"--sandbox".to_string()));
        assert!(short.contains(&"--conversation".to_string()));
        assert!(short.contains(&"--disable-slash-commands".to_string()));
        assert!(short.contains(&"--json-schema".to_string()));
        assert!(short.contains(&"/tmp/schema.json".to_string()));
        assert!(!short.contains(&"--mode".to_string()));

        let write_req = RunRequest {
            read_only: false,
            ..req.clone()
        };
        let write_args = args(&write_req, "edit this", None);
        assert!(
            write_args.windows(2).any(|w| w == ["--mode", "auto"]),
            "{write_args:?}"
        );
        assert!(write_args.contains(&"--sandbox".to_string()));
        let off_req = RunRequest {
            sandbox_off: true,
            ..write_req.clone()
        };
        let off_args = args(&off_req, "edit this", None);
        assert!(
            off_args.windows(2).any(|w| w == ["--mode", "accept-edits"]),
            "{off_args:?}"
        );
        assert!(!off_args.contains(&"--sandbox".to_string()));
        let no_mode_req = RunRequest {
            read_only: false,
            permission_mode: None,
            ..req.clone()
        };
        assert!(!args(&no_mode_req, "edit this", None).contains(&"--mode".to_string()));
        assert!(!short.contains(&"--settings".to_string()));

        let read_dir_req = RunRequest {
            add_dirs: vec![PathBuf::from("/repo/.git/hallmark/library/learnings")],
            ..req.clone()
        };
        let rd_args = args(&read_dir_req, "distill", None);
        assert!(
            rd_args
                .windows(2)
                .any(|w| w == ["--add-dir", "/repo/.git/hallmark/library/learnings"]),
            "{rd_args:?}"
        );
        let settings_idx = rd_args.iter().position(|x| x == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&rd_args[settings_idx + 1]).unwrap();
        let allow: Vec<&str> = settings["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let deny: Vec<&str> = settings["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(allow.contains(&"read_file(/repo/.git/hallmark/library/learnings/)"));
        assert!(allow.contains(&"read_file(/repo/.git/hallmark/library/learnings/*)"));
        assert!(deny.contains(&"write_file(/repo/.git/hallmark/library/learnings/)"));
        assert!(deny.contains(&"write_file(/repo/.git/hallmark/library/learnings/*)"));
        assert!(deny.contains(&"edit_file(/repo/.git/hallmark/library/learnings/)"));
        assert!(deny.contains(&"edit_file(/repo/.git/hallmark/library/learnings/*)"));

        let cmd_req = RunRequest {
            allowed_tools: vec![
                "Read".into(),
                "StructuredOutput".into(),
                "Bash(git diff:*)".into(),
                "Bash(cargo fmt --check)".into(),
            ],
            ..req.clone()
        };
        let cmd_args = args(&cmd_req, "check", None);
        let cmd_settings_idx = cmd_args.iter().position(|x| x == "--settings").unwrap();
        let cmd_settings: Value = serde_json::from_str(&cmd_args[cmd_settings_idx + 1]).unwrap();
        let cmd_allow: Vec<&str> = cmd_settings["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            cmd_allow,
            vec![
                "command(git diff)",
                "command(git diff *)",
                "command(cargo fmt --check)"
            ]
        );

        let long_prompt = "x".repeat(ARG_PROMPT_MAX + 1);
        let long = args(&req, &long_prompt, Some(Path::new("/tmp/schema.json")));
        assert!(long.contains(&"--input-format".to_string()));
        assert!(long.contains(&"stream-json".to_string()));
        assert!(!long.iter().any(|x| x.starts_with("-p")));
    }

    fn rules(req: &RunRequest, list: &str) -> Vec<String> {
        let argv = args(req, "go", None);
        let i = argv.iter().position(|x| x == "--settings").unwrap();
        let v: Value = serde_json::from_str(&argv[i + 1]).unwrap();
        serde_json::from_value(v["permissions"][list].clone()).unwrap()
    }

    /// A writer with this repo's own settings, and its gates and dev commands.
    fn own_writer(tools: fn(&[String]) -> Vec<String>) -> RunRequest {
        let config = crate::config::Config::parse(include_str!("../../.hallmark.toml")).unwrap();
        let commands = config.run_commands();
        RunRequest {
            cwd: "/wt".into(),
            permission_mode: Some("acceptEdits".into()),
            allowed_tools: tools(&commands),
            commands,
            sandbox: Some(config.sandbox),
            ..Default::default()
        }
    }

    fn home(rest: &str) -> String {
        crate::paths::display(&dirs::home_dir().unwrap().join(rest))
    }

    #[test]
    fn a_writer_may_run_every_gate_and_dev_command_in_the_sandbox() {
        for tools in [crate::fixer::tools as fn(&[String]) -> Vec<String>, |c| {
            crate::delivery::tools(c, Path::new("/wt"))
        }] {
            let req = own_writer(tools);
            let allow = rules(&req, "allow");
            assert!(req.commands.len() > 3);
            for cmd in &req.commands {
                assert!(allow.contains(&format!("command({cmd})")), "{cmd}");
                assert!(allow.contains(&format!("command({cmd} *)")), "{cmd}");
            }
            assert!(!allow.contains(&"command(nix *)".to_string()));
            assert!(rules(&req, "deny").contains(&"unsandboxed(*)".to_string()));
            assert!(args(&req, "", None).contains(&"--sandbox".to_string()));
        }
    }

    #[test]
    fn the_sandbox_lists_become_rules_unless_it_is_off() {
        let sandbox = crate::config::Sandbox {
            allow_read: vec!["~/tools".into()],
            allow_write: vec!["/var/cache/x/".into()],
            unix_sockets: vec!["/run/x.sock".into()],
            domains: vec!["crates.io".into()],
            ..Default::default()
        };
        for read_only in [false, true] {
            let mut req = RunRequest {
                read_only,
                allowed_tools: vec!["Bash(git diff)".into()],
                sandbox: Some(sandbox.clone()),
                ..Default::default()
            };
            let tools = home("tools");
            let reads = [
                "command(git diff)".to_string(),
                format!("read_file({tools})"),
                format!("read_file({tools}/)"),
                format!("read_file({tools}/*)"),
            ];
            let more = [
                "write_file(/var/cache/x)",
                "write_file(/var/cache/x/)",
                "write_file(/var/cache/x/*)",
                "write_file(/run/x.sock)",
                "read_url(crates.io)",
            ];
            if read_only {
                assert_eq!(rules(&req, "allow"), reads);
                // The verifier, permitted a configured command.
                let verifier = RunRequest {
                    commands: vec!["git diff".into()],
                    allowed_tools: vec!["Bash(git diff)".into(), "Bash(git diff:*)".into()],
                    ..req.clone()
                };
                let allow = rules(&verifier, "allow");
                for rule in more {
                    assert!(allow.iter().any(|r| r == rule), "{rule} not in {allow:?}");
                }
            } else {
                let all: Vec<String> = reads.into_iter().chain(more.map(String::from)).collect();
                assert_eq!(rules(&req, "allow"), all);
            }
            req.sandbox_off = true;
            assert_eq!(rules(&req, "allow"), ["command(git diff)"]);
            assert!(rules(&req, "deny").is_empty());
        }
    }

    #[test]
    fn nix_and_cargo_get_what_they_need_when_a_permitted_command_uses_them() {
        let mut req = own_writer(crate::fixer::tools);
        // The commands decide, not only this repo's own lists.
        req.sandbox = Some(crate::config::Sandbox {
            allow_read: Vec::new(),
            ..Default::default()
        });
        let allow = rules(&req, "allow");
        for rule in [
            "read_file(/nix/store/*)".to_string(),
            "write_file(/nix/var/nix/daemon-socket/socket)".into(),
            format!("read_file({}/*)", home(".cache/nix")),
            format!("write_file({}/*)", home(".cache/nix")),
            format!("read_file({}/*)", home(".cargo/bin")),
            format!("write_file({}/*)", home(".cargo/registry")),
            format!("write_file({}/*)", home(".cargo/git")),
        ] {
            assert!(allow.contains(&rule), "{rule} not in {allow:?}");
        }
        #[cfg(target_os = "macos")]
        assert!(allow.contains(&"write_file(/private/var/run/nix-daemon.socket)".to_string()));
        for wide in [
            "write_file(/nix/store)".to_string(),
            format!("read_file({})", home(".cargo")),
            format!("write_file({})", home(".cargo")),
            format!("write_file({})", home(".cargo/bin")),
        ] {
            assert!(!allow.contains(&wide), "{wide}");
        }
        assert!(!allow.iter().any(|r| r.starts_with("read_url(")));

        // Configured, but not permitted to this run.
        req.allowed_tools = vec!["Bash(git diff)".into()];
        req.permission_mode = None;
        assert_eq!(rules(&req, "allow"), ["command(git diff)"]);
    }

    #[test]
    fn a_run_in_a_linked_worktree_may_read_its_git_directory_and_never_write_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        let main = root.join("main");
        let wt = root.join("wt");
        std::fs::create_dir(&main).unwrap();
        let git = |args: &[&str]| crate::git::run(&main, args).unwrap();
        git(&["init", "-q"]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "one",
        ]);
        git(&["worktree", "add", "-q", "../wt"]);
        let show = |p: &Path| crate::paths::display(p);
        let mut req = own_writer(crate::fixer::tools);
        req.cwd = wt.clone();
        for read_only in [false, true] {
            req.read_only = read_only;
            let allow = rules(&req, "allow");
            let shared = show(&main.join(".git"));
            for rule in [
                format!("read_file({})", show(&wt.join(".git"))),
                format!("read_file({shared})"),
                format!("read_file({shared}/*)"),
            ] {
                assert!(allow.contains(&rule), "{rule} not in {allow:?}");
            }
            assert!(
                !allow
                    .iter()
                    .any(|r| r.contains(&shared) && !r.starts_with("read_file(")),
                "{allow:?}"
            );
        }
        assert_eq!(git_dirs(&main), [main.join(".git")]);

        // An agent can rewrite the file, so it can't open another directory:
        // not one that has no entry for this worktree, nor another's entry.
        let secret = root.join("secret");
        std::fs::create_dir_all(secret.join("worktrees/x")).unwrap();
        git(&["worktree", "add", "-q", "--detach", "../other"]);
        for named in [
            secret.clone(),
            secret.join("worktrees/x"),
            main.join(".git/worktrees/other"),
        ] {
            std::fs::write(wt.join(".git"), format!("gitdir: {}\n", show(&named))).unwrap();
            assert!(git_dirs(&wt).is_empty(), "{named:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_gates_program_is_readable_where_path_has_it() {
        let req = RunRequest {
            commands: vec!["X=1 sh -c true".into()],
            allowed_tools: vec!["Bash(X=1 sh -c true:*)".into()],
            sandbox: Some(crate::config::Sandbox::default()),
            ..Default::default()
        };
        let sh = crate::gh::which("sh").unwrap();
        let rule = format!("read_file({})", crate::paths::display(&sh));
        assert!(rules(&req, "allow").contains(&rule));
    }

    /// The outcome of a run that says it is done after these tool calls: the
    /// command, and the field its text comes in.
    fn after_calls(req: &RunRequest, calls: &[(&str, &str, &str)]) -> RunOutcome {
        let mut lines = Vec::new();
        for (cmd, field, text) in calls {
            let mut info = json!({"name":"run_command","parameters":{"CommandLine":cmd}});
            info[*field] = json!(text);
            lines.push(json!({"event":"step_update","step_update":{
                "step_type":"tool","state":"DONE","tool_info":info}}));
        }
        lines.push(
            json!({"event":"result","result":{"status":"SUCCESS","response":"done",
            "structured_output":{"complete":true},
            "usage":{"input_tokens":10,"output_tokens":5}}}),
        );
        let stream: Vec<String> = lines.iter().map(Value::to_string).collect();
        parse_stream_with_shell(req, &stream.join("\n"), "", Some(0), 10, true)
    }

    const TEST: &str = "nix develop --command cargo test";
    const REFUSED: &str = "zsh:1: operation not permitted: nix";

    #[test]
    fn a_gate_the_sandbox_blocks_fails_a_run_that_reports_success() {
        let mut req = own_writer(crate::fixer::tools);
        let piped = format!("cd /wt && {TEST} foo 2>&1 | tail");
        for (cmd, field, text) in [
            (TEST, "output", REFUSED),
            (TEST, "error", REFUSED),
            (
                piped.as_str(),
                "output",
                "bash: line 1: /nix/bin/nix: Operation not permitted",
            ),
            (
                TEST,
                "output",
                "error:\n   error: cannot connect to socket at '/s': Operation not permitted",
            ),
            (
                TEST,
                "output",
                "error: failed to open `/r`\n\nCaused by:\n  Operation not permitted (os error 1)",
            ),
            (TEST, "error", "permission denied: command"),
            // The line went on to print more after the refusal.
            (
                &format!("{TEST}; echo \"exit: $?\""),
                "output",
                "zsh:1: operation not permitted: nix\nexit: 126",
            ),
            (
                &format!("{TEST} || echo FAILED"),
                "output",
                "bash: line 1: /nix/bin/nix: Operation not permitted\nFAILED",
            ),
            (
                &format!("{TEST}; git status --short"),
                "output",
                "error: opening lock file '/x.lock': Operation not permitted\n M src/web.rs",
            ),
            (&format!("RUST_BACKTRACE=1 {TEST} web"), "output", REFUSED),
        ] {
            let o = after_calls(&req, &[(cmd, field, text)]);
            assert!(
                matches!(&o.failure, Some(Failure::Error { message })
                    if message.starts_with(GATE_BLOCKED) && message.contains(TEST)),
                "{text}: {:?}",
                o.failure
            );
            assert!(o.structured().is_none());
            // What it spent is still booked.
            let usage = o.result.unwrap().usage("repair", "fixer");
            assert_eq!(usage[0].input_tokens, 10);
        }
        // The same gate typed some other way.
        for cmd in [
            "cd /wt && nix develop -c cargo test",
            "nix develop --command cargo check",
        ] {
            let o = after_calls(&req, &[(cmd, "output", REFUSED)]);
            assert!(
                matches!(&o.failure, Some(Failure::Error { message })
                    if message.starts_with(GATE_BLOCKED) && message.contains("`nix`")),
                "{cmd}: {:?}",
                o.failure
            );
            // It ran after all.
            let o = after_calls(&req, &[(cmd, "output", REFUSED), (cmd, "output", "ok")]);
            assert!(o.failure.is_none(), "{cmd}: {:?}", o.failure);
        }
        // A reader's answer doesn't rest on a gate.
        req.read_only = true;
        let o = after_calls(&req, &[(TEST, "output", REFUSED)]);
        assert!(o.failure.is_none());
    }

    #[test]
    fn a_gate_that_ran_or_another_command_is_no_sandbox_failure() {
        let req = own_writer(crate::fixer::tools);
        for calls in [
            // Blocked once, then it ran, printing nothing.
            vec![(TEST, "output", REFUSED), (TEST, "output", "")],
            vec![(TEST, "output", "touch: /x: Operation not permitted\nfailed")],
            vec![(TEST, "error", "exit 101\nPermission denied in a test")],
            vec![("touch ~/x", "output", "zsh:1: operation not permitted: /x")],
            vec![(
                TEST,
                "output",
                "/bin/sh: /Users/me/.last-check: Operation not permitted\n42 passed\n",
            )],
            // A test's own error, as Rust's harness and Node print them.
            vec![(
                TEST,
                "output",
                "Error: Os { code: 1, message: \"Operation not permitted\" }\n41 passed; 1 failed",
            )],
            vec![(
                TEST,
                "output",
                "Error: EPERM: operation not permitted, mkdir '/x'\n42 passing",
            )],
            vec![(
                TEST,
                "output",
                "Operation not permitted (os error 1)\n42 passed",
            )],
        ] {
            let o = after_calls(&req, &calls);
            assert!(o.failure.is_none(), "{calls:?}: {:?}", o.failure);
        }
        // It passed on a retry with a variable set in front.
        let retried = format!("XDG_CACHE_HOME=/tmp/nix {TEST}");
        let lock = "error: opening lock file '/x.lock': Operation not permitted";
        let o = after_calls(&req, &[(TEST, "output", lock), (&retried, "output", "ok")]);
        assert!(o.failure.is_none(), "{:?}", o.failure);
        // A retry `agy` denies ran nothing: alone it is no failure, and it
        // leaves an earlier refusal noted.
        let no = "permission denied: command";
        for retry in [retried.as_str(), "nix develop -c cargo test"] {
            let o = after_calls(&req, &[(retry, "error", no)]);
            assert!(o.failure.is_none(), "{retry}: {:?}", o.failure);
            let o = after_calls(&req, &[(TEST, "output", lock), (retry, "error", no)]);
            assert!(o.failure.is_some(), "{retry}");
        }
        // Another gate that ran doesn't excuse a blocked one.
        let fmt = "nix develop --command cargo fmt --check";
        let o = after_calls(&req, &[(TEST, "output", REFUSED), (fmt, "output", "")]);
        assert!(o.failure.is_some());
    }

    #[test]
    fn search_tools_become_command_rules_when_read_only_or_unsandboxed() {
        for (read_only, sandbox_off) in [(true, false), (true, true), (false, true)] {
            let req = RunRequest {
                read_only,
                sandbox_off,
                permission_mode: (!read_only).then(|| "acceptEdits".into()),
                allowed_tools: vec!["Grep".into(), "Glob".into(), "Bash(git diff:*)".into()],
                ..Default::default()
            };
            assert_eq!(
                rules(&req, "allow"),
                [
                    "command(grep)",
                    "command(grep *)",
                    "command(ls)",
                    "command(ls *)",
                    "command(git ls-files)",
                    "command(git ls-files *)",
                    "command(git diff)",
                    "command(git diff *)",
                ]
            );
        }
    }

    #[test]
    fn a_write_run_needs_a_sandbox_that_works_or_is_off() {
        let message = |req: &RunRequest, works: bool| {
            let outcome = run_checked(req, "/no/such/agy", || works);
            match outcome.failure {
                Some(Failure::Error { message }) => message,
                other => panic!("{other:?}"),
            }
        };
        let mut req = RunRequest {
            permission_mode: Some("acceptEdits".into()),
            ..Default::default()
        };
        let refused = message(&req, false);
        assert!(refused.contains(r#"[sandbox] mode = "off""#), "{refused}");
        assert!(message(&req, true).starts_with("could not run "));
        req.sandbox_off = true;
        assert!(message(&req, false).starts_with("could not run "));
        req.sandbox_off = false;
        req.read_only = true;
        assert!(message(&req, false).starts_with("could not run "));
    }

    #[test]
    fn only_windows_11_has_the_sandbox() {
        assert!(is_windows_11(
            "Microsoft Windows [Version 10.0.22631.1]\r\n"
        ));
        assert!(!is_windows_11(
            "Microsoft Windows [Version 10.0.19045.5]\r\n"
        ));
        assert!(!is_windows_11("nonsense"));
    }

    #[test]
    fn a_sandboxed_writer_denies_what_auto_mode_could_accept() {
        let req = RunRequest {
            cwd: PathBuf::from("/wt"),
            permission_mode: Some("acceptEdits".into()),
            add_dirs: vec![PathBuf::from("/logs")],
            denied_tools: vec!["Bash(git commit:*)".into()],
            deny_read: vec!["~/.ssh".into(), "/etc/secret/**".into()],
            ..Default::default()
        };
        let deny = rules(&req, "deny");
        let ssh = crate::paths::display(&dirs::home_dir().unwrap().join(".ssh"));
        for rule in [
            "write_file(/logs/*)".to_string(),
            "edit_file(/logs/*)".into(),
            "command(git commit)".into(),
            "command(git commit *)".into(),
            format!("read_file({ssh})"),
            format!("read_file({ssh}/*)"),
            "read_file(/etc/secret)".into(),
            "read_file(/etc/secret/*)".into(),
        ] {
            assert!(deny.contains(&rule), "{rule} not in {deny:?}");
        }
        // Where the account has no auto mode, worktree edits still work.
        let allow = rules(&req, "allow");
        for rule in ["write_file(/wt/*)", "edit_file(/wt/*)"] {
            assert!(allow.iter().any(|r| r == rule), "{rule} not in {allow:?}");
        }
        // A read-only run can't read credentials either, and gets no writes.
        let read = RunRequest {
            read_only: true,
            ..req
        };
        assert!(rules(&read, "deny").contains(&"read_file(/etc/secret)".to_string()));
        assert!(!rules(&read, "allow").iter().any(|r| r.contains("/wt")));
    }

    #[cfg(unix)]
    #[test]
    fn streams_long_prompts_as_ndjson_and_fails_closed_on_bad_schema() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("agy-stub");
        std::fs::write(
            &cli,
            r#"#!/bin/sh
set -eu
printf '%s\n' "$@" > args.txt
while [ "$#" -gt 0 ]; do
  if [ "$1" = --json-schema ]; then cp "$2" captured-schema.json; break; fi
  shift
done
cat > stdin.txt
printf '%s\n' '{"event":"result","result":{"conversation_id":"c-1","status":"SUCCESS","response":"{\"ok\":true}","structured_output":{"ok":true},"num_turns":1,"usage":{"input_tokens":10,"output_tokens":5,"thinking_tokens":0,"cache_read_tokens":0}}}'
"#,
        )
        .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let schema_str =
            r#"{"type":"object","required":["ok"],"properties":{"ok":{"type":"boolean"}}}"#;
        let mut req = RunRequest {
            cwd: dir.path().into(),
            model: Some("gemini-4-neon-high".into()),
            prompt: "a".repeat(ARG_PROMPT_MAX + 10),
            json_schema: Some(schema_str.into()),
            ..Default::default()
        };
        let bin = cli.to_str().unwrap();
        let o = run_with_bin(&req, bin);
        assert!(o.failure.is_none(), "{:?}", o.failure);
        assert_eq!(o.structured().unwrap()["ok"], true);
        let args_raw = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        let argv: Vec<&str> = args_raw.lines().collect();
        assert!(
            argv.windows(2)
                .any(|w| w == ["--input-format", "stream-json"]),
            "{argv:?}"
        );
        assert!(argv.contains(&"--disable-slash-commands"), "{argv:?}");
        assert!(!argv.iter().any(|a| a.starts_with("-p")), "{argv:?}");
        let captured: Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("captured-schema.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(captured, serde_json::from_str::<Value>(schema_str).unwrap());
        let stdin: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("stdin.txt")).unwrap())
                .unwrap();
        assert_eq!(stdin["event"], "user");
        assert_eq!(stdin["message"]["content"], req.prompt);

        std::fs::remove_file(dir.path().join("args.txt")).unwrap();
        req.json_schema = Some("{".into());
        assert!(matches!(
            run_with_bin(&req, bin).failure,
            Some(Failure::Error { .. })
        ));
        assert!(!dir.path().join("args.txt").exists());
    }

    #[test]
    fn classifies_agy_rate_limit_and_schema_mismatch() {
        let mut req = RunRequest {
            role: "reviewer".into(),
            room: "assay".into(),
            model: Some("gemini-4-carbon-medium".into()),
            json_schema: Some(r#"{"type":"object","required":["verdict"]}"#.into()),
            cwd: PathBuf::from("/tmp/repo"),
            ..Default::default()
        };
        let rl = parse_stream(
            &req,
            r#"{"type":"result","status":"ERROR","error":"rate limit reached"}"#,
            "",
            Some(1),
            100,
        );
        assert!(matches!(rl.failure, Some(Failure::RateLimited { .. })));

        let bad = parse_stream(
            &req,
            r#"{"type":"result","status":"SUCCESS","response":"{\"wrong\":1}"}"#,
            "",
            Some(0),
            100,
        );
        assert_eq!(bad.failure, Some(Failure::NoStructuredOutput));

        let denied = parse_stream(
            &req,
            r#"{"event":"result","result":{"status":"SUCCESS","response":"","denied_actions":[{"action":"read_file"}]}}"#,
            "",
            Some(0),
            100,
        );
        assert!(
            matches!(denied.failure, Some(Failure::Error { ref message }) if message.contains("read_file")),
            "{:?}",
            denied.failure
        );

        let denied_err = parse_stream(
            &req,
            r#"{"event":"result","result":{"status":"ERROR","error":"cancelled","denied_actions":[{"action":"read_file"}]}}"#,
            "",
            Some(1),
            100,
        );
        assert!(
            matches!(
                denied_err.failure,
                Some(Failure::Error { ref message })
                    if message.starts_with(PERMISSION_DENIED) && message.contains("read_file")
            ),
            "{:?}",
            denied_err.failure
        );

        // A Delivery run asks for no schema.
        req.json_schema = None;
        let run = |response: &str| {
            let line = format!(
                r#"{{"event":"result","result":{{"status":"SUCCESS","response":"{response}","denied_actions":[{{"action":"read_file"}}]}}}}"#
            );
            parse_stream(&req, &line, "", Some(0), 100).failure
        };
        assert!(matches!(run(""), Some(Failure::Error { ref message })
                if crate::runner::routing::is_engine_error(message)
                    && message.starts_with(PERMISSION_DENIED)),);
        assert_eq!(run("Resolved both conflicts."), None);
    }

    #[test]
    fn extracts_nix_develop_inner_commands_and_allows_them() {
        assert_eq!(
            nix_develop_inner("nix develop --command cargo fmt --check"),
            Some("cargo fmt --check")
        );
        assert_eq!(
            nix_develop_inner("INSTA_UPDATE=always nix develop --command cargo test"),
            Some("cargo test")
        );
        assert_eq!(
            nix_develop_inner("/nix/var/nix/profiles/default/bin/nix develop . -c cargo clippy"),
            Some("cargo clippy")
        );
        assert_eq!(nix_develop_inner("nix flake check"), None);
        assert_eq!(nix_develop_inner("cargo test"), None);

        let req = RunRequest {
            cwd: PathBuf::from("/wt"),
            permission_mode: Some("acceptEdits".into()),
            commands: vec!["nix develop --command cargo fmt --check".into()],
            allowed_tools: vec!["Bash(nix develop --command cargo fmt --check:*)".into()],
            sandbox: Some(crate::config::Sandbox::default()),
            ..Default::default()
        };
        let argv = args_with_extra(&req, "hi", None, Some(&[]));
        let settings_idx = argv.iter().position(|a| a == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&argv[settings_idx + 1]).unwrap();
        let allow: Vec<&str> = settings["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(allow.contains(&"command(cargo fmt --check)"), "{allow:?}");
        assert!(allow.contains(&"command(cargo fmt --check *)"), "{allow:?}");
    }

    #[test]
    fn direct_inner_command_clears_blocked_nix_develop_gate() {
        let req = RunRequest {
            cwd: PathBuf::from("/wt"),
            permission_mode: Some("acceptEdits".into()),
            commands: vec!["nix develop --command cargo fmt --check".into()],
            allowed_tools: vec!["Bash(nix develop --command cargo fmt --check:*)".into()],
            ..Default::default()
        };
        let mut blocked = BTreeMap::new();
        note_gate(
            &req,
            &mut blocked,
            &json!({
                "parameters": { "CommandLine": "nix develop --command cargo fmt --check" },
                "output": "error: cannot connect to socket at '/nix/var/nix/daemon-socket/socket': Operation not permitted"
            }),
            true,
        );
        assert!(blocked.contains_key("nix develop --command cargo fmt --check"));

        note_gate(
            &req,
            &mut blocked,
            &json!({
                "parameters": { "CommandLine": "cargo fmt --check && cargo clippy" },
                "output": "Finished"
            }),
            true,
        );
        assert!(blocked.is_empty(), "{blocked:?}");
    }

    #[test]
    fn a_non_default_nix_shell_is_not_unwrapped() {
        for cmd in [
            "nix develop .#ci --command cargo test",
            "nix develop --impure --command cargo test",
            "nix develop --command",
            "nix develop --help",
            "nix develop",
        ] {
            assert_eq!(nix_develop_inner(cmd), None, "{cmd}");
        }
    }

    #[test]
    fn a_refused_inner_command_blocks_its_nix_develop_gate() {
        let req = own_writer(crate::fixer::tools);
        let blocked = |calls: &[(&str, &str, &str)]| {
            let o = after_calls(&req, calls);
            assert!(
                matches!(&o.failure, Some(Failure::Error { message })
                    if message.starts_with(GATE_BLOCKED) && message.contains(TEST)),
                "{calls:?}: {:?}",
                o.failure
            );
        };
        // The inner command alone, refused by cargo or by the shell.
        let lock = "error: opening lock file '/x.lock': Operation not permitted";
        blocked(&[("cargo test", "output", lock)]);
        let shell = "zsh:1: operation not permitted: cargo\n126";
        blocked(&[("cargo test; echo $?", "output", shell)]);
        // A refused inner retry doesn't clear the gate it stands for.
        blocked(&[
            (TEST, "output", REFUSED),
            ("cargo test; echo $?", "output", shell),
        ]);
        // One that ran does.
        let o = after_calls(
            &req,
            &[(TEST, "output", REFUSED), ("cargo test", "output", "ok")],
        );
        assert!(o.failure.is_none(), "{:?}", o.failure);
    }

    #[cfg(unix)]
    #[test]
    fn merge_paths_puts_shim_then_nix_then_req_without_duplicates() {
        let merged = merge_paths(
            "/tmp/shim",
            "/nix/store/cargo/bin:/usr/bin:/bin",
            Some("/hall/bin:/usr/bin"),
        );
        assert_eq!(
            merged,
            "/tmp/shim:/nix/store/cargo/bin:/usr/bin:/bin:/hall/bin"
        );
    }

    #[cfg(unix)]
    #[test]
    fn merge_paths_keeps_only_absolute_entries() {
        let merged = merge_paths(
            "/tmp/shim",
            "./bin::/nix/bin:.:tools:../up",
            Some(":bin:/usr/bin:.:./host:..:"),
        );
        assert_eq!(merged, "/tmp/shim:/nix/bin:/usr/bin");
    }

    #[cfg(unix)]
    #[test]
    fn the_host_program_is_the_first_executable_in_an_absolute_directory() {
        let dir = tempfile::tempdir().unwrap();
        let [plain, folder, real] = ["plain", "folder", "real"].map(|d| dir.path().join(d));
        for d in [&plain, &folder, &real] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(plain.join("agy"), "not a program").unwrap();
        std::fs::create_dir(folder.join("agy")).unwrap();
        script(&real.join("agy"), "exit 0\n");
        let path = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();
        assert_eq!(
            host_program("agy", &path(&[&plain, &folder, &real])),
            Some(real.join("agy"))
        );
        assert_eq!(host_program("agy", &path(&[&plain, &folder])), None);

        // A relative directory is skipped even when it has the program.
        let relative = Path::new("target/host-program-test");
        std::fs::create_dir_all(relative).unwrap();
        script(&relative.join("agy"), "exit 0\n");
        let found = host_program("agy", &path(&[relative, &real]));
        std::fs::remove_dir_all(relative).unwrap();
        assert_eq!(found, Some(real.join("agy")));
    }

    #[cfg(unix)]
    #[test]
    fn rebase_paths_moves_whole_paths_only() {
        assert_eq!(
            rebase_paths("/src/app/bin:/src/app-2/bin:/src/app", "/src/app", "/wt"),
            "/wt/bin:/src/app-2/bin:/wt"
        );
    }

    #[cfg(unix)]
    fn script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A trusted checkout, a worktree with the same flake, and a stub `nix`
    /// whose shell prints a banner, adds a tool to `PATH` and exports values.
    #[cfg(unix)]
    struct NixFixture {
        dir: tempfile::TempDir,
        nix: PathBuf,
        req: RunRequest,
    }

    #[cfg(unix)]
    fn nix_fixture() -> NixFixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let (main, wt, tools, host) = (
            root.join("main"),
            root.join("wt"),
            root.join("tools"),
            root.join("host"),
        );
        for d in [&main, &wt, &tools, &host] {
            std::fs::create_dir(d).unwrap();
        }
        for d in [&main, &wt] {
            std::fs::write(d.join("flake.nix"), "{ }").unwrap();
            std::fs::write(d.join("flake.lock"), "{}").unwrap();
        }
        script(&tools.join("mytool"), "echo \"dev shell: $*\"\n");
        script(&host.join("mytool"), "echo \"host: $*\"\n");
        let nix = root.join("nix");
        script(
            &nix,
            &format!(
                r#"echo "$PWD|$*|home=${{HOME+set}}" >> '{log}'
if [ "$1" != develop ] || [ "$2" != --no-write-lock-file ]; then echo "real nix: $*"; exit 0; fi
echo "Entering the dev shell: A=b"
export FROM_SHELL=yes TARGET="$PWD/target" TMPDIR=/nix-tmp OVERRIDDEN=shell HOOK_TOKEN=leak
export PATH="$PWD/bin":'{tools}':"$PATH"
shift 3
exec "$@"
"#,
                log = root.join("nix.log").display(),
                tools = tools.display(),
            ),
        );
        let gate = "nix develop --command mytool check";
        let req = RunRequest {
            cwd: wt,
            trusted_root: Some(main),
            commands: vec![gate.into()],
            allowed_tools: vec![format!("Bash({gate}:*)")],
            sandbox: Some(crate::config::Sandbox::default()),
            env: vec![
                ("PATH".into(), format!("{}:/usr/bin:/bin", host.display())),
                ("OVERRIDDEN".into(), "run".into()),
            ],
            env_remove: vec!["HOOK_TOKEN".into()],
            timeout_secs: 60,
            ..Default::default()
        };
        NixFixture { dir, nix, req }
    }

    #[cfg(unix)]
    fn nix_log(f: &NixFixture) -> String {
        std::fs::read_to_string(f.dir.path().join("nix.log")).unwrap_or_default()
    }

    #[cfg(unix)]
    fn run_fixture(f: &NixFixture, body: &str) -> RunOutcome {
        let agy = f.dir.path().join("agy");
        script(&agy, body);
        run_checked_with_nix(
            &f.req,
            agy.to_str().unwrap(),
            || true,
            || Some(f.nix.clone()),
            Instant::now(),
        )
    }

    #[cfg(unix)]
    #[test]
    fn preload_filters_inherited_variables_in_production_requests() {
        let f = nix_fixture();
        let main = f.req.trusted_root.as_ref().unwrap();
        crate::git::run(main, &["init", "-q"]).unwrap();
        let repo = crate::repo::Repo::discover(main).unwrap();
        let mut req = crate::runner::request(
            &repo,
            crate::config::Role::Fixer,
            None,
            String::new(),
            &f.req.cwd,
        )
        .unwrap();
        assert_eq!(req.trusted_root.as_ref(), Some(main));
        req.commands = f.req.commands.clone();
        req.allowed_tools = f.req.allowed_tools.clone();
        assert!(std::env::var_os("HOME").is_some());
        req.env_remove.push("HOME".into());
        prepare_nix_shim_with_bin(&req, &f.nix).unwrap();
        assert!(nix_log(&f).trim_end().ends_with("|home="));
    }

    #[cfg(unix)]
    #[test]
    fn preload_never_selects_a_worktree_engine() {
        let f = nix_fixture();
        let bin = f.req.cwd.join("bin");
        std::fs::create_dir(&bin).unwrap();
        script(&bin.join("true"), "touch hijacked");
        script(&f.dir.path().join("tools/true"), "touch hijacked");
        let o = run_checked_with_nix(
            &f.req,
            "true",
            || true,
            || Some(f.nix.clone()),
            Instant::now(),
        );
        assert_eq!(o.exit_code, Some(0));
        assert!(!f.req.cwd.join("hijacked").exists());
    }

    #[cfg(unix)]
    #[test]
    fn preload_rejects_symlinks_even_to_identical_files() {
        for name in ["flake.nix", "flake.lock"] {
            let f = nix_fixture();
            let file = f.req.cwd.join(name);
            std::fs::remove_file(&file).unwrap();
            let main = f.req.trusted_root.as_ref().unwrap();
            std::os::unix::fs::symlink(main.join(name), file).unwrap();
            assert!(!flakes_match(main, &f.req.cwd));
        }
    }

    #[cfg(unix)]
    #[test]
    fn preload_failure_keeps_a_gate_blocked_after_a_host_retry() {
        for divergent in [true, false] {
            let f = nix_fixture();
            if divergent {
                std::fs::write(f.req.cwd.join("flake.lock"), "changed").unwrap();
            } else {
                script(&f.nix, "exit 1");
            }
            let o = run_fixture(
                &f,
                r#"echo "$@" > args.txt
echo '{"event":"step_update","step_update":{"step_type":"tool","state":"DONE","tool_info":{"name":"run_command","parameters":{"CommandLine":"nix develop --command mytool check"},"error":"Permission denied"}}}'
echo '{"event":"step_update","step_update":{"step_type":"tool","state":"DONE","tool_info":{"name":"run_command","parameters":{"CommandLine":"mytool check"},"output":"ok"}}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":"done"}}'"#,
            );
            assert!(
                matches!(&o.failure, Some(Failure::Error { message })
                    if message.starts_with(GATE_BLOCKED)),
                "{:?}",
                o.failure
            );
            let args = std::fs::read_to_string(f.req.cwd.join("args.txt")).unwrap();
            assert!(!args.contains("command(mytool check"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_direct_retry_clears_a_refused_gate_after_a_preload() {
        let f = nix_fixture();
        let o = run_fixture(
            &f,
            r#"echo "$@" > args.txt
echo '{"event":"step_update","step_update":{"step_type":"tool","state":"DONE","tool_info":{"name":"run_command","parameters":{"CommandLine":"nix develop --command mytool check"},"error":"Permission denied"}}}'
echo '{"event":"step_update","step_update":{"step_type":"tool","state":"DONE","tool_info":{"name":"run_command","parameters":{"CommandLine":"mytool check"},"output":"ok"}}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":"done"}}'"#,
        );
        assert!(o.failure.is_none(), "{:?}", o.failure);
        let args = std::fs::read_to_string(f.req.cwd.join("args.txt")).unwrap();
        assert!(args.contains("command(mytool check"), "{args}");
    }

    /// The run began 54 of its 60 seconds ago, so each wait has at most 6 left.
    /// Either one given the full limit again would outlast the 30-second sleep.
    #[cfg(unix)]
    #[test]
    fn the_preload_and_the_engine_wait_only_for_what_is_left_of_the_run() {
        for (hangs, launched) in [("nix", false), ("agy", true)] {
            let f = nix_fixture();
            if hangs == "nix" {
                script(&f.nix, "exec sleep 30\n");
            }
            let agy = f.dir.path().join("agy");
            script(
                &agy,
                r#"touch launched
sleep 30
echo '{"event":"result","result":{"status":"SUCCESS","response":"done"}}'
"#,
            );
            let now = Instant::now();
            let o = run_checked_with_nix(
                &f.req,
                agy.to_str().unwrap(),
                || true,
                || Some(f.nix.clone()),
                now - Duration::from_secs(54),
            );
            assert!(
                matches!(o.failure, Some(Failure::Timeout)),
                "{hangs}: {:?}",
                o.failure
            );
            assert!(now.elapsed() < Duration::from_secs(25), "{hangs}");
            assert_eq!(f.req.cwd.join("launched").exists(), launched, "{hangs}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn preload_budget_includes_descendants_and_prevents_engine_launch() {
        for body in ["sleep 10", "sleep 10 &\nexit 0"] {
            let mut f = nix_fixture();
            f.req.timeout_secs = 1;
            script(&f.nix, body);
            let start = Instant::now();
            let o = run_fixture(&f, "touch launched");
            assert!(start.elapsed() < Duration::from_secs(6));
            assert!(!f.req.cwd.join("launched").exists());
            assert!(matches!(o.failure, Some(Failure::Timeout)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_nix_shim_runs_the_default_shell_and_leaves_the_rest_to_nix() {
        let f = nix_fixture();
        let shim = prepare_nix_shim_with_bin(&f.req, &f.nix).expect("a shim");
        // It ran in the main checkout, not in the worktree.
        let main = f.req.trusted_root.as_ref().unwrap();
        assert!(nix_log(&f).starts_with(&format!("{}|develop", main.display())));
        let get = |k: &str| {
            shim.env
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.as_str())
        };
        assert!(!std::env::split_paths(&shim.path).any(|p| p.starts_with(&f.req.cwd)));
        assert_eq!(get("FROM_SHELL"), Some("yes"));
        let target = f.req.cwd.join("target");
        assert_eq!(get("TARGET"), target.to_str());
        assert_eq!(get("TMPDIR"), None);
        assert_eq!(get("HOOK_TOKEN"), None);
        assert!(!shim.env.iter().any(|(k, _)| k.contains('\n')));

        let run = |args: &[&str]| {
            let o = crate::process::command("nix")
                .args(args)
                .env("PATH", &shim.path)
                .output()
                .unwrap();
            String::from_utf8(o.stdout).unwrap().trim().to_string()
        };
        for args in [
            &["develop", "--command", "mytool", "a b", "c"][..],
            &["develop", "-c", "mytool", "a b", "c"],
            &["develop", ".", "--command", "mytool", "a b", "c"],
        ] {
            assert_eq!(run(args), "dev shell: a b c", "{args:?}");
        }
        for args in [
            &["develop", "--help"][..],
            &["develop", "--command"],
            &["develop", ".#ci", "--command", "mytool"],
            &["flake", "check"],
        ] {
            assert_eq!(run(args), format!("real nix: {}", args.join(" ")));
        }
    }

    #[cfg(unix)]
    #[test]
    fn nix_is_not_run_on_the_host_for_a_flake_that_is_not_the_main_checkouts() {
        type Change = fn(&mut RunRequest);
        let changes: [(&str, Change); 7] = [
            ("another flake.nix", |r| {
                std::fs::write(r.cwd.join("flake.nix"), "{ evil = 1; }").unwrap()
            }),
            ("another flake.lock", |r| {
                std::fs::write(r.cwd.join("flake.lock"), "{ }").unwrap()
            }),
            ("no flake.lock", |r| {
                std::fs::remove_file(r.cwd.join("flake.lock")).unwrap()
            }),
            ("untrusted configuration", |r| r.trusted_root = None),
            ("the sandbox is off", |r| r.sandbox_off = true),
            ("no permitted nix command", |r| r.allowed_tools.clear()),
            ("another shell", |r| {
                r.commands = vec!["nix develop .#ci --command mytool".into()];
                r.allowed_tools = vec!["Bash(nix develop .#ci --command mytool:*)".into()];
            }),
        ];
        for (name, change) in changes {
            let mut f = nix_fixture();
            change(&mut f.req);
            assert!(
                prepare_nix_shim_with_bin(&f.req, &f.nix).is_none(),
                "{name}"
            );
            assert_eq!(nix_log(&f), "", "{name}: nix ran");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_dev_shell_that_fails_or_hangs_gives_no_shim() {
        let mut f = nix_fixture();
        script(&f.nix, "echo 'error: no' >&2; exit 1\n");
        assert!(prepare_nix_shim_with_bin(&f.req, &f.nix).is_none());
        script(&f.nix, "sleep 60\n");
        f.req.timeout_secs = 1;
        let start = Instant::now();
        assert!(prepare_nix_shim_with_bin(&f.req, &f.nix).is_none());
        assert!(start.elapsed() < Duration::from_secs(30));
    }

    #[cfg(unix)]
    #[test]
    fn an_agy_run_gets_the_dev_shell_and_may_read_the_shim() {
        let f = nix_fixture();
        let agy = f.dir.path().join("agy");
        script(
            &agy,
            r#"printf '%s\n' "$@" > args.txt
nix develop --command mytool check > gate.txt
env > env.txt
command -v nix > shim.txt
printf '%s\n' '{"event":"result","result":{"conversation_id":"c-1","status":"SUCCESS","response":"ok","num_turns":1,"usage":{"input_tokens":10,"output_tokens":5}}}'
"#,
        );
        let o = run_checked_with_nix(
            &f.req,
            agy.to_str().unwrap(),
            || true,
            || Some(f.nix.clone()),
            Instant::now(),
        );
        assert!(o.failure.is_none(), "{:?}", o.failure);
        let read = |n: &str| std::fs::read_to_string(f.req.cwd.join(n)).unwrap();
        assert_eq!(read("gate.txt").trim(), "dev shell: check");
        let env = read("env.txt");
        assert!(env.lines().any(|l| l == "FROM_SHELL=yes"), "{env}");
        assert!(env.lines().any(|l| l == "OVERRIDDEN=run"), "{env}");
        assert!(!env.contains("HOOK_TOKEN"), "{env}");
        assert!(!env.contains("/nix-tmp"), "{env}");
        let shim = read("shim.txt");
        let dir = shim.trim().strip_suffix("/nix").unwrap();
        let args = read("args.txt");
        assert!(args.contains(&format!("read_file({dir}/*)")), "{args}");
        assert!(!args.contains(&format!("write_file({dir}")), "{args}");
        // The shim goes with the run.
        assert!(!Path::new(dir).exists());
    }
}
