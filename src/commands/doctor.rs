//! `hall doctor`: each failed check names the command that fixes it.

use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use crate::error::Result;
use crate::output::{Render, Response};
use crate::repo::{Repo, user_dir};
use crate::{gh, git, paths};

#[derive(Debug, Serialize, JsonSchema)]
pub struct DoctorOut {
    /// True when every check passed.
    pub healthy: bool,
    pub checks: Vec<Check>,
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

fn claude_version(claude: &str) -> Option<String> {
    let out = crate::process::command(claude)
        .arg("--version")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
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

pub fn doctor(cwd: &Path) -> Result<Response> {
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
    let claude = crate::config::Tool::Claude.command();
    let claude_ok = match claude_version(&claude) {
        Some(v) => {
            checks.push(check("claude", true, v, None));
            true
        }
        None => {
            checks.push(check(
                "claude",
                false,
                "Claude Code not found",
                Some(
                    "install Claude Code, or `hall config set --user tools.claude /path/to/claude`",
                ),
            ));
            false
        }
    };

    let plugin_dir = user_dir()
        .join("claude-plugin")
        .join("plugins")
        .join("hallmark");
    let hooks = plugin_dir.join("hooks").join("hooks.json");
    let installed = claude_ok
        && crate::process::command(&claude)
            .args(["plugin", "list", "--json"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("hallmark@hallmark"))
            .unwrap_or(false);
    checks.push(check(
        "plugin",
        installed,
        if installed {
            "hallmark (user)".to_string()
        } else {
            "not installed".to_string()
        },
        Some("hall setup claude"),
    ));
    let exe = std::env::current_exe().map(|p| paths::normalize(&p)).ok();
    let hooks_ok = match (std::fs::read_to_string(&hooks), &exe) {
        (Ok(h), Some(e)) => h == crate::plugin::hooks_json(e),
        _ => false,
    };
    checks.push(check(
        "hooks",
        hooks_ok,
        if hooks_ok {
            "SessionStart UserPromptSubmit PreToolUse PostToolUse Stop Notification → this hall"
                .to_string()
        } else if hooks.is_file() {
            "installed, but they call a different hall binary".to_string()
        } else {
            "not installed".to_string()
        },
        Some("hall setup claude"),
    ));

    match Repo::discover(cwd) {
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
    let exe = crate::paths::normalize(&std::env::current_exe()?);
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

    let healthy = checks.iter().all(|c| c.ok);
    let mut next: Vec<String> = checks.iter().filter_map(|c| c.fix.clone()).collect();
    if crate::commands::update::available().is_some() {
        next.push("hall update".into());
    }
    Ok(Response::new(DoctorOut { healthy, checks }, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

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
