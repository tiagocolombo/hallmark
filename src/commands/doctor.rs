//! `hall doctor`: each failed check names the command that fixes it.

use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::DoctorArgs;
use crate::config::Tool;
use crate::error::Result;
use crate::integrations::{self, Integration};
use crate::output::{Render, Response};
use crate::repo::Repo;
use crate::{gh, git, paths};

#[derive(Debug, Serialize, JsonSchema)]
pub struct DoctorOut {
    /// True when every check passed.
    pub healthy: bool,
    pub checks: Vec<Check>,
    /// Hallmark's hooks, plugin and MCP server in Claude Code and in each
    /// other engine on this machine.
    pub integrations: Vec<Integration>,
    /// OpenFactory-style 4-station, 9-row factory readiness audit (`--factory`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub factory: Option<FactoryAudit>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FactoryAudit {
    pub ready: bool,
    pub passed: usize,
    pub total: usize,
    pub rows: Vec<FactoryRow>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FactoryRow {
    /// Find, Build, Check, or Ship.
    pub station: String,
    /// upkeep, tools, principles, instructions, safety, fresh-copy,
    /// self-check, second-review, merge.
    pub row: String,
    /// pass, fail, or warn.
    pub status: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    /// The command that fixes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

impl Render for DoctorOut {
    fn render(&self) -> String {
        let mut s = String::new();
        for c in &self.checks {
            let mark = if c.ok { "✓" } else { "✗" };
            s.push_str(&format!("{mark} {}: {}", c.name, c.detail));
            if let Some(f) = &c.fix {
                s.push_str(&format!("  →  {f}"));
            }
            s.push('\n');
        }
        if let Some(f) = &self.factory {
            s.push_str(&format!(
                "\nFactory readiness ({}/{}):\n",
                f.passed, f.total
            ));
            for r in &f.rows {
                let mark = match r.status.as_str() {
                    "pass" => "✓",
                    "warn" => "!",
                    _ => "✗",
                };
                s.push_str(&format!(
                    "  {mark} [{}] {:<14} {}",
                    r.station, r.row, r.detail
                ));
                if let Some(fix) = &r.fix {
                    s.push_str(&format!("  →  {fix}"));
                }
                s.push('\n');
            }
        }
        s
    }
}

fn check(name: &str, ok: bool, detail: impl Into<String>, fix: Option<&str>) -> Check {
    Check {
        name: name.into(),
        ok,
        detail: detail.into(),
        fix: if ok { None } else { fix.map(String::from) },
    }
}

/// The Assay Office's checkouts left outside `assay_dir`, as after a change
/// of it (ADR 0090), or an `assay_dir` that can't be used. None when every
/// checkout is in place.
fn assay_checkouts_check(repo: &Repo) -> Option<Check> {
    match crate::assayer::assay_dir(repo) {
        Ok(dir) => left_outside(&git::worktrees(&repo.main_root).ok()?, &dir, &repo.name),
        Err(e) => Some(check(
            "assay checkouts",
            false,
            e.message,
            Some("hall config unset assay_dir"),
        )),
    }
}

/// The detached worktrees with an assay checkout's name whose directory
/// isn't `dir`.
fn left_outside(worktrees: &[git::Worktree], dir: &Path, repo_name: &str) -> Option<Check> {
    let left: Vec<&Path> = worktrees
        .iter()
        .filter(|w| w.branch.is_none())
        .map(|w| w.path.as_path())
        .filter(|p| p.parent() != Some(dir))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| crate::assayer::is_checkout_name(repo_name, &n.to_string_lossy()))
        })
        .collect();
    if left.is_empty() {
        return None;
    }
    let shown: Vec<String> = left.iter().map(|p| paths::display(p)).collect();
    let fix: Vec<String> = left
        .iter()
        .map(|p| {
            format!(
                "git worktree remove --force {}",
                crate::commands::new::shell_quote(&p.to_string_lossy())
            )
        })
        .collect();
    Some(check(
        "assay checkouts",
        false,
        format!(
            "{} outside assay_dir ({}): {}",
            left.len(),
            paths::display(dir),
            shown.join(", ")
        ),
        Some(&fix.join(" && ")),
    ))
}

fn engine_check(
    config: &crate::config::Config,
    probe: &crate::runner::routing::EngineProbe,
    status: crate::runner::routing::EngineStatus,
) -> Check {
    let name = probe.label(config);
    let (mut detail, fix) = crate::engine::check::doctor::probe(probe, config);
    let mut fixes: Vec<_> = fix.into_iter().collect();
    if let Some(until) = status.until {
        detail.push_str(&format!(" Hallmark rate-limited until {until}."));
        fixes.push(format!("retry {name} after {until}"));
    }
    if let Some((until, why)) = &status.backoff {
        detail.push_str(&format!(" Resting until {until} after it failed: {why}."));
        fixes.push(format!("fix what stopped {name}, or wait until {until}"));
    }
    if !status.exhausted_roles.is_empty() {
        let roles = status.exhausted_roles.join(", ");
        detail.push_str(&format!(" Last engine chain exhausted for {roles}."));
        fixes.push(format!("check {roles} fallbacks and retry"));
    }
    if fixes.is_empty() {
        detail.push_str(" No reported credit or rate limits.");
    }
    check(
        &name,
        fixes.is_empty(),
        detail,
        Some(&fixes.join(", then ")),
    )
}

/// Formal specs check (ADR 0097): reports the configured TLA+ runner
/// (default: built-in `everystate`, zero JVM) and how many `.tla` specs
/// live under `[specs] dir`.
fn specs_check(repo: &Repo) -> Option<Check> {
    use crate::config::{SpecMode, SpecRunner};
    if repo.config.specs.mode == SpecMode::Off {
        return None;
    }
    let dir = repo.main_root.join(&repo.config.specs.dir);
    let discovered = crate::spec::discover(&dir, &repo.main_root.join(&repo.config.specs.traces));
    let count = discovered.specs.len();
    match repo.config.specs.runner {
        SpecRunner::Builtin => {
            if count == 0 {
                return None;
            }
            Some(check(
                "specs",
                true,
                format!(
                    "{count} TLA+ spec{} in {} (built-in everystate, zero JVM)",
                    if count == 1 { "" } else { "s" },
                    repo.config.specs.dir
                ),
                None,
            ))
        }
        SpecRunner::Tlx | SpecRunner::Tlc => {
            let bin = repo.config.specs.runner.as_str();
            let found = crate::gh::which(bin).is_some();
            let detail = if found {
                format!(
                    "{count} TLA+ specs in {} (runner: {bin})",
                    repo.config.specs.dir
                )
            } else {
                format!("runner `{bin}` not found on PATH")
            };
            let fix = (!found).then(|| {
                format!(
                    "install `{bin}`, or `hall config set specs.runner builtin` to use the built-in Rust checker"
                )
            });
            Some(check("specs", found, detail, fix.as_deref()))
        }
    }
}

/// The repo's skills (ADR 0037) as the reviewer and the fixer read them:
/// from the base branch. None when the repo has none anywhere.
fn skills_check(repo: &Repo) -> Option<Check> {
    use crate::skills::{DIR, KNOWN, list};
    let base = crate::assayer::base::Base::resolve(repo, &repo.config.base).ok()?;
    let listing = list(&repo.main_root, &base.sha);
    if listing.is_empty() {
        return repo.main_root.join(DIR).is_dir().then(|| {
            check(
                "skills",
                true,
                format!("{DIR} isn't on {} yet; it applies once merged", base.name),
                None,
            )
        });
    }
    let found: Vec<String> = listing
        .found
        .iter()
        .map(|(n, m)| format!("{n} ({})", m.as_str()))
        .collect();
    let mut detail = if found.is_empty() {
        format!("none in use on {}", base.name)
    } else {
        format!("{} on {}", found.join(", "), base.name)
    };
    if listing.problems.is_empty() {
        return Some(check("skills", true, detail, None));
    }
    detail.push_str("; ");
    detail.push_str(&listing.problems.join("; "));
    let known: Vec<&str> = KNOWN.iter().map(|(k, _)| *k).collect();
    let fix = format!(
        "keep only {DIR}/<name>/SKILL.md, with <name> one of {}",
        known.join(", ")
    );
    Some(check("skills", false, detail, Some(&fix)))
}

/// Gates used to run under `[budget.review] timeout`. A repo that raised it
/// for slow gates now kills them at `gates_timeout`: say so.
fn gate_timeout_check(config: &crate::config::Config) -> Option<Check> {
    if config.gates.is_empty() {
        return None;
    }
    // Only a limit the repo set itself can be a leftover.
    let raw = config
        .budget
        .role(crate::config::Role::Reviewer)
        .and_then(|b| b.timeout.clone())?;
    let review = crate::config::parse_duration(&raw).filter(|s| *s > 0)? as u64;
    let longest = config.longest_gate_secs();
    let unlimited = config
        .gates
        .iter()
        .any(|g| config.gate_timeout_secs(g) == 0);
    if unlimited || review <= longest {
        return None;
    }
    let fix = format!("hall config set gates_timeout {raw}");
    Some(check(
        "gates timeout",
        false,
        format!(
            "gates stop after {longest}s at most, not the reviewer's {review}s \
             ([budget.review] timeout no longer applies to them)"
        ),
        Some(&fix),
    ))
}

/// The extensions turned on (ADR 0038), with their credit, and for the
/// reviewer, whether the base branch has the setting yet. None when none is.
fn extensions_check(repo: &Repo) -> Option<Check> {
    use crate::extensions::{CATALOG, Role};
    let base = crate::assayer::base::Base::resolve(repo, &repo.config.base).ok();
    let reviews = |id: &str| {
        base.as_ref()
            .map_or(&repo.config, |b| &b.config)
            .extensions
            .roles(id)
            .contains(&Role::Reviewer)
    };
    let mut parts = Vec::new();
    for e in CATALOG {
        let mut roles: Vec<String> = repo
            .config
            .extensions
            .roles(e.id)
            .iter()
            .filter(|r| **r != Role::Reviewer)
            .map(|r| r.as_str().to_string())
            .collect();
        let here = repo.config.extensions.roles(e.id).contains(&Role::Reviewer);
        let name = base.as_ref().map_or("the base", |b| b.name.as_str());
        match (here, reviews(e.id)) {
            (true, true) => roles.push("reviewer".into()),
            (true, false) => roles.push(format!("reviewer once .hallmark.toml is on {name}")),
            (false, true) => roles.push(format!("reviewer until .hallmark.toml is on {name}")),
            (false, false) => {}
        }
        if !roles.is_empty() {
            parts.push(format!("{} ({}): {}", e.id, e.credit(), roles.join(", ")));
        }
    }
    (!parts.is_empty()).then(|| check("extensions", true, parts.join("; "), None))
}

/// The login service, repaired when it names a missing binary or another
/// home and start at login is on (ADR 0111). None when there is none.
fn login_check() -> Option<Check> {
    use crate::daemon::service::{self, Login};
    let (ok, detail) = match service::check() {
        Ok(Login::Absent) => return None,
        Ok(Login::LeftAlone(why)) => (true, format!("left alone: {why}")),
        Ok(Login::Healthy(program)) => (true, format!("runs {program}")),
        Ok(Login::Repaired { faults, program }) => (
            true,
            format!("repaired: it named {faults}; it runs {program} with your own home now"),
        ),
        Ok(Login::Faulty { faults, why }) => {
            (false, format!("it names {faults}; not repaired: {why}"))
        }
        Err(e) => (false, e.message),
    };
    Some(check(
        "login service",
        ok,
        detail,
        Some(
            "with the installed hall, `hall daemon start --at-login` repairs it and \
             `hall daemon stop --at-login` removes it",
        ),
    ))
}

pub fn doctor(cwd: &Path, a: DoctorArgs) -> Result<Response> {
    doctor_with_repo_probes(cwd, a, true)
}

pub(crate) fn doctor_with_repo_probes(
    cwd: &Path,
    a: DoctorArgs,
    allow_repo_probes: bool,
) -> Result<Response> {
    let mut checks = Vec::new();

    // Being behind isn't unhealthy: the detail says what's newer.
    let mut hall = env!("HALL_VERSION").to_string();
    if let Some(note) = crate::commands::update::notice() {
        hall = format!("{hall}; {note}");
    }
    checks.push(check("hall", true, hall, None));

    match git::version() {
        Some(v) => checks.push(check("git", true, v, None)),
        None => checks.push(check("git", false, "not found", Some("install git"))),
    }
    match gh::auth_status() {
        Some((p, true)) => checks.push(check(
            "gh",
            true,
            format!("logged in ({})", paths::display(&p)),
            None,
        )),
        Some((p, false)) => checks.push(check(
            "gh",
            false,
            format!("not logged in ({})", paths::display(&p)),
            Some("gh auth login"),
        )),
        None => checks.push(check(
            "gh",
            false,
            "not found; needed for --issue and the default ship command",
            Some("install gh, or `hall config set --user tools.gh /path/to/gh`"),
        )),
    }
    let repo = Repo::discover(cwd);
    // A clone can supply executable paths and endpoints that receive user keys.
    // Until local initialization (and outside `hall setup`'s automatic first-time
    // init, or from an untrusted linked worktree), only probe the default Claude CLI.
    let trusted = repo.as_ref().ok().filter(|r| {
        allow_repo_probes
            && r.initialized()
            && r.config_path
                .as_ref()
                .and_then(|p| p.parent())
                .is_none_or(|d| d == r.main_root)
    });
    let default = crate::config::Config::default();
    let config = trusted.map_or(&default, |r| &r.config);
    for (probe, status) in crate::runner::routing::configured_engines(trusted) {
        checks.push(engine_check(config, &probe, status));
    }

    let exe = paths::normalize(&std::env::current_exe()?);
    let installed = crate::engine::check::doctor::plugin_installed();
    let mine = integrations::status(Tool::Claude, &exe, installed);
    for p in &mine.parts {
        let detail = match (p.name.as_str(), p.state.as_str()) {
            ("plugin", "ok") => "hallmark (user)",
            ("hooks", "ok") => {
                "SessionStart UserPromptSubmit PreToolUse PostToolUse Stop Notification → this hall"
            }
            ("mcp", "ok") => "hall mcp → this hall",
            _ => p.detail.as_str(),
        };
        checks.push(check(&p.name, p.state == "ok", detail, mine.fix.as_deref()));
    }
    let mut all = vec![mine];
    for tool in integrations::OTHERS {
        if !integrations::present(tool) {
            continue;
        }
        let i = integrations::status(tool, &exe, true);
        let detail: Vec<String> = i
            .parts
            .iter()
            .map(|p| format!("{} {}", p.name, p.detail))
            .collect();
        checks.push(check(
            &format!("{} integration", i.engine),
            i.ok,
            detail.join(", "),
            i.fix.as_deref(),
        ));
        all.push(i);
    }

    match repo {
        Err(_) => checks.push(check(
            "repo",
            true,
            "not in a git repository; repo checks skipped",
            None,
        )),
        Ok(repo) => {
            if repo.initialized() {
                let gates = if repo.config.gates.is_empty() {
                    "no gates configured".to_string()
                } else {
                    format!("gates {}", repo.config.gate_commands().join(", "))
                };
                checks.push(check("repo", true, format!("{}: {gates}", repo.name), None));
                let probe = repo.hall.root.join(".doctor");
                let writable =
                    std::fs::write(&probe, b"ok").is_ok() && std::fs::remove_file(&probe).is_ok();
                checks.push(check(
                    "journal",
                    writable,
                    paths::display(&repo.hall.root),
                    Some("check the permissions of the .git directory"),
                ));
                match repo.index() {
                    Ok(_) => checks.push(check("index", true, "in sync with the journal", None)),
                    Err(e) => checks.push(check("index", false, e.message, Some("hall reindex"))),
                }
                if repo.config.gates.is_empty() {
                    checks.push(check(
                        "gates",
                        false,
                        "no checks run before review",
                        Some("add gates to .hallmark.toml"),
                    ));
                }
                checks.extend(gate_timeout_check(&repo.config));
                checks.extend(assay_checkouts_check(&repo));
                checks.extend(skills_check(&repo));
                checks.extend(extensions_check(&repo));
                checks.extend(specs_check(&repo));
                let gh_status = crate::git_hooks::status(&repo);
                if gh_status.mode != "uninstalled" {
                    checks.push(check("git hooks", true, gh_status.detail, None));
                }
            } else {
                checks.push(check(
                    "repo",
                    false,
                    format!("{} doesn't use Hallmark", repo.name),
                    Some("hall init"),
                ));
            }
        }
    }
    // You type `hall`; hooks and the daemon use the absolute path.
    let on_path = crate::gh::which("hall").map(|p| crate::paths::normalize(&p));
    checks.push(check(
        "path",
        on_path.as_deref() == Some(exe.as_path()),
        match &on_path {
            Some(p) if p == &exe => "hall is on PATH".to_string(),
            Some(p) => format!(
                "`hall` on PATH is {}, not {}",
                paths::display(p),
                paths::display(&exe)
            ),
            None => format!(
                "{} isn't on PATH",
                paths::display(exe.parent().unwrap_or(&exe))
            ),
        },
        Some("hall setup"),
    ));
    let running = crate::daemon::state::instance_running();
    let paused = crate::daemon::state::load().and_then(|s| s.paused);
    checks.push(check(
        "daemon",
        running,
        match (&paused, running) {
            (Some(p), true) => format!("running, paused: {}", p.reason),
            (None, true) => "running".to_string(),
            (_, false) => "not running; reviews wait in the queue".to_string(),
        },
        Some("hall daemon start --at-login"),
    ));
    checks.extend(login_check());

    let factory = if a.factory || a.fresh_copy {
        Some(run_factory_audit(cwd, a.fresh_copy))
    } else {
        None
    };

    let healthy = checks.iter().all(|c| c.ok) && factory.as_ref().is_none_or(|f| f.ready);
    let mut next: Vec<String> = Vec::new();
    for fix in checks.iter().filter_map(|c| c.fix.as_ref()) {
        if !next.contains(fix) {
            next.push(fix.clone());
        }
    }
    if let Some(f) = &factory {
        for r in &f.rows {
            if let Some(fix) = &r.fix
                && !next.contains(fix)
            {
                next.push(fix.clone());
            }
        }
    }
    if crate::commands::update::available().is_some() {
        next.push("hall update".into());
    }
    Ok(Response::new(
        DoctorOut {
            healthy,
            checks,
            integrations: all,
            factory,
        },
        next,
    ))
}

/// Runs the OpenFactory-inspired 4-station, 9-row factory readiness audit.
fn run_factory_audit(cwd: &Path, run_fresh_copy: bool) -> FactoryAudit {
    let repo = Repo::discover(cwd).ok();
    let mut rows = Vec::new();

    let Some(repo) = repo else {
        rows.push(FactoryRow {
            station: "Build".into(),
            row: "instructions".into(),
            status: "fail".into(),
            detail: "not inside a git repository".into(),
            fix: Some("hall project new <name>".into()),
        });
        return FactoryAudit {
            ready: false,
            passed: 0,
            total: 1,
            rows,
        };
    };

    let root = &repo.main_root;

    // 1. Find / upkeep
    let has_upkeep = has_scheduled_workflow(root);
    rows.push(FactoryRow {
        station: "Find".into(),
        row: "upkeep".into(),
        status: if has_upkeep { "pass" } else { "warn" }.into(),
        detail: if has_upkeep {
            "scheduled workflow found under .github/workflows/".into()
        } else {
            "no scheduled upkeep workflow found".into()
        },
        fix: (!has_upkeep).then(|| "add a scheduled workflow under .github/workflows/".into()),
    });

    // 2. Find / tools (no plain-text secrets in agent or repo configs)
    let leaked = scan_plaintext_secrets(root);
    rows.push(FactoryRow {
        station: "Find".into(),
        row: "tools".into(),
        status: if leaked.is_empty() { "pass" } else { "fail" }.into(),
        detail: if leaked.is_empty() {
            "no plain-text API keys found in config files".into()
        } else {
            format!("possible plain-text secret in: {}", leaked.join(", "))
        },
        fix: (!leaked.is_empty())
            .then(|| "remove plain-text keys and use `hall engines key set <provider>`".into()),
    });

    // 3. Build / principles
    let has_review_notes = root.join(".hallmark/review.md").is_file()
        || root.join("SECURITY.md").is_file()
        || root.join("docs/DESIGN.md").is_file();
    rows.push(FactoryRow {
        station: "Build".into(),
        row: "principles".into(),
        status: if has_review_notes { "pass" } else { "fail" }.into(),
        detail: if has_review_notes {
            "project principles or .hallmark/review.md present".into()
        } else {
            "missing .hallmark/review.md, SECURITY.md, or docs/DESIGN.md".into()
        },
        fix: (!has_review_notes).then(|| "hall init".into()),
    });

    // 4. Build / instructions
    let has_instructions = ["CLAUDE.md", "AGENTS.md"]
        .iter()
        .any(|f| root.join(f).is_file());
    rows.push(FactoryRow {
        station: "Build".into(),
        row: "instructions".into(),
        status: if has_instructions { "pass" } else { "fail" }.into(),
        detail: if has_instructions {
            let found: Vec<&str> = ["CLAUDE.md", "AGENTS.md"]
                .into_iter()
                .filter(|f| root.join(f).is_file())
                .collect();
            format!("agent instructions present: {}", found.join(", "))
        } else {
            "neither CLAUDE.md nor AGENTS.md exists".into()
        },
        fix: (!has_instructions).then(|| "hall init".into()),
    });

    // 5. Build / safety
    let sandbox_on = repo.config.sandbox.mode != crate::config::SandboxMode::Off;
    let capture_on = repo.config.capture.mode != crate::config::CaptureMode::Off;
    let git_hooks = crate::git_hooks::status(&repo);
    let safety_ok = sandbox_on && capture_on;
    let safety_fix = match (sandbox_on, capture_on) {
        (true, true) => None,
        (false, true) => Some("hall config set sandbox.mode auto".into()),
        (true, false) => Some("hall config set capture.mode gate".into()),
        (false, false) => {
            Some("hall config set sandbox.mode auto && hall config set capture.mode gate".into())
        }
    };
    rows.push(FactoryRow {
        station: "Build".into(),
        row: "safety".into(),
        status: if safety_ok { "pass" } else { "fail" }.into(),
        detail: format!(
            "sandbox={:?}, capture={}, git_hooks={}",
            repo.config.sandbox.mode,
            repo.config.capture.mode.as_str(),
            git_hooks.mode
        ),
        fix: safety_fix,
    });

    // 6. Build / fresh-copy
    let (fc_status, fc_detail, fc_fix) = if repo.config.gates.is_empty() {
        (
            "fail",
            "no gates configured to verify a fresh checkout".to_string(),
            Some("add gates to .hallmark.toml".to_string()),
        )
    } else if run_fresh_copy {
        match verify_fresh_copy(&repo) {
            Ok(msg) => ("pass", msg, None),
            Err(err) => (
                "fail",
                format!("fresh checkout failed gates: {err}"),
                Some("fix failing gates on a clean checkout".to_string()),
            ),
        }
    } else {
        (
            "pass",
            format!(
                "{} gate(s) configured (pass --fresh-copy to run them in a clean worktree)",
                repo.config.gates.len()
            ),
            None,
        )
    };
    rows.push(FactoryRow {
        station: "Build".into(),
        row: "fresh-copy".into(),
        status: fc_status.into(),
        detail: fc_detail,
        fix: fc_fix,
    });

    // 7. Check / self-check
    let self_check_ok = !repo.config.gates.is_empty();
    rows.push(FactoryRow {
        station: "Check".into(),
        row: "self-check".into(),
        status: if self_check_ok { "pass" } else { "fail" }.into(),
        detail: if self_check_ok {
            format!("gates: {}", repo.config.gate_commands().join(" && "))
        } else {
            "no automated test/lint gates configured".into()
        },
        fix: (!self_check_ok).then(|| "add gates to .hallmark.toml".into()),
    });

    // 8. Check / second-review
    let rev = crate::engine::resolve_role(&repo.config, crate::config::Role::Reviewer);
    let bld = crate::engine::resolve_role(&repo.config, crate::config::Role::Builder);
    let cross_vendor = rev.engine != bld.engine;
    rows.push(FactoryRow {
        station: "Check".into(),
        row: "second-review".into(),
        status: "pass".into(),
        detail: format!(
            "independent reviewer {}:{} ({})",
            rev.engine,
            rev.model,
            if cross_vendor {
                format!("cross-vendor vs builder {}:{}", bld.engine, bld.model)
            } else {
                "same vendor as builder; set [roles.review] engine for cross-vendor review".into()
            }
        ),
        fix: None,
    });

    // 9. Ship / merge
    let merge_ok = !repo.config.ship.trim().is_empty();
    rows.push(FactoryRow {
        station: "Ship".into(),
        row: "merge".into(),
        status: if merge_ok { "pass" } else { "fail" }.into(),
        detail: format!(
            "merge.mode={}, require_ci={}, lit_paths={}",
            repo.config.merge.mode.as_str(),
            repo.config.merge.require_ci,
            repo.config.merge.lit.len()
        ),
        fix: (!merge_ok).then(|| "configure `ship` in .hallmark.toml".into()),
    });

    let total = rows.len();
    let passed = rows.iter().filter(|r| r.status == "pass").count();
    let ready = rows.iter().all(|r| r.status != "fail");
    FactoryAudit {
        ready,
        passed,
        total,
        rows,
    }
}

fn has_scheduled_workflow(root: &Path) -> bool {
    let dir = root.join(".github").join("workflows");
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    for e in rd.flatten() {
        if let Ok(body) = fs::read_to_string(e.path())
            && body.contains("schedule:")
        {
            return true;
        }
    }
    false
}

/// Scans repo config files for common plain-text API key patterns.
pub(crate) fn scan_plaintext_secrets(root: &Path) -> Vec<String> {
    let candidates = [
        ".hallmark.toml",
        ".mcp.json",
        ".agents/hooks.json",
        ".agents/mcp.json",
        ".claude/settings.json",
        ".claude/settings.local.json",
    ];
    let prefixes = [
        "sk-ant-",
        "sk-proj-",
        "sk-or-v1-",
        "AIzaSy",
        "xai-",
        "gsk_",
        "ghp_",
        "github_pat_",
    ];
    let mut hits = Vec::new();
    for rel in candidates {
        let p = root.join(rel);
        let Ok(body) = fs::read_to_string(&p) else {
            continue;
        };
        if prefixes.iter().any(|pref| body.contains(pref)) {
            hits.push(rel.to_string());
        }
    }
    hits
}

fn verify_fresh_copy(repo: &Repo) -> std::result::Result<String, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let suffix = format!("{}-{}-{seq}", repo.name, std::process::id());
    let tmp = std::env::temp_dir().join(format!("hallmark-fresh-copy-{suffix}"));
    let log_path = std::env::temp_dir().join(format!("hallmark-fresh-copy-{suffix}.log"));
    let _ = fs::remove_dir_all(&tmp);
    let tmp_s = paths::display(&tmp);
    git::run(
        &repo.main_root,
        &["worktree", "add", "--detach", &tmp_s, "HEAD"],
    )
    .map_err(|e| e.message)?;

    let result = match fs::File::create(&log_path) {
        Ok(log) => {
            let mut res = Ok(format!(
                "all {} gate(s) passed in clean checkout",
                repo.config.gates.len()
            ));
            for gate in &repo.config.gates {
                let timeout = repo.config.gate_timeout_secs(gate);
                match crate::assayer::checks::run_gate(gate.cmd(), &tmp, &log, timeout) {
                    Ok((0, _)) => {}
                    Ok((code, _)) if code == crate::assayer::checks::TIMEOUT_EXIT => {
                        res = Err(format!("`{}` timed out after {timeout}s", gate.cmd()));
                        break;
                    }
                    Ok((code, _)) => {
                        res = Err(format!("`{}` exited with {code}", gate.cmd()));
                        break;
                    }
                    Err(e) => {
                        res = Err(format!("`{}` failed to run: {e}", gate.cmd()));
                        break;
                    }
                }
            }
            res
        }
        Err(e) => Err(format!("could not create gate log: {e}")),
    };
    let _ = git::run(&repo.main_root, &["worktree", "remove", "--force", &tmp_s]);
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_file(&log_path);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn doctor_engine_text_includes_condition_and_fix_once_per_engine() {
        let config =
            Config::parse("[engines.custom.mine]\ncommand = 'missing-adapter-for-test'").unwrap();
        let row = engine_check(
            &config,
            &crate::runner::routing::EngineProbe::Cli("mine".into()),
            crate::runner::routing::EngineStatus {
                until: Some("2099-01-01T00:00:00Z".parse().unwrap()),
                ..Default::default()
            },
        );
        let text = DoctorOut {
            healthy: false,
            checks: vec![row],
            integrations: Vec::new(),
            factory: None,
        }
        .render();
        assert_eq!(text.matches("✗ mine:").count(), 1);
        assert!(text.contains("rate-limited until 2099-01-01"));
        assert!(text.contains("engines.custom.mine.command"));
    }

    #[test]
    fn doctor_says_why_an_engine_rests() {
        let row = engine_check(
            &Config::default(),
            &crate::runner::routing::EngineProbe::Cli("claude".into()),
            crate::runner::routing::EngineStatus {
                backoff: Some((
                    "2099-01-01T00:00:00Z".parse().unwrap(),
                    "permission denied".into(),
                )),
                ..Default::default()
            },
        );
        assert!(!row.ok);
        let said = "Resting until 2099-01-01T00:00:00Z after it failed: permission denied.";
        assert!(row.detail.contains(said), "{}", row.detail);
        assert!(!row.detail.contains("limit"), "{}", row.detail);
    }

    #[test]
    fn a_review_timeout_raised_for_slow_gates_is_flagged() {
        let c = Config::parse("gates = ['make']\n[budget.review]\ntimeout = '60m'\n").unwrap();
        let k = gate_timeout_check(&c).unwrap();
        assert!(!k.ok);
        assert_eq!(k.fix.as_deref(), Some("hall config set gates_timeout 60m"));
        let c = Config::parse(
            "gates = ['make']\ngates_timeout = '60m'\n[budget.review]\ntimeout = '60m'\n",
        )
        .unwrap();
        assert!(gate_timeout_check(&c).is_none());
        assert!(gate_timeout_check(&Config::parse("gates = ['make']\n").unwrap()).is_none());
        let none = |t: &str| gate_timeout_check(&Config::parse(t).unwrap()).is_none();
        assert!(none("gates = ['make']\ngates_timeout = '10m'\n"));
        assert!(none(
            "gates = [{ cmd = 'x', timeout = '60m' }]\n[budget.review]\ntimeout = '60m'\n"
        ));
        assert!(none(
            "gates = ['make']\ngates_timeout = '0s'\n[budget.review]\ntimeout = '60m'\n"
        ));
    }

    #[test]
    fn assay_checkouts_outside_assay_dir_are_listed_with_their_removal() {
        let base = std::path::PathBuf::from("/code");
        let dir = base.join(".worktrees").join("app");
        let wt = |p: &std::path::Path, branch: Option<&str>| git::Worktree {
            path: p.to_path_buf(),
            branch: branch.map(String::from),
            head: None,
        };
        let worktrees = [
            wt(&base.join("app"), Some("main")),
            wt(&base.join("app-assay"), None),
            wt(&base.join("app-assay-2"), None),
            wt(&base.join("app-review-H-0001"), None),
            wt(&dir.join("app-assay"), None),
            wt(&base.join("app-H-0002"), Some("hm/H-0002-retry")),
            wt(&base.join("app-review-notes"), Some("notes")),
            wt(&base.join("app-assay-x"), None),
            wt(&base.join("other-assay"), None),
        ];
        let k = left_outside(&worktrees, &dir, "app").unwrap();
        assert!(!k.ok);
        assert!(k.detail.starts_with("3 outside assay_dir"), "{}", k.detail);
        for name in ["app-assay", "app-assay-2", "app-review-H-0001"] {
            assert!(
                k.detail.contains(&paths::display(&base.join(name))),
                "{name}: {}",
                k.detail
            );
        }
        let fix = k.fix.unwrap();
        assert_eq!(
            fix.matches("git worktree remove --force ").count(),
            3,
            "{fix}"
        );
        assert!(left_outside(&worktrees[4..], &dir, "app").is_none());
    }

    #[test]
    fn assay_checkout_names() {
        use crate::assayer::is_checkout_name;
        for yes in [
            "app-assay",
            "app-assay-2",
            "app-assay-12",
            "app-assay-base",
            "app-review-H-0001",
        ] {
            assert!(is_checkout_name("app", yes), "{yes}");
        }
        for no in [
            "app",
            "app-assay-",
            "app-assay-x",
            "app-assay-base-2",
            "app-review-",
            "app-H-0001",
            "other-assay",
        ] {
            assert!(!is_checkout_name("app", no), "{no}");
        }
    }
}
