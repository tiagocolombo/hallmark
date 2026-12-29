//! `git` as a subprocess.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{ErrorCode, HallError, Result};

pub const NOTES_REF: &str = "refs/notes/hallmark";

/// Where the sweeper moves the branches of items that are over (ADR 0091):
/// `refs/hallmark/items/H-0042`. Outside `refs/heads/`, so `git branch` and
/// `git push --all` don't see them, and the commits stay.
pub const ITEMS_REF: &str = "refs/hallmark/items/";

fn command(dir: &Path) -> Command {
    let mut c = crate::process::command("git");
    c.arg("-C").arg(dir);
    // Hooks may run inside another git process; never inherit its repo.
    for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        c.env_remove(v);
    }
    c
}

/// Runs git and returns trimmed stdout, or COMMAND_FAILED with stderr.
pub fn run(dir: &Path, args: &[&str]) -> Result<String> {
    let out = command(dir).args(args).output().map_err(|e| {
        HallError::new(ErrorCode::CommandFailed, format!("could not run git: {e}"))
            .next(["hall doctor"])
    })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    } else {
        Err(HallError::new(
            ErrorCode::CommandFailed,
            format!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ))
    }
}

pub fn ok(dir: &Path, args: &[&str]) -> bool {
    command(dir)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Where `dir` is: the root of its worktree, the git directory every
/// worktree shares, and the main worktree's root. One process, because every
/// `hall` command and hook starts with it.
pub struct Place {
    pub toplevel: PathBuf,
    pub common_dir: PathBuf,
    pub main_root: PathBuf,
}

pub fn place(dir: &Path) -> Result<Place> {
    let s = run(dir, &["rev-parse", "--show-toplevel", "--git-common-dir"])?;
    let (top, common) = s.split_once('\n').ok_or_else(|| {
        HallError::new(
            ErrorCode::CommandFailed,
            format!("git rev-parse gave no git directory: {s}"),
        )
    })?;
    // Relative to `dir`, or absolute.
    let common = dir.join(common.trim_end());
    let common_dir = crate::paths::normalize(&common);
    // As git finds it (`git worktree list`'s first line): the shared
    // directory without its `/.git`, before a link is followed.
    let main_root = match common.parent() {
        Some(root) if common.ends_with(".git") => crate::paths::normalize(root),
        _ => common_dir.clone(),
    };
    Ok(Place {
        toplevel: crate::paths::normalize(Path::new(top.trim_end())),
        common_dir,
        main_root,
    })
}

pub fn head(dir: &Path) -> Result<String> {
    run(dir, &["rev-parse", "HEAD"])
}

pub fn current_branch(dir: &Path) -> Option<String> {
    run(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .ok()
        .filter(|s| !s.is_empty())
}

/// Whether any remote of the repository is on GitHub.
pub fn has_github_remote(dir: &Path) -> bool {
    run(dir, &["remote", "-v"]).is_ok_and(|s| s.lines().any(|l| l.contains("github.com")))
}

/// Merges `b` into `a` without touching a branch or a checkout: the merged
/// tree, or the files that conflict.
pub fn merge_tree(
    dir: &Path,
    a: &str,
    b: &str,
) -> Result<std::result::Result<String, Vec<String>>> {
    let args = ["merge-tree", "--write-tree", "--name-only", "--no-messages"];
    let out = command(dir).args(args).args([a, b]).output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().map(str::to_string);
    let tree = lines.next().unwrap_or_default();
    match out.status.code() {
        Some(0) => Ok(Ok(tree)),
        Some(1) => Ok(Err(lines.collect())),
        _ => Err(HallError::new(
            ErrorCode::CommandFailed,
            format!(
                "git merge-tree failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        )),
    }
}

/// Tracked files with uncommitted changes. Untracked files don't count:
/// they aren't part of any commit.
pub fn dirty_files(dir: &Path) -> Result<Vec<String>> {
    // --no-optional-locks: polled while a person works in this checkout, so
    // it must not take .git/index.lock.
    let s = run(
        dir,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=no",
        ],
    )?;
    Ok(s.lines()
        .map(|l| l.get(3..).unwrap_or(l).to_string())
        .collect())
}

/// The uncommitted files, each as `(tracked, path)`; with `new`, untracked
/// ones too.
pub fn changed_status(dir: &Path, new: bool) -> Result<Vec<(bool, String)>> {
    let untracked = format!("--untracked-files={}", if new { "all" } else { "no" });
    let args = [
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--no-renames",
        "-z",
        &untracked,
    ];
    let out = run(dir, &args)?;
    let mut files = Vec::new();
    for e in out.split_terminator('\0') {
        let Some(file) = e.get(3..) else { continue };
        let tracked = !e.starts_with("??");
        files.push((tracked, file.to_string()));
    }
    Ok(files)
}

/// The uncommitted files, each by its exact name; with `new`, untracked ones
/// too.
pub fn changed(dir: &Path, new: bool) -> Result<Vec<String>> {
    Ok(changed_status(dir, new)?
        .into_iter()
        .map(|(_, f)| f)
        .collect())
}

/// Hashes `files` in one `git hash-object --no-filters --stdin-paths` process,
/// returning one object ID per path in the same order. None if git fails or
/// the count doesn't match.
pub fn hash_objects(dir: &Path, files: &[&str]) -> Option<Vec<String>> {
    use std::io::Write;
    use std::process::Stdio;
    if files.is_empty() {
        return Some(Vec::new());
    }
    let mut child = command(dir)
        .args(["hash-object", "--no-filters", "--stdin-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let out = std::thread::scope(|s| {
        let writer = s.spawn(move || {
            for f in files {
                let _ = writeln!(stdin, "{f}");
            }
            drop(stdin);
        });
        let out = child.wait_with_output();
        let _ = writer.join();
        out
    })
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let hashes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    (hashes.len() == files.len()).then_some(hashes)
}

pub fn branch_exists(dir: &Path, branch: &str) -> bool {
    ok(
        dir,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
}

/// Every ref under the `prefixes` (each ending in `/`), with the commit it
/// names: `refs/heads/main` -> its commit.
pub fn refs(dir: &Path, prefixes: &[&str]) -> Result<std::collections::BTreeMap<String, String>> {
    let mut args = vec!["for-each-ref", "--format=%(objectname) %(refname)"];
    args.extend_from_slice(prefixes);
    let s = run(dir, &args)?;
    Ok(s.lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(sha, name)| (name.to_string(), sha.to_string()))
        .collect())
}

/// Moves `branch` to the ref `to`: `to` is set to `tip`, then the branch is
/// deleted only while it is still at `tip` (a compare-and-swap, so a commit
/// made since is never lost), then its `branch.<name>` config goes. Unlike
/// `git branch -d` it works for a squash-merged branch; unlike `git branch
/// -D` the delete is tied to the commit `to` saved. It doesn't refuse a
/// branch a worktree has checked out: the caller checks.
pub fn move_branch(dir: &Path, branch: &str, to: &str, tip: &str) -> Result<()> {
    run(dir, &["update-ref", to, tip])?;
    run(
        dir,
        &["update-ref", "-d", &format!("refs/heads/{branch}"), tip],
    )?;
    // None is fine: not every branch has config.
    let _ = run(
        dir,
        &["config", "--remove-section", &format!("branch.{branch}")],
    );
    Ok(())
}

pub fn is_ignored(dir: &Path, path: &Path) -> bool {
    ok(dir, &["check-ignore", "-q", &path.to_string_lossy()])
}

pub fn subject(dir: &Path, rev: &str) -> String {
    run(dir, &["log", "-1", "--format=%s", rev]).unwrap_or_default()
}

/// What the git alias `name` expands to in `dir`, if it is one.
pub fn alias(dir: &Path, name: &str) -> Option<String> {
    run(dir, &["config", "--get", &format!("alias.{name}")])
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// The hallmark note on a commit, if it has one.
pub fn hallmark_note(dir: &Path, rev: &str) -> Option<String> {
    run(dir, &["notes", "--ref", NOTES_REF, "show", rev])
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// The commit `rev` names, if it names one.
pub fn rev(dir: &Path, rev: &str) -> Option<String> {
    run(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
    )
    .ok()
    .filter(|s| !s.is_empty())
}

/// The commit `branch` is at on `remote`, by `git ls-remote`: one small
/// request, no fetch, and never a prompt. `Some("")` when the remote has no
/// such branch; None when the remote can't be asked.
pub fn remote_head(dir: &Path, remote: &str, branch: &str) -> Option<String> {
    let out = command(dir)
        .args(["ls-remote", remote, &format!("refs/heads/{branch}")])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string()
    })
}

/// Whether `a` is an ancestor of (or equal to) `b`.
pub fn is_ancestor(dir: &Path, a: &str, b: &str) -> bool {
    ok(dir, &["merge-base", "--is-ancestor", a, b])
}

pub fn merge_base(dir: &Path, a: &str, b: &str) -> Option<String> {
    run(dir, &["merge-base", a, b])
        .ok()
        .filter(|s| !s.is_empty())
}

/// The base to show the changes of an item's `tip` against, as
/// `git diff <this>...<tip>`: `base`, or `origin/<base>` when `tip` left that
/// one later. Items start from, and are rebased onto, `origin/<base>`:
/// against a local `base` that is behind it, other people's merged work would
/// show as the item's. Once `origin/<base>` contains `tip` (merged or
/// fast-forwarded), it is the commit the item's `branch` landed on; so too
/// once the local `base` contains it, when there is no `origin/<base>`.
pub fn diff_base(dir: &Path, base: &str, branch: &str, tip: &str) -> String {
    let origin = format!("refs/remotes/origin/{base}");
    let Some(theirs) = merge_base(dir, &origin, tip) else {
        let local = format!("refs/heads/{base}");
        return rev(dir, tip)
            .filter(|sha| is_ancestor(dir, sha, &local))
            .and_then(|sha| landed_on(dir, &local, base, branch, &sha))
            .unwrap_or_else(|| base.to_string());
    };
    if rev(dir, tip).as_ref() == Some(&theirs)
        && let Some(from) = landed_on(dir, &origin, base, branch, &theirs)
    {
        return from;
    }
    match merge_base(dir, base, tip) {
        Some(ours) if ours == theirs || !is_ancestor(dir, &ours, &theirs) => base.to_string(),
        _ => format!("origin/{base}"),
    }
}

/// The commit `branch`'s work, which `onto` contains up to `sha`, landed on.
fn landed_on(dir: &Path, onto: &str, base: &str, branch: &str, sha: &str) -> Option<String> {
    let from = merged_onto(dir, onto, sha).or_else(|| forked_at(dir, base, branch, sha))?;
    Some(run(dir, &["rev-parse", "--short", &from]).unwrap_or(from))
}

/// The first parent of the merge commit on `onto`'s first-parent chain that
/// brought `sha` in, if a merge did.
fn merged_onto(dir: &Path, onto: &str, sha: &str) -> Option<String> {
    let range = format!("{sha}..{onto}");
    let merges = run(
        dir,
        &[
            "rev-list",
            "--first-parent",
            "--merges",
            "--reverse",
            &range,
        ],
    )
    .ok()?;
    let merge = merges.lines().find(|m| is_ancestor(dir, sha, m))?;
    rev(dir, &format!("{merge}^1")).filter(|first| !is_ancestor(dir, sha, first))
}

/// Where `branch` started the work that ends at `sha`, by its reflog: what it
/// was last rebased onto, else where it was last reset to `base`, else where
/// it was created. None for a branch with no commits of its own since then, or
/// no reflog.
fn forked_at(dir: &Path, base: &str, branch: &str, sha: &str) -> Option<String> {
    let log = run(
        dir,
        &[
            "reflog",
            "show",
            "--format=%H%x09%gs",
            &format!("refs/heads/{branch}"),
        ],
    )
    .ok()?;
    // Newest first.
    let mut entries: Vec<(&str, &str)> = log.lines().filter_map(|l| l.split_once('\t')).collect();
    // A reset to the base starts over: what came before it isn't counted.
    let restarts = [
        base.to_string(),
        format!("origin/{base}"),
        format!("refs/heads/{base}"),
        format!("refs/remotes/origin/{base}"),
    ];
    if let Some(at) = entries.iter().position(|(_, what)| {
        what.strip_prefix("reset: moving to ")
            .is_some_and(|to| restarts.iter().any(|r| r == to))
    }) {
        entries.truncate(at + 1);
    }
    if !entries.iter().any(|(_, what)| what.starts_with("commit")) {
        return None;
    }
    let onto = entries
        .iter()
        // `git pull --rebase` logs its rebase as `pull --rebase (finish): …`.
        .filter(|(_, what)| what.starts_with("rebase") || what.starts_with("pull"))
        .find_map(|(_, what)| what.split_once(" onto ").map(|(_, o)| o.trim()));
    let from = onto.or_else(|| entries.last().map(|(h, _)| *h))?;
    (from != sha && is_ancestor(dir, from, sha)).then(|| from.to_string())
}

/// The stable patch ID of the diff `from..to`: equal for the same change
/// on a different base. None for an empty diff.
pub fn patch_id(dir: &Path, from: &str, to: &str) -> Option<String> {
    use std::io::Write;
    use std::process::Stdio;
    let diff = command(dir)
        .args(["diff", "--no-color", "--no-ext-diff", from, to])
        .output()
        .ok()
        .filter(|o| o.status.success())?
        .stdout;
    if diff.is_empty() {
        return None;
    }
    let mut child = command(dir)
        .args(["patch-id", "--stable"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(&diff).ok()?;
    let out = child.wait_with_output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .map(str::to_string)
}

/// `git diff --no-index` of two files in `dir`: their diff, empty when
/// they are the same. None when git fails.
pub fn diff_no_index(dir: &Path, a: &str, b: &str) -> Option<String> {
    let out = command(dir)
        .args(["diff", "--no-index", "--no-color", "--no-ext-diff", a, b])
        .output()
        .ok()?;
    match out.status.code() {
        Some(0 | 1) => Some(String::from_utf8_lossy(&out.stdout).into_owned()),
        _ => None,
    }
}

/// Fetches `origin <base>` into `refs/remotes/origin/<base>`, bounded to 20 s
/// and never prompting: a stalled network or missing credentials leave the
/// local copy as it was.
pub fn fetch_base_capped(dir: &Path, base: &str) {
    let child = command(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "fetch",
            "--quiet",
            "origin",
            &format!("+refs/heads/{base}:refs/remotes/origin/{base}"),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        let start = std::time::Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() < std::time::Duration::from_secs(20) => {
                    crate::daemon::nap(std::time::Duration::from_millis(50));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
    }
}

/// A rebase stopped half-way in this worktree.
pub fn rebase_in_progress(dir: &Path) -> bool {
    ["rebase-merge", "rebase-apply"].iter().any(|d| {
        run(dir, &["rev-parse", "--git-path", d])
            .map(|p| crate::paths::resolve(dir, Path::new(&p)).exists())
            .unwrap_or(false)
    })
}

/// Files with unresolved conflicts.
pub fn conflicted(dir: &Path) -> Vec<String> {
    run(dir, &["diff", "--name-only", "--diff-filter=U"])
        .map(|s| s.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
}

/// Every worktree of the repository; the main one comes first.
pub fn worktrees(dir: &Path) -> Result<Vec<Worktree>> {
    let s = run(dir, &["worktree", "list", "--porcelain"])?;
    let mut out = Vec::new();
    let mut cur: Option<Worktree> = None;
    for line in s.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            if let Some(w) = cur.take() {
                out.push(w);
            }
            cur = Some(Worktree {
                path: crate::paths::normalize(Path::new(p)),
                branch: None,
                head: None,
            });
        } else if let Some(b) = line.strip_prefix("branch ") {
            if let Some(w) = cur.as_mut() {
                w.branch = Some(b.trim_start_matches("refs/heads/").to_string());
            }
        } else if let Some(h) = line.strip_prefix("HEAD ")
            && let Some(w) = cur.as_mut()
        {
            w.head = Some(h.to_string());
        }
    }
    if let Some(w) = cur {
        out.push(w);
    }
    Ok(out)
}

/// The repo's default branch: origin/HEAD, else main or master, else the
/// current branch.
pub fn default_branch(dir: &Path) -> String {
    if let Ok(s) = run(
        dir,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    ) && let Some(b) = s.strip_prefix("origin/")
    {
        return b.to_string();
    }
    for b in ["main", "master", "trunk"] {
        if branch_exists(dir, b) {
            return b.to_string();
        }
    }
    current_branch(dir).unwrap_or_else(|| "main".into())
}

pub fn version() -> Option<String> {
    let out = crate::process::command("git")
        .arg("--version")
        .output()
        .ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .trim_start_matches("git version ")
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repo on `main` with one commit, and a branch `b` one commit ahead
    /// with an upstream in its config: (dir, b's tip).
    fn repo() -> (tempfile::TempDir, PathBuf, String) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        let git = |args: &[&str]| run(&dir, args).unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "test@hallmark.invalid"]);
        git(&["config", "user.name", "Hallmark Test"]);
        git(&["commit", "-q", "--allow-empty", "-m", "init"]);
        git(&["switch", "-q", "-c", "b"]);
        git(&["commit", "-q", "--allow-empty", "-m", "work"]);
        git(&["switch", "-q", "main"]);
        git(&["config", "branch.b.remote", "origin"]);
        git(&["config", "branch.b.merge", "refs/heads/b"]);
        let tip = git(&["rev-parse", "b"]);
        (tmp, dir, tip)
    }

    #[test]
    fn a_moved_branch_keeps_its_commit_under_the_new_ref() {
        let (_tmp, dir, tip) = repo();
        move_branch(&dir, "b", "refs/hallmark/items/H-0001", &tip).unwrap();
        assert!(!branch_exists(&dir, "b"));
        let refs = refs(&dir, &["refs/heads/", "refs/hallmark/items/"]).unwrap();
        assert_eq!(
            refs.get("refs/hallmark/items/H-0001"),
            Some(&tip),
            "{refs:?}"
        );
        assert!(!refs.contains_key("refs/heads/b"));
        assert_eq!(refs.get("refs/heads/main"), rev(&dir, "main").as_ref());
        // Its upstream config goes with it.
        assert!(run(&dir, &["config", "--get", "branch.b.remote"]).is_err());
    }

    #[test]
    fn a_branch_that_moved_since_its_tip_was_read_is_not_deleted() {
        let (_tmp, dir, old) = repo();
        run(&dir, &["switch", "-q", "b"]).unwrap();
        run(&dir, &["commit", "-q", "--allow-empty", "-m", "more"]).unwrap();
        run(&dir, &["switch", "-q", "main"]).unwrap();
        let now = rev(&dir, "b").unwrap();

        assert!(move_branch(&dir, "b", "refs/hallmark/items/H-0001", &old).is_err());
        assert_eq!(rev(&dir, "b").as_deref(), Some(now.as_str()));
        assert_eq!(
            run(&dir, &["config", "--get", "branch.b.remote"]).unwrap(),
            "origin"
        );
    }
}
