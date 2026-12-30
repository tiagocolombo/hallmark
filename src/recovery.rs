//! Self-healing primitives for unattended workers and engine failover (ADR 0113):
//!
//! - Recreate a missing item worktree when its branch still exists in Git,
//!   without ever creating a new branch.
//! - Archive a diff of an interrupted run's edits in the item journal before
//!   the next run goes on from them. Nothing here undoes an edit: whose it is
//!   can't be told for sure in a worktree that people share.
//! - Distinguish recoverable infra/engine holds from human-decision holds and
//!   auto-release recoverable holds with bounded backoff and a strict retry cap
//!   inside journal transactions.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::{SignedDuration, Timestamp};

use crate::config::Role;
use crate::error::Result;
use crate::event::{Body, Event};
use crate::git;
use crate::item::{Hold, HoldKind, Item, ItemId, State};
use crate::repo::Repo;

/// Maximum consecutive automatic hold releases before stopping so persistent
/// failures cannot trigger unbounded model runs.
pub const MAX_AUTO_RELEASES: u32 = 3;

/// Cooldowns (in seconds) before each successive automatic hold release:
/// 5 min, 15 min, 30 min.
pub const AUTO_RELEASE_COOLDOWNS_SECS: [i64; 3] = [300, 900, 1800];

/// Maximum bytes of a single untracked file archived into a recovery diff.
const MAX_UNTRACKED_DIFF_BYTES: usize = 512 * 1024;

static DIFF_SEQ: AtomicU64 = AtomicU64::new(0);

/// Current `hall` package version.
pub fn hall_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// True when `current` is strictly newer than `previous` by semantic version.
pub fn is_newer_version(current: &str, previous: &str) -> bool {
    let parse = |s: &str| semver::Version::parse(s.trim().trim_start_matches('v')).ok();
    match (parse(current), parse(previous)) {
        (Some(cur), Some(prev)) => cur > prev,
        _ => false,
    }
}

// --- 1. Missing worktree recreation -----------------------------------------

/// Outcome of ensuring an item's worktree exists on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeStatus {
    /// The directory was already present on disk.
    Present,
    /// The directory was missing while its branch existed in Git, so it was
    /// recreated checked out at that branch.
    Recreated,
    /// The directory is missing and its branch does not exist in Git; no new
    /// branch was created.
    MissingBranch,
    /// Recreation could not proceed safely (for example, the path is a regular
    /// file, the branch is checked out elsewhere, or `git worktree add` failed).
    Failed(String),
}

/// Ensures `item.worktree` exists on disk. If it is missing while `item.branch`
/// still exists in Git, recreates the worktree checked out at `item.branch`
/// under the repository lock (callers also hold the item's work lease). Makes
/// no model run and never creates a new branch.
pub fn ensure_worktree(repo: &Repo, item: &Item, actor: &str) -> Result<WorktreeStatus> {
    let wt = PathBuf::from(&item.worktree);
    if wt.is_dir() {
        return Ok(WorktreeStatus::Present);
    }
    repo.hall.with_repo_lock(|| {
        if wt.is_dir() {
            return Ok(WorktreeStatus::Present);
        }
        if wt.exists() || fs::symlink_metadata(&wt).is_ok() {
            return Ok(WorktreeStatus::Failed(format!(
                "the worktree path {} exists but is not a directory",
                item.worktree
            )));
        }
        if item.branch.is_empty() || !git::branch_exists(&repo.main_root, &item.branch) {
            return Ok(WorktreeStatus::MissingBranch);
        }
        let target_norm = crate::paths::normalize(&wt);
        if let Ok(list) = git::worktrees(&repo.main_root)
            && let Some(other) = list.into_iter().find(|w| {
                w.branch.as_deref() == Some(item.branch.as_str())
                    && w.path != target_norm
                    && w.path.is_dir()
            })
        {
            return Ok(WorktreeStatus::Failed(format!(
                "branch {} is already checked out in {}",
                item.branch,
                crate::paths::display(&other.path)
            )));
        }
        // Clear stale administrative entries left behind if the directory was
        // removed without `git worktree remove`.
        let _ = git::run(&repo.main_root, &["worktree", "prune"]);
        if let Some(parent) = wt.parent() {
            fs::create_dir_all(parent)?;
        }
        let wt_str = wt.to_string_lossy().into_owned();
        if let Err(e) = git::run(
            &repo.main_root,
            &["worktree", "add", "--quiet", &wt_str, &item.branch],
        ) {
            return Ok(WorktreeStatus::Failed(format!(
                "could not recreate worktree {} at {}: {}",
                item.worktree, item.branch, e.message
            )));
        }
        if !wt.is_dir() || git::current_branch(&wt).as_deref() != Some(item.branch.as_str()) {
            return Ok(WorktreeStatus::Failed(format!(
                "recreated worktree {} is not on branch {}",
                item.worktree, item.branch
            )));
        }
        let reason = format!(
            "recreated missing worktree {} at branch {}",
            item.worktree, item.branch
        );
        repo.hall.append_item(
            item.id,
            &Event::new(
                actor,
                Some(item.id),
                Body::WorktreeRecovered {
                    action: "recreated".into(),
                    files: Vec::new(),
                    diff: None,
                    reason: reason.clone(),
                },
            ),
        )?;
        repo.hall.live(&format!("{} {actor}: {reason}", item.id));
        Ok(WorktreeStatus::Recreated)
    })
}

// --- 2. Archiving recovery diffs in the item journal ------------------------

/// Archives a diff of `files` (and rebase conflict state, if any) under
/// `items/<id>/recovery/` and appends a `worktree_recovered` journal event.
/// Returns the archived diff path relative to the item's journal directory.
pub fn archive_worktree_diff(
    repo: &Repo,
    id: ItemId,
    actor: &str,
    action: &str,
    wt: &Path,
    files: &[String],
    reason: String,
) -> Result<Option<String>> {
    let diff_text = build_diff(wt, files);
    let rel = if !diff_text.trim().is_empty() {
        let dir = repo.hall.item_recovery(id);
        fs::create_dir_all(&dir)?;
        let stamp = Timestamp::now().strftime("%Y%m%dT%H%M%S");
        let safe_action: String = action
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut chosen = None;
        for _ in 0..1000 {
            let seq = DIFF_SEQ.fetch_add(1, Ordering::Relaxed);
            let name = format!("{stamp}-{seq}-{safe_action}.diff");
            let full = dir.join(&name);
            match OpenOptions::new().write(true).create_new(true).open(&full) {
                Ok(mut f) => {
                    f.write_all(diff_text.as_bytes())?;
                    chosen = Some(format!("recovery/{name}"));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        chosen
    } else {
        None
    };
    repo.hall.append_item(
        id,
        &Event::new(
            actor,
            Some(id),
            Body::WorktreeRecovered {
                action: action.into(),
                files: files.to_vec(),
                diff: rel.clone(),
                reason: reason.clone(),
            },
        ),
    )?;
    repo.hall.live(&format!(
        "{id} {actor}: worktree recovered ({action}): {reason}"
    ));
    Ok(rel)
}

fn build_diff(wt: &Path, files: &[String]) -> String {
    let mut out = String::new();
    if git::rebase_in_progress(wt) {
        let conflicted = git::conflicted(wt);
        out.push_str("# rebase in progress");
        if !conflicted.is_empty() {
            out.push_str(&format!(" (conflicted: {})", conflicted.join(", ")));
        }
        out.push('\n');
    }
    let mut tracked_diff = String::new();
    let mut args = vec![
        "--no-optional-locks",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "HEAD",
    ];
    if !files.is_empty() {
        args.push("--");
        args.extend(files.iter().map(String::as_str));
    }
    match git::run(wt, &args) {
        Ok(d) => tracked_diff = d,
        Err(_) => {
            // During a rebase conflict or unusual index state, combine unstaged
            // and staged diffs.
            let mut uargs = vec!["--no-optional-locks", "diff", "--no-color", "--no-ext-diff"];
            let mut sargs = vec![
                "--no-optional-locks",
                "diff",
                "--cached",
                "--no-color",
                "--no-ext-diff",
            ];
            if !files.is_empty() {
                uargs.push("--");
                uargs.extend(files.iter().map(String::as_str));
                sargs.push("--");
                sargs.extend(files.iter().map(String::as_str));
            }
            if let Ok(u) = git::run(wt, &uargs)
                && !u.is_empty()
            {
                tracked_diff.push_str(&u);
                tracked_diff.push('\n');
            }
            if let Ok(s) = git::run(wt, &sargs)
                && !s.is_empty()
            {
                tracked_diff.push_str(&s);
            }
        }
    }
    if !tracked_diff.trim().is_empty() {
        out.push_str(&tracked_diff);
        if !out.ends_with('\n') {
            out.push('\n');
        }
    }
    // Include untracked files from `files` (or all untracked if `files` is empty).
    let status = git::changed_status(wt, true).unwrap_or_default();
    let wanted: HashSet<&str> = files.iter().map(String::as_str).collect();
    // A changed ignore rule can bring a file to light that was here before the
    // run, such as `.env`: its content doesn't belong in the journal.
    let ignore = |f: &str| f == ".gitignore" || f.ends_with("/.gitignore");
    let uncovered = status.iter().any(|(_, f)| ignore(f));
    for (tracked, file) in status {
        if tracked {
            continue;
        }
        if !wanted.is_empty() && !wanted.contains(file.as_str()) {
            continue;
        }
        let full = wt.join(&file);
        out.push_str(&format!("--- /dev/null\n+++ b/{file}\n"));
        if uncovered {
            out.push_str("# not copied: ignore rules changed\n");
            continue;
        }
        match fs::symlink_metadata(&full) {
            Ok(m) if m.file_type().is_symlink() => {
                if let Ok(target) = fs::read_link(&full) {
                    out.push_str(&format!("+symlink -> {}\n", target.to_string_lossy()));
                }
            }
            Ok(m) if m.is_file() => match fs::read(&full) {
                Ok(bytes) => {
                    let truncated = bytes.len() > MAX_UNTRACKED_DIFF_BYTES;
                    let slice = &bytes[..bytes.len().min(MAX_UNTRACKED_DIFF_BYTES)];
                    match std::str::from_utf8(slice) {
                        Ok(text) => {
                            let lines: Vec<&str> = text.lines().collect();
                            out.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
                            for line in lines {
                                out.push('+');
                                out.push_str(line);
                                out.push('\n');
                            }
                            if truncated {
                                out.push_str(&format!(
                                    "# ... truncated ({} bytes total)\n",
                                    bytes.len()
                                ));
                            }
                        }
                        Err(_) => {
                            out.push_str(&format!(
                                "# binary untracked file ({} bytes)\n",
                                bytes.len()
                            ));
                        }
                    }
                }
                Err(_) => out.push_str("# unreadable untracked file\n"),
            },
            _ => out.push_str("# non-regular untracked entry\n"),
        }
    }
    out
}

// --- 3. Recoverable holds and bounded auto-release --------------------------

/// Whether a legacy `RunFailed` hold (recorded without an explicit
/// `recoverable` flag) looks like a human-decision hold (budget cap or human
/// worktree edits) rather than an infra/engine failure.
fn is_human_run_failed_reason(reason: &str) -> bool {
    let lower = reason.to_ascii_lowercase();
    lower.contains("per-run cap")
        || lower.contains("--max-budget-usd")
        || lower.contains("budget")
        || lower.contains("uncommitted changes")
        || lower.contains("someone is changing")
        || lower.contains("committed nothing")
        || lower.contains("could not submit")
        || lower.contains("ended without `hall propose-ready`")
}

/// True only when `item` is currently held for a recoverable infra/engine
/// failure. Human-decision holds (escalations, budget caps, repeated semantic
/// conflicts, lit/approval holds, checks holds, PR feedback/CI holds, human
/// worktree edits) always return `false`.
pub fn is_recoverable_hold(item: &Item) -> bool {
    if item.state == State::Escalated || item.state.is_terminal() {
        return false;
    }
    let Some(hold) = &item.hold else {
        return false;
    };
    if hold.kind != HoldKind::RunFailed {
        return false;
    }
    match hold.recoverable {
        Some(flag) => flag,
        None => !is_human_run_failed_reason(&hold.reason),
    }
}

/// Counts consecutive automatic hold releases by `watchman` since the item's
/// last state transition or manual release.
pub fn auto_releases_since_progress(events: &[Event]) -> u32 {
    let mut count = 0u32;
    for e in events {
        match &e.body {
            Body::Released { .. } if e.actor == crate::watchman::ACTOR => {
                count = count.saturating_add(1);
            }
            Body::Released { .. } => count = 0,
            b if b.action().is_some() => count = 0,
            _ => {}
        }
    }
    count
}

/// The model role that would run next for `item`.
pub fn role_for_item(item: &Item) -> Role {
    match item.state {
        State::Development
            if item.rebase.is_some() || item.feedback.is_some() || item.ci_fix.is_some() =>
        {
            Role::Fixer
        }
        State::Development => Role::Builder,
        State::Fixing => Role::Fixer,
        State::Review | State::Checks => Role::Reviewer,
        _ => Role::Fixer,
    }
}

/// Evaluates whether `item`'s hold should be auto-released at `now` under
/// `current_version`. Pure, zero-token check. Returns the release reason when
/// one of the three triggers fires, or `None` to keep the item held.
pub fn release_trigger(
    repo: &Repo,
    item: &Item,
    events: &[Event],
    now: Timestamp,
    current_version: &str,
) -> Option<String> {
    if !is_recoverable_hold(item) {
        return None;
    }
    let hold: &Hold = item.hold.as_ref()?;
    let prior = auto_releases_since_progress(events);
    if prior >= MAX_AUTO_RELEASES {
        return None;
    }
    let attempt = prior + 1;

    // Trigger 1: daemon restarted on a newer `hall` version than the one that
    // recorded the hold.
    if let Some(held_ver) = hold.hall_version.as_deref()
        && is_newer_version(current_version, held_ver)
    {
        return Some(format!(
            "auto-released recoverable hold after upgrade to hall {current_version} \
             (was {held_ver}; auto-release {attempt}/{MAX_AUTO_RELEASES})"
        ));
    }

    // Trigger 2: a configured fallback engine is now available that was not
    // available when the hold was recorded.
    let role = role_for_item(item);
    let now_fallbacks = crate::runner::routing::available_fallbacks(repo, role, now);
    if let Some(newly_available) = now_fallbacks
        .iter()
        .find(|eng| !hold.available_fallbacks.contains(*eng))
    {
        return Some(format!(
            "auto-released recoverable hold: fallback engine {newly_available} is available \
             (auto-release {attempt}/{MAX_AUTO_RELEASES})"
        ));
    }

    // Trigger 3: bounded backoff cooldown elapsed (`elapsed < cooldown` stays
    // held; `elapsed >= cooldown` releases).
    let idx = (prior as usize).min(AUTO_RELEASE_COOLDOWNS_SECS.len() - 1);
    let cooldown = SignedDuration::from_secs(AUTO_RELEASE_COOLDOWNS_SECS[idx]);
    let elapsed = now.duration_since(hold.since);
    if elapsed >= cooldown {
        return Some(format!(
            "auto-released recoverable hold after {}s cooldown \
             (auto-release {attempt}/{MAX_AUTO_RELEASES})",
            AUTO_RELEASE_COOLDOWNS_SECS[idx]
        ));
    }

    None
}

/// Evaluates all open items with recoverable holds and auto-releases eligible
/// ones inside per-item journal transactions (`Hall::transact`) so concurrent
/// worker ticks or daemon restarts never release the same hold twice.
/// Spends zero tokens and spawns no model runs.
pub fn auto_release_holds(repo: &Repo) -> Result<Vec<String>> {
    auto_release_holds_at(repo, crate::worker::now(), hall_version())
}

/// Testable entry point with explicit clock and `hall` version.
pub fn auto_release_holds_at(
    repo: &Repo,
    now: Timestamp,
    current_version: &str,
) -> Result<Vec<String>> {
    let mut released = Vec::new();
    for cand in repo.index()?.items(false)? {
        if !is_recoverable_hold(&cand) {
            continue;
        }
        let (_, reason) = repo.hall.transact(cand.id, |item, events| {
            let Some(reason) = release_trigger(repo, item, events, now, current_version) else {
                return Ok((vec![], None));
            };
            let ev = Event::new(
                crate::watchman::ACTOR,
                Some(item.id),
                Body::Released {
                    reason: Some(reason.clone()),
                    granted_tokens: None,
                },
            );
            Ok((vec![ev], Some(reason)))
        })?;
        if let Some(reason) = reason {
            repo.hall.live(&format!("{} {reason}", cand.id));
            released.push(cand.id.to_string());
        }
    }
    Ok(released)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_repo() -> (tempfile::TempDir, Repo) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        git::run(&dir, &["init", "-q", "-b", "main"]).unwrap();
        git::run(&dir, &["config", "user.email", "test@hallmark.invalid"]).unwrap();
        git::run(&dir, &["config", "user.name", "Hallmark Test"]).unwrap();
        git::run(&dir, &["config", "commit.gpgSign", "false"]).unwrap();
        fs::write(dir.join("tracked.rs"), "fn base() {}\n").unwrap();
        fs::write(dir.join("human.rs"), "fn orig() {}\n").unwrap();
        git::run(&dir, &["add", "-A"]).unwrap();
        git::run(&dir, &["commit", "-q", "-m", "init"]).unwrap();
        let repo = Repo::discover(&dir).unwrap();
        repo.hall.create().unwrap();
        (tmp, repo)
    }

    #[test]
    fn semver_comparison_detects_strictly_newer_versions() {
        assert!(is_newer_version("0.3.82", "0.3.81"));
        assert!(is_newer_version("0.4.0", "0.3.99"));
        assert!(is_newer_version("1.0.0", "0.99.99"));
        assert!(is_newer_version("0.3.82", "0.3.82-rc.1"));
        assert!(is_newer_version("0.3.82-rc.2", "0.3.82-rc.1"));
        assert!(!is_newer_version("0.3.82-rc.1", "0.3.82-rc.2"));
        assert!(!is_newer_version("0.3.81", "0.3.81"));
        assert!(!is_newer_version("0.3.80", "0.3.81"));
        assert!(!is_newer_version("0.3.82-rc.1", "0.3.82"));
        assert!(!is_newer_version("not-a-ver", "0.3.81"));
    }

    #[test]
    fn an_archive_never_copies_a_file_that_was_ignored() {
        let (_tmp, repo) = init_repo();
        let wt = &repo.main_root;
        fs::write(wt.join(".gitignore"), ".env\n").unwrap();
        git::run(wt, &["add", ".gitignore"]).unwrap();
        git::run(wt, &["commit", "-qm", "ignore"]).unwrap();
        fs::write(wt.join(".env"), "TOKEN=secret\n").unwrap();
        fs::write(wt.join("new.rs"), "fn new() {}\n").unwrap();
        assert!(build_diff(wt, &[]).contains("+fn new() {}"));
        fs::write(wt.join(".gitignore"), "").unwrap();
        let diff = build_diff(wt, &[]);
        assert!(diff.contains("b/.env"), "{diff}");
        assert!(!diff.contains("secret"), "{diff}");
    }
}
