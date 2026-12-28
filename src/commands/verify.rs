//! `hall verify`: live-app verification status, `.hallmark/skills/verify/SKILL.md`
//! scaffolding, and optional runtime smoke command execution (ADR 0098).

use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::VerifyArgs;
use crate::config::{Config, parse_duration};
use crate::error::{ErrorCode, HallError, Result};
use crate::event::short;
use crate::output::{Render, Response};
use crate::repo::Repo;
use crate::skills;

#[derive(Debug, Serialize, JsonSchema)]
pub struct VerifyRun {
    pub command: String,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct VerifyOut {
    pub skill_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_on_base: Option<String>,
    pub skill_in_worktree: bool,
    pub verify_model: String,
    pub verify_exec: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initialized: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<VerifyRun>,
}

impl Render for VerifyOut {
    fn render(&self) -> String {
        let mut s = String::new();
        if let Some(p) = &self.initialized {
            s.push_str(&format!("✓ wrote {p}\n"));
        }
        if let Some(r) = &self.run {
            let mark = if r.passed { "✓" } else { "✗" };
            let detail = if r.timed_out {
                "timed out".to_string()
            } else if let Some(code) = r.exit_code {
                format!("exit {code}")
            } else {
                "could not start".to_string()
            };
            s.push_str(&format!(
                "{mark} verify `{}` ({detail}) in {}ms\n",
                r.command, r.duration_ms
            ));
            if !r.output.is_empty() {
                s.push_str(&format!("{}\n", r.output));
            }
            return s;
        }
        let skill_status = match (&self.skill_on_base, self.skill_in_worktree) {
            (Some(b), _) => format!("active ({b})"),
            (None, true) => "present in worktree (applies once merged to base)".into(),
            (None, false) => "not set up yet (`hall verify --init`)".into(),
        };
        s.push_str(&format!(
            "verify skill:   {} — {skill_status}\n",
            self.skill_path
        ));
        s.push_str(&format!(
            "verifier:       model={} · verify_exec={}\n",
            self.verify_model, self.verify_exec
        ));
        match &self.verify_command {
            Some(cmd) => s.push_str(&format!("verify_command: {cmd}\n")),
            None => s.push_str("verify_command: (not configured)\n"),
        }
        s
    }
}

pub fn run(cwd: &Path, a: VerifyArgs) -> Result<Response> {
    let (repo_opt, root, cfg) = match Repo::discover(cwd) {
        Ok(r) => {
            let root = r.toplevel.clone();
            let cfg = r.config.clone();
            (Some(r), root, cfg)
        }
        Err(e) if e.code == ErrorCode::NotARepo => (None, cwd.to_path_buf(), Config::default()),
        Err(e) => return Err(e),
    };

    let skill_rel = skills::path("verify");
    let skill_file = root.join(&skill_rel);

    let initialized = if a.init {
        if crate::repo::headless() && crate::repo::actor() == crate::assayer::ROLE {
            return Err(HallError::new(
                ErrorCode::GateDenied,
                "headless assayer runs are read-only and may not write .hallmark/skills/verify/SKILL.md",
            )
            .next(["hall verify --status"]));
        }
        if skill_file.exists() && !a.force {
            return Err(HallError::usage(format!(
                "{skill_rel} already exists; pass --force to overwrite"
            ))
            .next(["hall verify --status", "hall verify --init --force"]));
        }
        if let Some(parent) = skill_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let template = render_template(&root, &cfg);
        std::fs::write(&skill_file, template)?;
        Some(crate::paths::display(&skill_file))
    } else {
        None
    };

    let skill_on_base = repo_opt.as_ref().and_then(|repo| {
        let base_name = repo
            .current_item()
            .map(|i| i.base)
            .unwrap_or_else(|| repo.config.base.clone());
        let base = crate::assayer::base::Base::resolve(repo, &base_name).ok()?;
        let s = skills::read(&repo.main_root, &base.sha, "verify")?;
        Some(format!(
            "{} on {} at {}",
            s.mode.as_str(),
            base.name,
            short(&base.sha)
        ))
    });
    let skill_in_worktree = skill_file.is_file();

    let verify_cmd = cfg.verify_command.trim();
    let verify_command = (!verify_cmd.is_empty()).then(|| verify_cmd.to_string());

    let should_run = a.run || (!a.status && !a.init && verify_command.is_some());
    let run_result = if should_run {
        let Some(cmd) = verify_command.as_deref() else {
            return Err(
                HallError::usage("no `verify_command` is configured in .hallmark.toml").next([
                    "hall config set verify_command \"<smoke command>\"",
                    "hall verify --init",
                ]),
            );
        };
        let timeout_secs = match a.timeout.as_deref() {
            Some(raw) => parse_duration(raw)
                .ok_or_else(|| {
                    HallError::usage(format!("invalid --timeout `{raw}` (expected e.g. 5m, 90s)"))
                })?
                .max(0) as u64,
            None => parse_duration(&cfg.gates_timeout).unwrap_or(300).max(0) as u64,
        };
        let mut env: Vec<(String, String)> = vec![("HALL_NO_HOOKS".into(), "1".into())];
        if let Some(p) = crate::fixer::path_with_hall() {
            env.push(p);
        }
        let env_ref: Vec<(&str, &str)> =
            env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let start = Instant::now();
        let res = run_verify_command(cmd, &root, timeout_secs, &env_ref);
        let duration_ms = start.elapsed().as_millis() as u64;
        let passed = res.failure().is_none();
        let combined = if let Some(err) = &res.spawn_error {
            format!("could not start: {err}")
        } else {
            format!("{}\n{}", res.stdout.trim(), res.stderr.trim())
                .trim()
                .to_string()
        };
        let output = clip_tail(&combined, 40, 4000);
        Some(VerifyRun {
            command: cmd.to_string(),
            passed,
            exit_code: res.code,
            timed_out: res.timed_out,
            duration_ms,
            output,
        })
    } else {
        None
    };

    let failed = run_result.as_ref().is_some_and(|r| !r.passed);
    let mut next = Vec::new();
    if initialized.is_some() {
        next.push("hall verify --status".into());
    } else if !skill_in_worktree && skill_on_base.is_none() {
        next.push("hall verify --init".into());
    }
    if verify_command.is_some() && run_result.is_none() {
        next.push("hall verify --run".into());
    }
    if !cfg.verify_exec {
        next.push("hall config set verify_exec true".into());
    }
    if next.is_empty() {
        next.push("hall status".into());
    }

    let out = VerifyOut {
        skill_path: skill_rel,
        skill_on_base,
        skill_in_worktree,
        verify_model: cfg.verify,
        verify_exec: cfg.verify_exec,
        verify_command,
        initialized,
        run: run_result,
    };
    let mut resp = Response::new(out, next);
    if failed {
        resp.exit = ErrorCode::ChecksFailed.exit_code();
    }
    Ok(resp)
}

/// Runs `cmd` in its own process group so a timeout kills the entire tree
/// (including backgrounded dev servers) and never hangs waiting on open pipes.
fn run_verify_command(
    cmd: &str,
    dir: &Path,
    timeout: u64,
    env: &[(&str, &str)],
) -> crate::fixer::CommandRun {
    use wait_timeout::ChildExt;
    let mut c = crate::commands::new::shell(cmd);
    c.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("CLAUDECODE");
    for (k, v) in env {
        c.env(k, v);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            return crate::fixer::CommandRun {
                code: None,
                stdout: String::new(),
                stderr: String::new(),
                timed_out: false,
                spawn_error: Some(e.to_string()),
            };
        }
    };
    let reader = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut s = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut s);
            }
            String::from_utf8_lossy(&s).into_owned()
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|o| Box::new(o) as Box<dyn Read + Send>),
    );
    let (code, timed_out) = if timeout == 0 {
        (child.wait().ok().and_then(|s| s.code()), false)
    } else {
        match child.wait_timeout(Duration::from_secs(timeout)) {
            Ok(Some(s)) => (s.code(), false),
            _ => {
                kill_tree(&mut child);
                (None, true)
            }
        }
    };
    crate::fixer::CommandRun {
        code,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
        timed_out,
        spawn_error: None,
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(pgid) = libc::pid_t::try_from(child.id())
        && pgid > 0
    {
        // SAFETY: `child` was spawned with `process_group(0)`, so `pgid` is
        // its own process group (> 0, never 0 or -1). Sending SIGKILL to
        // `-pgid` terminates the shell and any backgrounded descendants.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = crate::process::command("taskkill")
            .args(["/T", "/F", "/PID", &pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn clip_tail(text: &str, max_lines: usize, max_bytes: usize) -> String {
    if text.is_empty() {
        return String::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut out = lines[lines.len().saturating_sub(max_lines)..].join("\n");
    if out.len() > max_bytes {
        let mut cut = out.len() - max_bytes;
        while !out.is_char_boundary(cut) {
            cut += 1;
        }
        out = format!("…{}", &out[cut..]);
    }
    out
}

/// Renders a starter `.hallmark/skills/verify/SKILL.md` tailored to the
/// repository's detected stack and configured gates.
fn render_template(root: &Path, cfg: &Config) -> String {
    let detected = crate::detect::gates(root);
    let gates: Vec<String> = if !cfg.gates.is_empty() {
        cfg.gate_commands()
    } else {
        detected
    };
    let start_hint = detect_start_hint(root);
    let gates_section = if gates.is_empty() {
        "- (add your repo's build/test commands here)".to_string()
    } else {
        gates
            .iter()
            .map(|g| format!("- `{g}`"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        r#"---
name: verify
description: How to boot, seed, and verify this live application before `hall propose-ready`.
---

# Live verification for this repository

Run these checks before calling `hall propose-ready` (and whenever the
executable Verifier needs to confirm or refute a runtime finding). Keep this
file accurate — Hallmark reads it from the base branch (`{base}`).

## 1. Environment and prerequisites

- Required env vars / `.env` setup: (list non-secret dev defaults or `.env.example`)
- Dependencies / seed data: (e.g. local database, migrations, fixture seed command)

## 2. Start the application

```sh
{start_hint}
```

- Readiness check: (e.g. `curl -sf http://127.0.0.1:3000/health`)
- Dev auth / test user: (how to authenticate locally without production secrets)

## 3. Live smoke checks

Exercise the changed behaviour against the real running app:
- Automated gates:
{gates_section}
- Live end-to-end journey: (replace with concrete curl / CLI / Playwright checks)

## 4. Visual evidence and teardown

- Attach screenshots or recordings of UI changes with `hall attach <file> --caption "..."`.
- Stop all background processes and verify `git status` is clean before committing.
"#,
        base = cfg.base,
    )
}

fn detect_start_hint(root: &Path) -> &'static str {
    if root.join("Cargo.toml").is_file() {
        "cargo run -- --help   # replace with your app's local server or CLI smoke command"
    } else if root.join("package.json").is_file() {
        "npm run dev           # replace with your repo's local startup command"
    } else if root.join("pyproject.toml").is_file() || root.join("requirements.txt").is_file() {
        "uv run app            # replace with your repo's local startup command"
    } else if root.join("go.mod").is_file() {
        "go run .              # replace with your repo's local startup command"
    } else {
        "# add the command that boots this app locally"
    }
}
