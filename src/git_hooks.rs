//! Git hooks for harness-independent guarantees (ADR 0079):
//! - `pre-commit`: enforces capture gate outside an item's worktree
//! - `post-commit`: records `Body::Commit` in the item's journal for any editor/CLI
//! - `pre-push`: verifies the hallmark git note on an item's branch before pushing
//!
//! Respects existing hook managers (`husky`, `lefthook`, `pre-commit`) without
//! hijacking `core.hooksPath`, and chains existing plain `.git/hooks/<hook>`
//! scripts when Hallmark installs its own hooks directory.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::config::CaptureMode;
use crate::error::{ErrorCode, HallError, Result};
use crate::event::{Body, Event};
use crate::git;
use crate::item::Item;
use crate::paths;
use crate::repo::Repo;

pub const MANAGED_HOOKS: [&str; 3] = ["pre-commit", "post-commit", "pre-push"];

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GitHooksStatus {
    /// `hallmark`, `hook-manager`, `uninstalled`, or `custom`.
    pub mode: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manager: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hooks_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installed: Vec<String>,
}

/// Detects an existing repo-level hook manager (`husky`, `lefthook`, `pre-commit`).
pub fn detect_hook_manager(root: &Path) -> Option<&'static str> {
    if root.join(".husky").is_dir() {
        return Some("husky");
    }
    if root.join("lefthook.yml").is_file()
        || root.join(".lefthook.yml").is_file()
        || root.join("lefthook.yaml").is_file()
    {
        return Some("lefthook");
    }
    if root.join(".pre-commit-config.yaml").is_file() {
        return Some("pre-commit");
    }
    None
}

/// Reports the current git hook configuration of `repo`.
pub fn status(repo: &Repo) -> GitHooksStatus {
    let hall_hooks = repo.hall.root.join("hooks");
    let configured = git::run(&repo.main_root, &["config", "--get", "core.hooksPath"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(mgr) = detect_hook_manager(&repo.main_root) {
        return GitHooksStatus {
            mode: "hook-manager".into(),
            detail: format!(
                "{mgr} manages hooks; add `hall hook git-pre-commit`, `hall hook git-post-commit`, \
                 and `hall hook git-pre-push` to its config"
            ),
            manager: Some(mgr.into()),
            hooks_dir: configured,
            installed: Vec::new(),
        };
    }

    if let Some(ref hp) = configured {
        let hp_path = PathBuf::from(hp);
        let expected = paths::display(&hall_hooks);
        if paths::display(&hp_path) == expected || hp_path == hall_hooks {
            let installed: Vec<String> = MANAGED_HOOKS
                .iter()
                .filter(|h| hall_hooks.join(h).is_file())
                .map(|s| (*s).to_string())
                .collect();
            return GitHooksStatus {
                mode: "hallmark".into(),
                detail: format!("core.hooksPath -> {expected} ({})", installed.join(", ")),
                manager: None,
                hooks_dir: Some(expected),
                installed,
            };
        }
        return GitHooksStatus {
            mode: "custom".into(),
            detail: format!("custom core.hooksPath ({hp}) left untouched"),
            manager: None,
            hooks_dir: Some(hp.clone()),
            installed: Vec::new(),
        };
    }

    GitHooksStatus {
        mode: "uninstalled".into(),
        detail: "not installed (run `hall setup git-hooks`)".into(),
        manager: None,
        hooks_dir: None,
        installed: Vec::new(),
    }
}

/// Installs Hallmark git hooks for `repo` (ADR 0079).
///
/// Never hijacks `core.hooksPath` when a hook manager or custom `core.hooksPath`
/// is already present. Chains existing plain `.git/hooks/<hook>` scripts.
pub fn install(repo: &Repo, exe: &Path, dry_run: bool) -> Result<GitHooksStatus> {
    if let Some(mgr) = detect_hook_manager(&repo.main_root) {
        return Ok(GitHooksStatus {
            mode: "hook-manager".into(),
            detail: format!(
                "detected {mgr}; kept core.hooksPath unchanged. Call `hall hook git-pre-commit`, \
                 `hall hook git-post-commit`, and `hall hook git-pre-push` from {mgr}"
            ),
            manager: Some(mgr.into()),
            hooks_dir: None,
            installed: Vec::new(),
        });
    }

    let hall_hooks = repo.hall.root.join("hooks");
    let hall_hooks_str = paths::display(&hall_hooks);
    if let Ok(existing) = git::run(&repo.main_root, &["config", "--get", "core.hooksPath"]) {
        let existing = existing.trim();
        if !existing.is_empty() && existing != hall_hooks_str {
            return Ok(GitHooksStatus {
                mode: "custom".into(),
                detail: format!("kept existing core.hooksPath `{existing}` unchanged"),
                manager: None,
                hooks_dir: Some(existing.into()),
                installed: Vec::new(),
            });
        }
    }

    let prev_hooks_dir = repo.common_dir.join("hooks");
    let exe_str = shell_quote_posix(&paths::display(exe));
    let mut installed = Vec::new();
    if !dry_run {
        fs::create_dir_all(&hall_hooks)?;
    }

    for hook in MANAGED_HOOKS {
        let sub = format!("git-{hook}");
        let chain = prev_hooks_dir.join(hook);
        let script = if chain.is_file() {
            let chain_q = shell_quote_posix(&paths::display(&chain));
            if hook == "pre-push" {
                // `pre-push` receives ref updates on stdin; buffer stdin once so
                // both Hallmark and the chained hook (e.g. Git LFS) read it in full.
                format!(
                    "#!/bin/sh\n# Managed by Hallmark (ADR 0079). Safe to remove.\n\
                     _hall_in=$(mktemp \"${{TMPDIR:-/tmp}}/hall-pre-push.XXXXXX\") || exit 1\n\
                     trap 'rm -f \"$_hall_in\"' EXIT\n\
                     cat > \"$_hall_in\"\n\
                     {exe_str} hook {sub} \"$@\" < \"$_hall_in\" || exit $?\n\
                     if [ -x {chain_q} ]; then {chain_q} \"$@\" < \"$_hall_in\" || exit $?; fi\n"
                )
            } else {
                format!(
                    "#!/bin/sh\n# Managed by Hallmark (ADR 0079). Safe to remove.\n\
                     {exe_str} hook {sub} \"$@\" || exit $?\n\
                     if [ -x {chain_q} ]; then {chain_q} \"$@\" || exit $?; fi\n"
                )
            }
        } else {
            format!(
                "#!/bin/sh\n# Managed by Hallmark (ADR 0079). Safe to remove.\n\
                 {exe_str} hook {sub} \"$@\" || exit $?\n"
            )
        };
        if !dry_run {
            let p = hall_hooks.join(hook);
            fs::write(&p, script)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
            }
        }
        installed.push(hook.to_string());
    }

    if !dry_run {
        git::run(
            &repo.main_root,
            &["config", "core.hooksPath", &hall_hooks_str],
        )?;
    }

    Ok(GitHooksStatus {
        mode: "hallmark".into(),
        detail: format!("installed {} in {hall_hooks_str}", installed.join(", ")),
        manager: None,
        hooks_dir: Some(hall_hooks_str),
        installed,
    })
}

fn shell_quote_posix(s: &str) -> String {
    if s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b':'))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

// --- Runtime git hook handlers (`hall hook git-<event>`) --------------------

/// `hall hook git-pre-commit`: enforces capture gate for commits outside an
/// item's worktree when `capture.mode == gate`.
pub fn run_pre_commit(cwd: &Path) -> Result<()> {
    if std::env::var_os("HALL_NO_HOOKS").is_some() {
        return Ok(());
    }
    let Ok(repo) = Repo::discover(cwd) else {
        return Ok(());
    };
    if !repo.initialized() || repo.config.capture.mode != CaptureMode::Gate {
        return Ok(());
    }
    let items = repo.index()?.items(false)?;
    if repo.item_at(&items, cwd).is_some() {
        return Ok(());
    }
    // Check staged files: allow commit if every staged file is in `[capture] free`.
    let staged = git::run(cwd, &["diff", "--cached", "--name-only"]).unwrap_or_default();
    let blocked: Vec<&str> = staged
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !repo.config.is_free(l))
        .collect();
    if blocked.is_empty() {
        return Ok(());
    }
    Err(HallError::new(
        ErrorCode::GateDenied,
        format!(
            "commit touches {} outside an item's worktree; start an item with `hall new` \
             or adopt this branch with `hall adopt`",
            blocked.join(", ")
        ),
    )
    .next(["hall new \"<request>\"", "hall adopt"]))
}

/// `hall hook git-post-commit`: records `Body::Commit` for commits made inside
/// an item's worktree from any editor, terminal, or coding harness.
pub fn run_post_commit(cwd: &Path) -> Result<()> {
    if std::env::var_os("HALL_NO_HOOKS").is_some() {
        return Ok(());
    }
    let Ok(repo) = Repo::discover(cwd) else {
        return Ok(());
    };
    if !repo.initialized() {
        return Ok(());
    }
    let items = repo.index()?.items(false)?;
    let Some(item) = repo.item_at(&items, cwd) else {
        return Ok(());
    };
    let actor = std::env::var("HALL_ACTOR").unwrap_or_else(|_| crate::repo::actor());
    let _ = record_commit_for(&repo, item.id, cwd, &actor);
    Ok(())
}

/// Records `Body::Commit` for `HEAD` in `cwd` under `actor`, deduplicating by SHA.
pub(crate) fn record_commit_for(
    repo: &Repo,
    id: crate::item::ItemId,
    cwd: &Path,
    actor: &str,
) -> Result<()> {
    let sha = git::head(cwd)?;
    // Deduplicate: do not double-record if a Claude PostToolUse hook already logged this SHA.
    if let Ok(events) = repo.hall.read_item(id)
        && events
            .iter()
            .any(|e| matches!(&e.body, Body::Commit { sha: s, .. } if s == &sha))
    {
        return Ok(());
    }
    let subject = git::run(
        cwd,
        &[
            "-c",
            "core.fsmonitor=false",
            "log",
            "-1",
            "--pretty=%s",
            &sha,
        ],
    )
    .unwrap_or_default()
    .trim()
    .to_string();
    let ev = Event::new(
        actor.to_string(),
        Some(id),
        Body::Commit {
            sha,
            subject,
            fixes: Vec::new(),
        },
    );
    repo.hall.append_item(id, &ev)
}

/// `hall hook git-pre-push`: verifies that any commit pushed from an item's
/// branch carries a valid hallmark git note (ADR 0045, ADR 0079).
pub fn run_pre_push(cwd: &Path) -> Result<()> {
    if std::env::var_os("HALL_NO_HOOKS").is_some() {
        return Ok(());
    }
    let Ok(repo) = Repo::discover(cwd) else {
        return Ok(());
    };
    if !repo.initialized() {
        return Ok(());
    }
    let items = repo.index()?.items(true)?;
    let cwd_item = repo.item_at(&items, cwd).filter(|i| !i.state.is_terminal());
    let mut stdin_text = String::new();
    let _ = std::io::stdin().read_to_string(&mut stdin_text);

    // Git passes `<local ref> <local sha> <remote ref> <remote sha>` lines on stdin.
    // Check both `<local ref>` and `<remote ref>` (e.g. `HEAD:refs/heads/<branch>`),
    // plus the active item for `cwd` when pushing `HEAD` from inside an item's worktree.
    struct PushRef {
        local_raw: String,
        local_branch: String,
        remote_branch: Option<String>,
        sha: String,
    }
    let mut refs_to_check: Vec<PushRef> = Vec::new();
    for line in stdin_text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts[1] != "0000000000000000000000000000000000000000" {
            let local_branch = parts[0]
                .strip_prefix("refs/heads/")
                .unwrap_or(parts[0])
                .to_string();
            let remote_branch = parts
                .get(2)
                .map(|r| r.strip_prefix("refs/heads/").unwrap_or(r).to_string());
            refs_to_check.push(PushRef {
                local_raw: parts[0].to_string(),
                local_branch,
                remote_branch,
                sha: parts[1].to_string(),
            });
        }
    }
    if refs_to_check.is_empty()
        && let Ok(sha) = git::head(cwd)
    {
        if let Some(branch) = git::current_branch(cwd) {
            refs_to_check.push(PushRef {
                local_raw: format!("refs/heads/{branch}"),
                local_branch: branch,
                remote_branch: None,
                sha,
            });
        } else if let Some(ref item) = cwd_item {
            refs_to_check.push(PushRef {
                local_raw: "HEAD".into(),
                local_branch: item.branch.clone(),
                remote_branch: None,
                sha,
            });
        }
    }

    for r in refs_to_check {
        let matched: Option<&Item> = items.iter().find(|i| {
            !i.state.is_terminal()
                && (i.branch == r.local_branch
                    || r.remote_branch.as_deref() == Some(i.branch.as_str())
                    || (r.local_raw == "HEAD" && cwd_item.as_ref().is_some_and(|ci| ci.id == i.id)))
        });
        let Some(item) = matched else {
            continue;
        };
        let verified = crate::stamp::verify(&repo, &repo.main_root, &r.sha).is_ok();
        if !verified {
            return Err(HallError::new(
                ErrorCode::GateDenied,
                format!(
                    "{} ({}) has no valid hallmark note for {}. Work reaches remotes only after review (`hall ready {}`).",
                    crate::event::short(&r.sha),
                    item.branch,
                    item.id,
                    item.id
                ),
            )
            .next([format!("hall ready {}", item.id), format!("hall status {}", item.id)]));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_hook_managers() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(detect_hook_manager(dir.path()), None);
        fs::create_dir(dir.path().join(".husky")).unwrap();
        assert_eq!(detect_hook_manager(dir.path()), Some("husky"));

        let dir2 = tempfile::tempdir().unwrap();
        fs::write(dir2.path().join("lefthook.yml"), "").unwrap();
        assert_eq!(detect_hook_manager(dir2.path()), Some("lefthook"));

        let dir3 = tempfile::tempdir().unwrap();
        fs::write(dir3.path().join(".pre-commit-config.yaml"), "").unwrap();
        assert_eq!(detect_hook_manager(dir3.path()), Some("pre-commit"));
    }

    #[test]
    fn posix_quoting_handles_spaces_and_quotes() {
        assert_eq!(shell_quote_posix("/usr/bin/hall"), "/usr/bin/hall");
        assert_eq!(
            shell_quote_posix("/opt/hall bin/hall"),
            "'/opt/hall bin/hall'"
        );
    }
}
