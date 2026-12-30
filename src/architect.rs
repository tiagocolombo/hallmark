//! The Architect (ADR 0100): picks a new project's stack from its brief, and
//! checks the Builder's scaffolded foundation before it is proposed (ADR 0080).
//!
//! A step of the Builder's worker, before its first run on the foundation of
//! a brief's plan and on no other item. The run is read-only: Hallmark writes
//! the design note to [`NOTE`] and commits it on the item's branch, and saves
//! the stack's package registries under the item's journal directory so the
//! foundation Builder run can reach them in the sandbox. That commit is the
//! mark that the step is done.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::{Config, FILE_NAME as CONFIG_FILE, Role};
use crate::error::{ErrorCode, HallError, Result};
use crate::event::{Body, Event};
use crate::git;
use crate::item::{Item, ItemId};
use crate::lease;
use crate::repo::Repo;
use crate::runner::{self, Failure, Metered};
use crate::worker::{Progress, WorkerCtx};

/// The run role and the actor of its events. It runs under the Front Desk's
/// budget and model (`[budget.intake]`), as the Product Manager does.
pub const ACTOR: &str = "architect";

/// The design note, on the foundation's branch.
pub const NOTE: &str = "docs/stack.md";

/// The temporary subdirectory the foundation Builder scaffolds into before
/// moving the generated project up to the repository root (spike S1).
pub const SCAFFOLD_DIR: &str = "_scaffold";

/// Persisted Architect choice under `items/<id>/architect.json`, so the
/// foundation Builder run gets the registries before `.hallmark.toml` is on
/// the base.
const CHOICE_FILE: &str = "architect.json";

/// The `allow_read` the foundation Builder's last run had, under
/// `items/<id>/`: its own `hall propose-ready` can't read the main checkout.
const ALLOW_READ_FILE: &str = "allow_read.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Choice {
    registries: Vec<String>,
    /// Kept so that an interrupted note commit is redone without another run.
    #[serde(default)]
    stack: String,
    #[serde(default)]
    note: String,
}

/// Writes `path` whole or not at all.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Whether the item with these events is a new project's foundation: the
/// decision that made it says so, and only a brief's plan has one.
pub fn designs(repo: &Repo, events: &[Event]) -> Result<bool> {
    let made_by = events.iter().find_map(|e| match &e.body {
        Body::Created { backlog, .. } => backlog.as_ref()?.plan,
        _ => None,
    });
    let Some(step) = made_by else {
        return Ok(false);
    };
    match crate::plans::load(&repo.hall, step.plan) {
        Ok(p) => Ok(p
            .decisions
            .iter()
            .any(|d| d.n == step.decision && d.foundation)),
        Err(e) if e.code == ErrorCode::PlanNotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Whether the note was ever committed on the branch in `wt`, even if a
/// later commit moved it.
pub fn noted(wt: &Path) -> Result<bool> {
    let args = ["log", "-1", "--format=%H", "HEAD", "--", NOTE];
    Ok(!git::run(wt, &args)?.is_empty())
}

/// Whether the branch in `wt` has no commit of its own yet: a foundation
/// with code on it has its stack already, and the brief mustn't pick another.
pub fn unbuilt(wt: &Path, base: &str) -> Result<bool> {
    let range = format!("{base}..HEAD");
    Ok(git::run(wt, &["rev-list", "--count", &range])? == "0")
}

/// Validates a bare package registry hostname (no scheme, path, port or
/// wildcard), returning it normalized to lowercase.
pub fn valid_domain(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    let (_, tld) = s.rsplit_once('.')?;
    if s.len() > 253 || tld.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    for label in s.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
    }
    Some(s)
}

/// The package registry hostnames the Architect chose for `id`, if recorded.
fn choice(repo: &Repo, id: ItemId) -> Option<Choice> {
    let path = repo.hall.item_dir(id).join(CHOICE_FILE);
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

pub fn registries(repo: &Repo, id: ItemId) -> Vec<String> {
    let Some(choice) = choice(repo, id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for r in &choice.registries {
        if let Some(host) = valid_domain(r)
            && !out.contains(&host)
        {
            out.push(host);
        }
    }
    out
}

/// Records the `allow_read` a foundation Builder run starts with.
pub fn save_allow_read(repo: &Repo, id: ItemId, list: &[String]) -> Result<()> {
    let path = repo.hall.item_dir(id).join(ALLOW_READ_FILE);
    std::fs::write(path, serde_json::to_string_pretty(list)?)?;
    Ok(())
}

/// The main checkout's current list when this caller can read it, else the
/// one [`save_allow_read`] recorded for the Builder's run.
fn run_allow_read(repo: &Repo, id: ItemId) -> Vec<String> {
    if runner::config_trusted(repo) {
        return repo.config.sandbox.allow_read.clone();
    }
    let path = repo.hall.item_dir(id).join(ALLOW_READ_FILE);
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| crate::builder::sandbox(repo).allow_read)
}

/// The commands a foundation run may use besides the Builder's own: moves out
/// of [`SCAFFOLD_DIR`], and the generator, package manager and test commands
/// of the stack's registries. Never bare `Bash` (ADR 0109).
pub fn commands(registries: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![
        format!("Bash(mkdir {SCAFFOLD_DIR})"),
        format!("Bash(mv {SCAFFOLD_DIR}/*)"),
        format!("Bash(rm -r {SCAFFOLD_DIR})"),
        format!("Bash(rm -rf {SCAFFOLD_DIR})"),
        format!("Bash(rmdir {SCAFFOLD_DIR})"),
    ];
    for registry in registries {
        let cmds: &[&str] = match registry.as_str() {
            "registry.npmjs.org" => &[
                "npm create",
                "npm init",
                "npm install",
                "npm ci",
                "npm test",
                "npm run",
                "npx sv create",
            ],
            "crates.io" | "index.crates.io" | "static.crates.io" => &[
                "cargo new",
                "cargo init",
                "cargo add",
                "cargo build",
                "cargo test",
                "cargo fmt",
                "cargo clippy",
            ],
            "pypi.org" | "files.pythonhosted.org" => &[
                "python3 -m venv",
                "python3 -m unittest",
                "python3 -m pytest",
                "uv init",
                "uv add",
                "uv sync",
                "uv run pytest",
            ],
            "proxy.golang.org" | "sum.golang.org" => &[
                "go mod", "go get", "go build", "go test", "go vet", "go fmt",
            ],
            "repo.maven.apache.org"
            | "repo1.maven.org"
            | "services.gradle.org"
            | "plugins.gradle.org" => &[
                "gradle init",
                "gradle build",
                "gradle test",
                "./gradlew build",
                "./gradlew test",
                "mvn archetype:generate",
                "mvn test",
                "mvn verify",
            ],
            "api.nuget.org" => &[
                "dotnet new",
                "dotnet add",
                "dotnet restore",
                "dotnet build",
                "dotnet test",
                "dotnet format",
            ],
            _ => &[],
        };
        for cmd in cmds {
            let rule = format!("Bash({cmd}:*)");
            if !out.contains(&rule) {
                out.push(rule);
            }
        }
    }
    out
}

/// Runs the Architect once and commits its note. The Builder starts on the
/// next tick, with a lease of its own.
pub fn work(
    ctx: &WorkerCtx,
    item: &Item,
    held: &lease::Lease,
    events: &[Event],
) -> Result<Progress> {
    let repo = ctx.repo;
    let id = item.id;
    let wt = Path::new(&item.worktree);
    // A choice saved by a run whose note never got committed.
    if let Some(c) = saved(repo, id) {
        return commit_choice(repo, id, wt, &c);
    }
    let prompt = prompt(repo, item, events);
    let mut req = runner::request(repo, Role::Intake, Some(ACTOR), prompt, wt)?;
    req.role = ACTOR.into();
    for (k, v) in req.env.iter_mut() {
        if k == "HALL_ACTOR" {
            *v = ACTOR.into();
        }
    }
    req.json_schema = Some(crate::plugin::file("schemas/architect.json").into());
    req.allowed_tools = ["Read", "Grep", "Glob", "StructuredOutput"]
        .map(String::from)
        .to_vec();
    let watch = lease::Watch::new(&repo.hall, held);
    req.lease = Some(watch.clone());
    let run = runner::run_metered(repo, ctx.runner, Some(id), &req)?;
    let taken = || {
        Ok(Progress::worked(format!(
            "{id}: a session took it over, so the Architect stopped"
        )))
    };
    let outcome = match run {
        Metered::Done(o) => o,
        Metered::Blocked(stop) => return Ok(stop.progress()),
        Metered::Resting(_) => return Ok(Progress::Idle),
        Metered::Failed {
            failure: Failure::RateLimited { until },
            ..
        } => {
            return Ok(Progress::Pause {
                reason: "Claude's plan limit".into(),
                until,
            });
        }
        Metered::Failed {
            failure: Failure::TakenOver,
            ..
        } => return taken(),
        // `run_metered` recorded it, and held the item on the second.
        Metered::Failed { failure, held, .. } => {
            return Ok(Progress::worked(format!(
                "{id} architect run failed{}: {}",
                if held { " (held)" } else { "" },
                failure.describe()
            )));
        }
    };
    // The worktree is the session's now: write nothing there.
    if watch.lost() {
        return taken();
    }
    let text = |key: &str| {
        outcome
            .structured()
            .and_then(|v| v[key].as_str())
            .unwrap_or_default()
            .trim()
    };
    // One line, whatever the model wrote: it is the note's heading.
    let stack = text("stack")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let note = text("note");
    if stack.is_empty() || note.is_empty() {
        let reason = "the architect returned no stack or no design note".into();
        return runner::failed(repo, id, ACTOR, reason);
    }
    let registries = match parse_registries(outcome.structured()) {
        Ok(r) => r,
        Err(reason) => return runner::failed(repo, id, ACTOR, reason),
    };
    let choice = Choice {
        registries,
        stack,
        note: note.to_string(),
    };
    // Saved before the commit that marks the step done, so it is never lost.
    write_atomic(
        &repo.hall.item_dir(id).join(CHOICE_FILE),
        &serde_json::to_string_pretty(&choice)?,
    )?;
    commit_choice(repo, id, wt, &choice)
}

/// Whether the note in `wt` is the one the choice saved for `id` would write.
pub fn own_note(repo: &Repo, id: ItemId, wt: &Path) -> bool {
    saved(repo, id).is_some_and(|c| {
        std::fs::read_to_string(wt.join(NOTE))
            .is_ok_and(|text| text == note_text(&c.stack, &c.note))
    })
}

fn note_text(stack: &str, note: &str) -> String {
    format!("# Stack: {stack}\n\n{note}\n")
}

fn saved(repo: &Repo, id: ItemId) -> Option<Choice> {
    choice(repo, id).filter(|c| !c.stack.is_empty() && !c.note.is_empty())
}

fn commit_choice(repo: &Repo, id: ItemId, wt: &Path, c: &Choice) -> Result<Progress> {
    match commit(wt, &c.stack, &c.note) {
        Ok(()) => Ok(Progress::worked(format!(
            "{id}: the Architect picked {}; its note is in {NOTE}",
            c.stack
        ))),
        Err(e) => {
            let reason = format!("the design note could not be committed: {}", e.message);
            runner::failed(repo, id, ACTOR, reason)
        }
    }
}

fn parse_registries(
    structured: Option<&serde_json::Value>,
) -> std::result::Result<Vec<String>, String> {
    let Some(arr) = structured.and_then(|v| v["registries"].as_array()) else {
        return Err("the architect returned no registries list".into());
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(raw) = item.as_str() else {
            return Err("the architect returned a non-string registry entry".into());
        };
        let Some(host) = valid_domain(raw) else {
            return Err(format!(
                "the architect returned an invalid registry hostname `{}`",
                raw.trim()
            ));
        };
        if !out.contains(&host) {
            out.push(host);
        }
    }
    Ok(out)
}

/// Verifies that a new project's foundation item is ready to be proposed:
/// clean committed tree, no leftover `_scaffold` directory, pre-existing
/// files kept, project files at the repository root, committed
/// `.hallmark.toml` with `gates` and `[sandbox] domains`, at least one
/// committed test, and every committed gate passing (ADR 0080).
///
/// The gates are commands nobody has reviewed, so they run only when
/// `confined`: this process is already inside the Builder's sandbox (ADR
/// 0109). Returns the commit that was checked.
pub fn check_foundation(repo: &Repo, item: &Item, confined: bool) -> Result<String> {
    let wt = Path::new(&item.worktree);
    let hint = || crate::commands::propose_ready_hint(item);
    if !wt.is_dir() {
        return Err(HallError::new(
            ErrorCode::WrongState,
            format!("{}'s worktree {} is missing", item.id, item.worktree),
        )
        .next([format!("hall drop {} --reason \"worktree gone\"", item.id)]));
    }
    let head = git::head(wt)?;
    let dirty = git::changed(wt, true)?;
    if !dirty.is_empty() {
        return Err(HallError::new(
            ErrorCode::DirtyWorktree,
            format!(
                "{} has uncommitted changes ({}); commit the scaffold, tests and {CONFIG_FILE} \
                 before proposing",
                item.id,
                dirty.join(", ")
            ),
        )
        .next(["git add -A && git commit -m \"<message>\"".into(), hint()]));
    }

    let head_files = ls_tree_files(wt, "HEAD")?;
    let scaffold_prefix = format!("{SCAFFOLD_DIR}/");
    let leftover_in_head = head_files
        .iter()
        .any(|f| f == SCAFFOLD_DIR || f.starts_with(&scaffold_prefix));
    if wt.join(SCAFFOLD_DIR).symlink_metadata().is_ok() || leftover_in_head {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} still has the temporary `{SCAFFOLD_DIR}` directory; move its files to the \
                 repository root, remove `{SCAFFOLD_DIR}`, and commit before proposing",
                item.id
            ),
        )
        .next([hint()]));
    }

    let base = git::merge_base(wt, &item.base, "HEAD");
    let base_files = ls_tree_files(wt, base.as_deref().unwrap_or(&item.base))?;
    let head_set: HashSet<&str> = head_files.iter().map(String::as_str).collect();
    let mut missing: Vec<&str> = base_files
        .iter()
        .map(String::as_str)
        .filter(|f| !head_set.contains(f))
        .collect();
    if noted(wt)? && !head_set.contains(NOTE) {
        missing.push(NOTE);
    }
    if !missing.is_empty() {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} removed pre-existing files ({}); restore and keep the files already in the \
                 repository before proposing",
                item.id,
                missing.join(", ")
            ),
        )
        .next([hint()]));
    }

    let base_set: HashSet<&str> = base_files.iter().map(String::as_str).collect();
    let added: Vec<&str> = head_files
        .iter()
        .map(String::as_str)
        .filter(|f| !base_set.contains(f) && *f != NOTE)
        .collect();
    let no_root = || {
        HallError::new(
            ErrorCode::Usage,
            format!(
                "{} has no scaffolded project at the repository root; move the generated \
                 project up to the root and commit before proposing",
                item.id
            ),
        )
        .next([hint()])
    };
    if added.is_empty() {
        return Err(no_root());
    }

    let cfg_text = git::run(wt, &["show", &format!("HEAD:{CONFIG_FILE}")]).map_err(|_| {
        HallError::new(
            ErrorCode::Usage,
            format!(
                "{} has no committed {CONFIG_FILE}; set `gates` and `[sandbox] domains` and \
                 commit it before proposing",
                item.id
            ),
        )
        .next([hint()])
    })?;
    let cfg = Config::parse(&cfg_text)?;
    if !cfg.gates.iter().any(|g| !g.cmd().trim().is_empty()) {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} has no `gates` set in the committed {CONFIG_FILE}; add the project's test and \
                 check commands and commit it before proposing",
                item.id
            ),
        )
        .next([hint()]));
    }
    let stack = choice(repo, item.id);
    let no_registries = stack.as_ref().is_some_and(|c| c.registries.is_empty());
    let domains_set = toml::from_str::<toml::Table>(&cfg_text)?
        .get("sandbox")
        .and_then(|s| s.get("domains"))
        .is_some();
    if !domains_set || (cfg.sandbox.domains.is_empty() && !no_registries) {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} has no package registries in `[sandbox] domains` in the committed \
                 {CONFIG_FILE}; add the stack's registry hostnames and commit it before proposing",
                item.id
            ),
        )
        .next([hint()]));
    }
    for d in &cfg.sandbox.domains {
        if valid_domain(d).is_none() {
            return Err(HallError::new(
                ErrorCode::Usage,
                format!(
                    "{} has an invalid registry hostname `{d}` in `[sandbox] domains` in the \
                     committed {CONFIG_FILE}; use bare hostnames such as `registry.npmjs.org`",
                    item.id
                ),
            )
            .next([hint()]));
        }
    }

    if let Some(stack) = stack {
        for registry in stack.registries {
            if !cfg
                .sandbox
                .domains
                .iter()
                .any(|d| d.trim().eq_ignore_ascii_case(&registry))
            {
                return Err(HallError::new(
                    ErrorCode::Usage,
                    format!("include `{registry}` in the committed `[sandbox] domains`"),
                )
                .next([hint()]));
            }
        }
    }

    // Ignore metadata, docs and ancillary root files when checking for a
    // generator's wrapper directory.
    let mut project = added.iter().filter(|f| !is_ancillary(f));
    let Some(first) = project.next() else {
        return Err(no_root());
    };
    if let Some((dir, _)) = first.split_once('/')
        && project.all(|f| f.split_once('/').is_some_and(|(d, _)| d == dir))
    {
        return Err(no_root());
    }

    // A list in the file replaces the default: one without the toolchain
    // folders this run had would break every later run.
    let dropped: Vec<String> = run_allow_read(repo, item.id)
        .into_iter()
        .filter(|p| !cfg.sandbox.allow_read.contains(p))
        .collect();
    if !dropped.is_empty() {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} drops `{}` from `[sandbox] allow_read` in the committed {CONFIG_FILE}; keep \
                 every entry this run had, so later runs can use the toolchains",
                item.id,
                dropped.join("`, `")
            ),
        )
        .next([hint()]));
    }

    if !cfg.sandbox.domains.is_empty() && !cfg.sandbox.private_caches {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} doesn't set `[sandbox] private_caches = true` in the committed \
                 {CONFIG_FILE}; later runs need it to install packages without writing to your \
                 own caches",
                item.id
            ),
        )
        .next([hint()]));
    }

    if !has_committed_test(wt, &added)? {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "{} has no committed test yet; add at least one passing test and commit it before \
                 proposing",
                item.id
            ),
        )
        .next([hint()]));
    }

    let moved = || {
        HallError::new(
            ErrorCode::WrongState,
            format!(
                "{}'s commit changed during its checks; propose again",
                item.id
            ),
        )
        .next([hint()])
    };
    if git::head(wt)? != head {
        return Err(moved());
    }
    if !confined {
        return Ok(head);
    }
    let mut tested = false;
    for (cmd, timeout) in foundation_gates(repo, &cfg) {
        let run = crate::fixer::run_command(cmd, wt, timeout, &[("HALL_NO_HOOKS", "1")]);
        if let Some(why) = run.failure() {
            return Err(HallError::new(
                ErrorCode::ChecksFailed,
                format!(
                    "{} foundation gate `{cmd}` {why}; make sure every gate and at least one test \
                     pass before proposing",
                    item.id
                ),
            )
            .next([cmd.to_string(), hint()]));
        }
        tested |= shows_passing_test(&run.stdout) || shows_passing_test(&run.stderr);
    }
    if git::head(wt)? != head {
        return Err(moved());
    }
    if !tested {
        return Err(HallError::new(
            ErrorCode::ChecksFailed,
            format!(
                "no foundation gate of {} reported a passing test; make the test gate run at \
                 least one and print how many passed",
                item.id
            ),
        )
        .next([hint()]));
    }
    Ok(head)
}

/// Whether `output` is a test runner's report of at least one passing test:
/// TAP, `go test`, Gradle's test logging, or a count such as `3 passed`. A
/// count of tests run doesn't include the skipped and pending ones.
fn shows_passing_test(output: &str) -> bool {
    let lines: Vec<String> = output
        .lines()
        .map(|l| strip_ansi(l).to_ascii_lowercase())
        .collect();
    // Python's unittest says `OK (skipped=1)` on a line of its own.
    let unittest_skipped: u64 = lines
        .iter()
        .filter(|l| l.starts_with("ok ("))
        .filter_map(|l| l.split_once("skipped=")?.1.split([',', ')']).next())
        .filter_map(|n| n.parse::<u64>().ok())
        .sum();
    lines.iter().any(|line| {
        // Gradle: `AppTest > smoke() PASSED`.
        if line.contains(" > ") && line.trim_end().ends_with(" passed") {
            return true;
        }
        // `go test`: `ok  <package>  0.2s`; no tests gives `?` or says so.
        let go = line.starts_with("ok ")
            && !line.contains("[no tests")
            && line
                .split_whitespace()
                .skip(2)
                .any(|w| w == "(cached)" || w.strip_suffix('s').is_some_and(is_decimal));
        // TAP: `ok 1 - name`, unless it was skipped, or `# pass 1`.
        let tap = line
            .strip_prefix("ok ")
            .and_then(|r| r.split_whitespace().next())
            .is_some_and(positive)
            && !line.contains("# skip")
            && !line.contains("# todo");
        let tap_pass = line
            .trim_start()
            .strip_prefix("# pass")
            .and_then(|r| r.strip_prefix(char::is_whitespace))
            .and_then(|r| r.split_whitespace().next())
            .is_some_and(positive);
        // A line that starts with the label: Node's `ℹ pass 1`, `Passed 1` or
        // `Passed 1, Failed 0`.
        let summary = line.trim_start();
        let summary = summary.strip_prefix('ℹ').unwrap_or(summary).trim_start();
        let pass_count = summary
            .strip_prefix("passed")
            .or_else(|| summary.strip_prefix("pass"))
            .and_then(|r| r.strip_prefix(char::is_whitespace))
            .and_then(|r| r.split(',').next())
            .is_some_and(|n| positive(n.trim()));
        if go || tap || tap_pass || pass_count || line.starts_with("--- pass:") {
            return true;
        }
        let words: Vec<&str> = line
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let has = |w: &str| words.contains(&w);
        let skipped = skipped(line, &words);
        let more = |n: &str, than: u64| n.parse::<u64>().is_ok_and(|n| n > than);
        // Bun reports attempts across files. Only unittest's timed count
        // implies passes after subtracting its separate skipped count.
        if let ["ran", n, "test" | "tests", "in", ..] = words.as_slice() {
            return more(n, unittest_skipped);
        }
        words.windows(2).any(|w| {
            let (a, b) = (w[0], w[1]);
            // In multi-status summaries, look for a colon. In `0 passed, 1
            // skipped`, the 1 belongs to skipped, even after tokenization.
            let counted = match (a, b) {
                ("passed", n) if line.contains("passed:") => positive(n),
                ("pass", n) if line.contains("pass:") => positive(n),
                (n, "passed") if !line.contains("passed:") => positive(n),
                (n, "pass") if !line.contains("pass:") => positive(n),
                (n, "passing") => positive(n),
                _ => false,
            };
            // Runners that say how many ran, and fail when one fails.
            let ran = more(a, skipped)
                && match b {
                    "example" | "examples" => has("failures"),
                    "runs" => has("assertions"),
                    "test" | "tests" => has("failures") || has("ok") || has("passed"),
                    _ => false,
                };
            let ran_after = more(b, skipped)
                && match a {
                    "executed" => has("test") || has("tests"),
                    "run" => has("failures"),
                    _ => false,
                };
            counted || ran || ran_after
        }) || line.contains("all tests passed!") && line.contains('+')
    })
}

/// How many tests a summary line says were not run: `1 pending`, `1 skips`,
/// `Skipped: 1`.
fn skipped(line: &str, words: &[&str]) -> u64 {
    ["skipped", "skips", "pending", "ignored"]
        .iter()
        .filter_map(|label| {
            let at = words.iter().position(|w| w == label)?;
            // `Skipped: 1` has its count after the label.
            let count = if line.contains(&format!("{label}:")) {
                words.get(at + 1)
            } else if at >= 2 && matches!(words[at - 1], "test" | "tests") {
                words.get(at - 2)
            } else {
                at.checked_sub(1).and_then(|i| words.get(i))
            };
            count?.parse::<u64>().ok()
        })
        .sum()
}

fn positive(word: &str) -> bool {
    word.parse::<u64>().is_ok_and(|n| n > 0)
}

fn is_decimal(s: &str) -> bool {
    s.contains('.') && s.parse::<f64>().is_ok()
}

fn strip_ansi(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next() == Some('[') {
            chars.by_ref().find(char::is_ascii_alphabetic);
        }
    }
    out
}

fn foundation_gates<'a>(repo: &Repo, cfg: &'a Config) -> impl Iterator<Item = (&'a str, u64)> {
    // Neither a gate's own timeout nor the branch default may disable the limit.
    let timeout = runner::config_trusted(repo)
        .then(|| crate::config::parse_duration(&repo.config.gates_timeout))
        .flatten()
        .filter(|secs| *secs > 0)
        .unwrap_or(1200) as u64;
    cfg.gates.iter().filter_map(move |gate| {
        let cmd = gate.cmd().trim();
        (!cmd.is_empty()).then_some((cmd, timeout))
    })
}

fn ls_tree_files(wt: &Path, rev: &str) -> Result<Vec<String>> {
    let out = git::run(wt, &["ls-tree", "-r", "--name-only", "-z", rev])?;
    Ok(out
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}

fn is_ancillary(path: &str) -> bool {
    if path.starts_with('.') || path.starts_with("docs/") {
        return true;
    }
    if path.contains('/') {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or(&lower);
    matches!(
        stem,
        "readme"
            | "license"
            | "licence"
            | "copying"
            | "notice"
            | "changelog"
            | "contributing"
            | "authors"
            | "code_of_conduct"
            | "security"
    ) || stem.starts_with("license-")
        || stem.starts_with("license_")
        || stem.starts_with("licence-")
        || stem.starts_with("licence_")
}

fn is_test_dir(dir: &str) -> bool {
    let d = dir.to_ascii_lowercase();
    matches!(
        d.as_str(),
        "test" | "tests" | "__tests__" | "spec" | "specs"
    ) || d.ends_with(".tests")
        || d.ends_with(".test")
}

fn is_test_path(path: &str) -> bool {
    let mut parts = path.split('/');
    let file = parts.next_back().unwrap_or("");
    if parts.any(is_test_dir) {
        return true;
    }
    if file.split(['.', '_', '-']).any(|tok| {
        let t = tok.to_ascii_lowercase();
        matches!(t.as_str(), "test" | "tests" | "spec" | "specs")
    }) {
        return true;
    }
    let stem = file.split('.').next().unwrap_or("");
    for suf in ["Test", "Tests", "Spec", "Specs"] {
        if stem.ends_with(suf) {
            return true;
        }
    }
    false
}

fn has_committed_test(wt: &Path, added: &[&str]) -> Result<bool> {
    for path in added {
        if is_test_path(path) {
            let content = git::run(wt, &["show", &format!("HEAD:{path}")])?;
            if !content.trim().is_empty() {
                return Ok(true);
            }
        }
    }
    for path in added {
        if path.ends_with(".rs") {
            let content = git::run(wt, &["show", &format!("HEAD:{path}")])?;
            if content.contains("#[test]") || content.contains("::test]") {
                return Ok(true);
            }
        } else if path.ends_with(".zig") {
            let content = git::run(wt, &["show", &format!("HEAD:{path}")])?;
            if content.contains("test \"") {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Writes and commits the note. A failure leaves nothing behind, or the next
/// tick would take the file for someone's work.
fn commit(wt: &Path, stack: &str, note: &str) -> Result<()> {
    let path = wt.join(NOTE);
    let write = || -> Result<()> {
        std::fs::create_dir_all(path.parent().expect("in docs/"))?;
        std::fs::write(&path, note_text(stack, note))?;
        git::run(wt, &["add", "--", NOTE])?;
        let message = format!("docs: Pick the stack\n\n{stack}");
        git::run(wt, &["commit", "-q", "-m", &message, "--", NOTE])?;
        Ok(())
    };
    write().inspect_err(|_| {
        let _ = git::run(wt, &["reset", "-q", "--", NOTE]);
        let _ = std::fs::remove_file(&path);
    })
}

fn prompt(repo: &Repo, item: &Item, events: &[Event]) -> String {
    let request = crate::event::request_with_criteria(events);
    let mut s = format!(
        "Pick the stack for the new project \"{}\" and write its design note. When the brief \
         names a stack, pick that one.\n\n\
         ## The foundation's request, with the brief\n\n{}\n",
        repo.name,
        request.as_deref().unwrap_or(&item.title).trim()
    );
    // Shown, not taken: the Builder gets them too.
    if let Some(w) = crate::words::pending(events, ACTOR) {
        s = w.after(s);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foundation_gates_use_only_positive_trusted_timeouts() {
        let dir = tempfile::tempdir().unwrap();
        git::run(dir.path(), &["init", "-q", "-b", "main"]).unwrap();
        let mut repo = Repo::discover(dir.path()).unwrap();
        let branch = Config::parse(
            r#"gates_timeout = "0s"
gates = ["test", { cmd = "lint", timeout = "99m" }, { cmd = "build", timeout = "0s" }]"#,
        )
        .unwrap();
        let cases = [(true, "37s", 37), (true, "0s", 1200), (false, "99m", 1200)];
        for (trusted, setting, expected) in cases {
            repo.config_path = Some(if trusted {
                repo.main_root.join(CONFIG_FILE)
            } else {
                repo.main_root.join("linked").join(CONFIG_FILE)
            });
            repo.config.gates_timeout = setting.into();
            assert_eq!(
                foundation_gates(&repo, &branch).collect::<Vec<_>>(),
                [("test", expected), ("lint", expected), ("build", expected)]
            );
        }
    }

    #[test]
    fn valid_domain_accepts_bare_hostnames_and_rejects_wildcards_or_urls() {
        assert_eq!(
            valid_domain("Registry.NPMJS.org"),
            Some("registry.npmjs.org".into())
        );
        assert_eq!(valid_domain("crates.io"), Some("crates.io".into()));
        assert_eq!(
            valid_domain("files.pythonhosted.org"),
            Some("files.pythonhosted.org".into())
        );
        for bad in [
            "",
            " ",
            "localhost",
            "127.0.0.1",
            "169.254.169.254",
            "*",
            "*.npmjs.org",
            "https://registry.npmjs.org",
            "registry.npmjs.org/pkg",
            "registry.npmjs.org:443",
            "-bad.example",
            "bad-.example",
            "a..b",
            "bad host.com",
        ] {
            assert_eq!(valid_domain(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_stack_gets_its_own_commands_and_never_bare_bash() {
        let npm = commands(&["registry.npmjs.org".into()]);
        assert!(npm.contains(&"Bash(npm create:*)".to_string()));
        assert!(!npm.iter().any(|r| r.contains("cargo")), "{npm:?}");
        let rust = commands(&["crates.io".into(), "index.crates.io".into()]);
        let news = rust.iter().filter(|r| *r == "Bash(cargo new:*)");
        assert_eq!(news.count(), 1, "{rust:?}");
        for (registry, command) in [
            ("static.crates.io", "cargo test"),
            ("pypi.org", "uv init"),
            ("files.pythonhosted.org", "python3 -m pytest"),
            ("proxy.golang.org", "go mod"),
            ("sum.golang.org", "go test"),
            ("repo.maven.apache.org", "mvn test"),
            ("repo1.maven.org", "mvn archetype:generate"),
            ("services.gradle.org", "gradle init"),
            ("plugins.gradle.org", "./gradlew test"),
            ("api.nuget.org", "dotnet new"),
        ] {
            let rules = commands(&[registry.into()]);
            assert!(rules.contains(&format!("Bash({command}:*)")), "{registry}");
        }
        assert_eq!(
            commands(&[]),
            [
                "Bash(mkdir _scaffold)",
                "Bash(mv _scaffold/*)",
                "Bash(rm -r _scaffold)",
                "Bash(rm -rf _scaffold)",
                "Bash(rmdir _scaffold)",
            ]
        );
        // An unknown registry adds nothing.
        assert_eq!(commands(&["repo.packagist.org".into()]), commands(&[]));
        for rule in npm.iter().chain(&rust) {
            assert!(rule.starts_with("Bash(") && !rule.starts_with("Bash(:"));
        }
    }

    #[test]
    fn parse_registries_deduplicates_and_rejects_invalid_entries() {
        let ok = serde_json::json!({
            "registries": ["Registry.npmjs.org", "crates.io", "registry.npmjs.org"]
        });
        assert_eq!(
            parse_registries(Some(&ok)),
            Ok(vec!["registry.npmjs.org".into(), "crates.io".into()])
        );
        assert_eq!(
            parse_registries(Some(&serde_json::json!({"registries": []}))),
            Ok(vec![])
        );
        assert!(parse_registries(Some(&serde_json::json!({}))).is_err());
        assert!(
            parse_registries(Some(&serde_json::json!({"registries": ["*.npmjs.org"]}))).is_err()
        );
    }

    #[test]
    fn only_a_report_of_a_passing_test_counts() {
        for yes in [
            "ok 1 - project",
            "test result: ok. 3 passed; 0 failed; 0 ignored",
            "===== 1 passed in 0.02s =====",
            "Tests:       2 passed, 2 total",
            "      \u{1b}[32mTests \u{1b}[39m 1 passed (1)",
            "  1 passing (4ms)",
            "# pass 1",
            "Pass: 1",
            "ℹ tests 1\nℹ pass 1\nℹ fail 0",
            "pass 1",
            "Passed 1",
            "Passed 1, Failed 0",
            "Passed!  - Failed:     0, Passed:     1, Skipped:     0",
            "Tests run: 1, Failures: 0, Errors: 0, Skipped: 0",
            "1 example, 0 failures",
            "1 runs, 1 assertions, 0 failures, 0 errors, 0 skips",
            "OK (1 test, 1 assertion)",
            "Ran 1 test in 0.000s",
            "All 1 tests passed.",
            "1 test, 0 failures",
            "ok  \texample.com/app\t0.215s",
            "--- PASS: TestSmoke (0.00s)",
            "00:01 +1: All tests passed!",
            "AppTest > smoke() PASSED",
            "com.example.AppTest > addsTwoNumbers PASSED",
            "2 examples, 0 failures, 1 pending",
            "Tests run: 3, Failures: 0, Errors: 0, Skipped: 1",
            "Ran 2 tests in 0.000s\n\nOK (skipped=1)",
            " 1 pass\n 1 skip\nRan 2 tests across 1 file.",
            "Executed 2 tests, with 1 test skipped and 0 failures",
        ] {
            assert!(shows_passing_test(yes), "{yes}");
        }
        for no in [
            "git version 2.47.0",
            "test result: ok. 0 passed; 0 failed",
            "Ran 0 tests in 0.000s",
            "0 passing",
            "# pass 0",
            "ℹ tests 1\nℹ pass 0\nℹ skipped 1",
            "pass 0",
            "Passed 0",
            "Passed 0, Skipped 1",
            "0 pass, 1 skip",
            "Skipped: 1, Pass: 0",
            "ok 1 - project # SKIP",
            "?   \texample.com/app\t[no test files]",
            "ok  \texample.com/app\t0.2s [no tests to run]",
            "All checks passed!",
            "BUILD SUCCESSFUL in 3s",
            "> Task :test UP-TO-DATE",
            "AppTest > smoke() SKIPPED",
            "1 example, 0 failures, 1 pending",
            "Tests run: 1, Failures: 0, Errors: 0, Skipped: 1",
            "1 runs, 0 assertions, 0 failures, 0 errors, 1 skips",
            "1 test, 0 failures, 1 skipped",
            "Ran 1 test in 0.000s\n\nOK (skipped=1)",
            " 0 pass\n 1 skip\nRan 1 test across 1 file.",
            "Executed 1 test, with 1 test skipped and 0 failures",
            "0 passed, 1 skipped",
            "Skipped: 1, Passed: 0",
            "Tests: 0 passed, 1 skipped, 1 total",
            "Passed!  - Failed:     0, Passed:     0, Skipped:     1",
            "      \u{1b}[32mTests \u{1b}[39m 0 passed (1)",
        ] {
            assert!(!shows_passing_test(no), "{no}");
        }
    }

    #[test]
    fn test_paths_match_standard_conventions_without_false_positives() {
        for yes in [
            "tests/smoke.sh",
            "src/app.test.ts",
            "src/app.spec.js",
            "test_app.py",
            "app_test.go",
            "test.sh",
            "AppTest.java",
            "MyApp.Tests/Unit1.cs",
            "__tests__/index.test.tsx",
        ] {
            assert!(is_test_path(yes), "{yes}");
        }
        for no in [
            "README.md",
            "package.json",
            "src/index.ts",
            "src/latest.json",
            "src/inspect.ts",
            "src/contest.rs",
        ] {
            assert!(!is_test_path(no), "{no}");
        }
    }
}
