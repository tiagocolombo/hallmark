//! The Assay Office (ADR 0015, ADR 0018): runs the gates at the frozen
//! commit in the assayer's own worktree, then the principal engineer's
//! review. Up to `[parallel] checks` and `review` tickets at once per
//! repository (ADR 0026); each tick moves one item one step.
//!
//! - **Checks** (`checks`): the configured gates, in order, at the frozen
//!   commit. Red checks go to the fixer and never reach a model.
//! - **Review** (`review`): one `claude -p` run of the principal engineer,
//!   whose rules come from the base branch. Hallmark judges its verdict
//!   ([`record_verdict`]) and strikes the hallmark on approval.

pub mod base;
pub mod cache;
pub mod checks;
pub mod prompt;
pub mod rebased;
pub mod review;
pub mod security;
pub mod verdict;
pub mod verify;

use std::path::{Path, PathBuf};

use jiff::SignedDuration;

use crate::config::Role;
use crate::error::{ErrorCode, HallError, Result};
use crate::git;
use crate::item::State;
use crate::lease;
use crate::paths;
use crate::repo::Repo;
use crate::worker::{Progress, WorkerCtx};

pub use verdict::{Recorded, record_verdict};

/// The lease role.
pub const ROLE: &str = "assayer";

/// Takes one ticket (within the phase's `[parallel]` limit) and moves it one step:
/// checks, or review. The lease is released when the step ends.
pub fn tick(ctx: &WorkerCtx) -> Result<Progress> {
    let repo = ctx.repo;
    // Checks need no engine, nor does an approval that a rebase left as it
    // was: they go on while the reviewer has none.
    let resting = crate::runner::resting(repo, Role::Reviewer).is_some();
    let Some((item, claim)) =
        lease::claim_next_where(repo, ROLE, &ctx.holder, lease_ttl(repo), |i| {
            !resting || i.state != State::Review || review::carries(repo, i)
        })?
    else {
        return Ok(Progress::Idle);
    };
    let out = match item.state {
        State::Checks => match checks::run(ctx, &item) {
            // Every check slot is taken: wait for one, that is not an error.
            Err(e) if e.code == ErrorCode::Claimed => Ok(Progress::Idle),
            r => r,
        },
        State::Review => review::run(ctx, &item),
        _ => Ok(Progress::Idle),
    };
    if let Err(e) = lease::release_claim(&repo.hall, &claim) {
        repo.hall
            .live(&format!("{} assayer lease not released: {e}", item.id));
    }
    out
}

/// Long enough for one gate or one review run; renewed between gates.
pub fn lease_ttl(repo: &Repo) -> SignedDuration {
    lease_ttl_for(&repo.config)
}

/// [`lease_ttl`] for a config: outlasts the reviewer and the slowest gate.
pub fn lease_ttl_for(config: &crate::config::Config) -> SignedDuration {
    let mut run = crate::engine::resolve_role(config, Role::Reviewer).timeout_secs as i64;
    // The verifier runs after the reviewer, under the same lease.
    let v = config.verify.trim();
    if !v.is_empty() && !v.eq_ignore_ascii_case(verify::OFF) {
        run += verify::TIMEOUT_SECS as i64;
    }
    let gate = config.longest_gate_secs() as i64;
    SignedDuration::from_secs(run.max(gate).max(600) + 600)
}

/// The assayer's own worktree, `<assay_dir>/<repo>-assay` (by default a
/// sibling of the main checkout), created once and reused so ignored build
/// caches survive between rounds.
pub fn worktree_path(repo: &Repo) -> Result<PathBuf> {
    Ok(assay_dir(repo)?.join(format!("{}-assay", repo.name)))
}

/// The directory that holds the Assay Office's checkouts: the `assay_dir`
/// setting, resolved for this repo (ADR 0090).
pub fn assay_dir(repo: &Repo) -> Result<PathBuf> {
    resolve_assay_dir(
        &repo.config.assay_dir,
        &repo.main_root,
        &repo.common_dir,
        &repo.name,
        dirs::home_dir().as_deref(),
    )
}

/// True when `file_name` is a name the assayer gives its checkouts:
/// `<repo>-assay`, `<repo>-assay-<k>`, `<repo>-assay-base` or
/// `<repo>-review-<id>`.
pub fn is_checkout_name(repo_name: &str, file_name: &str) -> bool {
    let Some(rest) = file_name.strip_prefix(repo_name) else {
        return false;
    };
    match rest.strip_prefix("-assay") {
        Some("") => true,
        Some(slot) => slot
            .strip_prefix('-')
            .is_some_and(|k| k == "base" || !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())),
        None => rest
            .strip_prefix("-review-")
            .is_some_and(|id| !id.is_empty()),
    }
}

/// Resolves an `assay_dir` setting: `{repo}` becomes `name`, a leading `~`
/// becomes `home`, and a relative path is taken from `main_root`. A
/// directory inside the git directory (`common_dir`) is refused. The
/// default, "..", gives the main checkout's parent, as before the setting.
fn resolve_assay_dir(
    setting: &str,
    main_root: &Path,
    common_dir: &Path,
    name: &str,
    home: Option<&Path>,
) -> Result<PathBuf> {
    let filled = crate::commands::new::fill(setting, &[("repo", name)]);
    let after_tilde = if filled == "~" {
        Some("")
    } else {
        filled
            .strip_prefix("~/")
            .or_else(|| filled.strip_prefix("~\\").filter(|_| cfg!(windows)))
    };
    let dir = match after_tilde {
        Some(rest) => {
            let home = home.ok_or_else(|| {
                HallError::new(
                    ErrorCode::Usage,
                    format!("assay_dir is {setting}, but there is no home directory for ~"),
                )
                .next(["hall config set assay_dir <an absolute directory>"])
            })?;
            paths::resolve(home, Path::new(rest))
        }
        None => paths::resolve(main_root, Path::new(&filled)),
    };
    if paths::is_within(&dir, &paths::normalize(common_dir)) {
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                "assay_dir can't be inside the git directory: {} is in {}",
                paths::display(&dir),
                paths::display(common_dir)
            ),
        )
        .next(["hall config set assay_dir <a directory outside .git>"]));
    }
    Ok(dir)
}

/// A checkout the assayer works in, at one commit. A check slot is locked
/// for as long as this lives, so two checks never share a worktree.
pub struct Checkout {
    pub path: PathBuf,
    _lock: Option<std::fs::File>,
}

/// Checks out `sha` for the checks in a free slot of the assay pool, in
/// `assay_dir`: `<repo>-assay`, then `<repo>-assay-2`, … up to
/// `[parallel] checks`.
/// Slots are reused, so ignored build caches stay warm; tracked changes and
/// untracked files from an earlier run are discarded.
pub fn checkout_checks(repo: &Repo, sha: &str) -> Result<Checkout> {
    use fs4::FileExt;
    let slots = repo.config.parallel.checks.max(1);
    let dir = repo.hall.root.join("slots");
    std::fs::create_dir_all(&dir)?;
    for k in 1..=slots {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("checks-{k}.lock")))?;
        if FileExt::try_lock(&f).is_err() {
            continue;
        }
        let path = if k == 1 {
            worktree_path(repo)?
        } else {
            let p = worktree_path(repo)?;
            p.with_file_name(format!(
                "{}-{k}",
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ))
        };
        let path = checkout_at(repo, &path, sha)?;
        return Ok(Checkout {
            path,
            _lock: Some(f),
        });
    }
    Err(HallError::new(
        ErrorCode::Claimed,
        format!("every check slot ({slots}) is busy"),
    )
    .next(["hall daemon status"]))
}

/// The code the planners read: the base's latest commit, whatever branch the
/// main checkout is on. Hallmark doesn't move `<repo>-assay-base` for as long
/// as this lives. The person can still move a main checkout that serves as it
/// is, so ask [`BaseCheckout::notice`] after the runs.
pub struct BaseCheckout {
    pub path: PathBuf,
    /// The commit the plan is made from: the base's name when the main
    /// checkout stands in for it.
    pub rev: String,
    /// Why this isn't the base's latest commit.
    note: Option<String>,
    /// True when `path` is the main checkout serving as the base.
    live: bool,
    _lock: Option<std::fs::File>,
}

impl BaseCheckout {
    /// What the planning output has to say about what was read, if anything.
    pub fn notice(&self) -> Option<String> {
        if self.note.is_some() || !self.live || is_at(&self.path, &self.rev) {
            return self.note.clone();
        }
        Some(format!(
            "the main checkout changed while it was being planned from: the plan may \
             not match commit {}",
            short(&self.rev)
        ))
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(12)]
}

/// At `sha` with nothing uncommitted.
fn is_at(dir: &Path, sha: &str) -> bool {
    git::head(dir).is_ok_and(|h| h == sha)
        && git::run(dir, &["status", "--porcelain"]).is_ok_and(|s| s.is_empty())
}

/// The base's latest commit, checked out in `<repo>-assay-base`. One is kept
/// per repository and moved only when the base did. A main checkout that is
/// at that commit with nothing uncommitted serves as it is.
pub fn checkout_base(repo: &Repo) -> BaseCheckout {
    base_checkout(repo).unwrap_or_else(|e| BaseCheckout {
        path: repo.main_root.clone(),
        rev: repo.config.base.clone(),
        note: Some(format!(
            "planned from the main checkout as it is, not from {}: {}",
            repo.config.base, e.message
        )),
        live: false,
        _lock: None,
    })
}

fn base_checkout(repo: &Repo) -> Result<BaseCheckout> {
    let base = &repo.config.base;
    let sha = crate::commands::new::fresh_start(repo, base).ok_or_else(|| {
        HallError::new(
            ErrorCode::CommandFailed,
            format!("there is no branch {base}"),
        )
    })?;
    let at = |dir: &Path| git::head(dir).is_ok_and(|h| h == sha);
    let main = &repo.main_root;
    if is_at(main, &sha) {
        return Ok(BaseCheckout {
            path: main.clone(),
            rev: sha,
            note: None,
            live: true,
            _lock: None,
        });
    }
    let path = worktree_path(repo)?.with_file_name(format!("{}-assay-base", repo.name));
    let there = || path.join(".git").exists();
    let dir = repo.hall.root.join("slots");
    std::fs::create_dir_all(&dir)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("base.lock"))?;
    lock.lock_shared()?;
    if !(there() && at(&path)) {
        lock.unlock()?;
        // While another run reads it, it stays at the commit that run
        // started from, and this one reads the same.
        if lock.try_lock().is_ok() {
            checkout_at(repo, &path, &sha)?;
            lock.unlock()?;
        }
        lock.lock_shared()?;
        if !there() {
            return Err(HallError::new(
                ErrorCode::CommandFailed,
                format!("{} could not be made", paths::display(&path)),
            ));
        }
    }
    // Another run may have held it at an older commit.
    let rev = git::head(&path)?;
    let note = (rev != sha).then(|| {
        format!(
            "planned from commit {}, not {base}'s latest {}: another planning run was \
             reading it",
            short(&rev),
            short(&sha)
        )
    });
    Ok(BaseCheckout {
        path: paths::normalize(&path),
        rev,
        note,
        live: false,
        _lock: Some(lock),
    })
}

/// Checks out `sha` for an item's review: its own worktree,
/// `<assay_dir>/<repo>-review-<id>`, so reviews run side by side. The
/// item's lease keeps it to one review at a time.
pub fn checkout_review(repo: &Repo, item: crate::item::ItemId, sha: &str) -> Result<Checkout> {
    let p = worktree_path(repo)?;
    let path = p.with_file_name(format!("{}-review-{item}", repo.name));
    Ok(Checkout {
        path: checkout_at(repo, &path, sha)?,
        _lock: None,
    })
}

/// Removes an item's review checkout once its verdict is recorded.
pub fn remove_review_checkout(repo: &Repo, item: crate::item::ItemId) {
    // A setting that doesn't resolve made no checkout to remove.
    let Ok(p) = worktree_path(repo) else {
        return;
    };
    let path = p.with_file_name(format!("{}-review-{item}", repo.name));
    if path.exists() {
        let _ = git::run(
            &repo.main_root,
            &["worktree", "remove", "--force", &path.to_string_lossy()],
        );
    }
}

/// Checks out `sha` (detached) in the worktree at `path`, creating it when
/// needed. Tracked changes and untracked files from an earlier run are
/// discarded; ignored files (build caches) are kept.
fn checkout_at(repo: &Repo, path: &Path, sha: &str) -> Result<PathBuf> {
    let norm = paths::normalize(path);
    let known = git::worktrees(&repo.main_root)?
        .iter()
        .any(|w| w.path == norm);
    if known && path.join(".git").exists() {
        git::run(path, &["checkout", "-q", "--detach", "-f", sha])?;
        git::run(path, &["clean", "-fdq"])?;
        return Ok(norm);
    }
    // A worktree whose directory is gone, or a stale registration.
    let _ = git::run(&repo.main_root, &["worktree", "prune"]);
    if path.exists() && !is_empty_dir(path) {
        return Err(HallError::new(
            ErrorCode::CommandFailed,
            format!(
                "{} exists and is not one of this repo's assay worktrees",
                paths::display(path)
            ),
        )
        .next([format!(
            "move {} away, then run the assayer again",
            paths::display(path)
        )]));
    }
    let p = path.to_string_lossy().into_owned();
    git::run(
        &repo.main_root,
        &["worktree", "add", "-q", "--detach", &p, sha],
    )?;
    Ok(paths::normalize(path))
}

fn is_empty_dir(p: &Path) -> bool {
    std::fs::read_dir(p)
        .map(|mut d| d.next().is_none())
        .unwrap_or(false)
}

#[cfg(test)]
mod lease_tests {
    use super::*;

    #[test]
    fn a_slow_gate_gets_a_lease_longer_than_itself() {
        let c = crate::config::Config::parse("gates = [{ cmd = 'cargo test', timeout = '2h' }]\n")
            .unwrap();
        assert!(lease_ttl_for(&c).as_secs() > 7200);
        assert!(lease_ttl_for(&crate::config::Config::default()).as_secs() < 7200);
    }

    #[test]
    fn the_verifier_adds_its_time_to_the_lease() {
        let off = lease_ttl_for(&crate::config::Config::default());
        let on = crate::config::Config::parse("verify = 'sonnet'\n").unwrap();
        assert_eq!(
            lease_ttl_for(&on).as_secs() - off.as_secs(),
            verify::TIMEOUT_SECS as i64
        );
    }
}

#[cfg(test)]
mod path_tests {
    use super::*;

    /// A main checkout `<base>/app` with its `.git`, at canonical paths.
    fn main_checkout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(d.path()).unwrap();
        let main = base.join("app");
        std::fs::create_dir_all(main.join(".git")).unwrap();
        (d, base, main)
    }

    fn resolve(setting: &str, main: &Path, home: Option<&Path>) -> Result<PathBuf> {
        resolve_assay_dir(setting, main, &main.join(".git"), "app", home)
    }

    #[test]
    fn the_default_is_the_main_checkouts_parent_as_before() {
        let (_d, base, main) = main_checkout();
        let dir = resolve("..", &main, None).unwrap();
        assert_eq!(dir, base);
        // What the path was before `assay_dir`.
        let before = main.parent().unwrap_or(&main).join("app-assay");
        assert_eq!(dir.join("app-assay"), before);
    }

    #[test]
    fn the_default_for_a_main_checkout_at_the_filesystem_root_is_the_root() {
        let (_d, base, _) = main_checkout();
        let root = base.ancestors().last().unwrap().to_path_buf();
        let dir = resolve_assay_dir("..", &root, &root.join(".git"), "repo", None).unwrap();
        // Before `assay_dir`: `main_root.parent().unwrap_or(&main_root)`.
        assert_eq!(dir, root.parent().unwrap_or(&root));
    }

    #[test]
    fn a_relative_dir_is_taken_from_the_main_checkout_and_fills_repo() {
        let (_d, base, main) = main_checkout();
        assert_eq!(
            resolve("../.worktrees/{repo}", &main, None).unwrap(),
            base.join(".worktrees").join("app")
        );
        assert_eq!(
            resolve(".worktrees", &main, None).unwrap(),
            main.join(".worktrees"),
            "inside the main checkout is allowed"
        );
    }

    #[test]
    fn an_absolute_dir_is_used_as_it_is() {
        let (_d, _, main) = main_checkout();
        let (_o, other, _) = main_checkout();
        let setting = other.join("checkouts").to_string_lossy().into_owned();
        assert_eq!(
            resolve(&setting, &main, None).unwrap(),
            other.join("checkouts")
        );
    }

    #[test]
    fn a_tilde_is_the_home_directory() {
        let (_d, _, main) = main_checkout();
        let (_h, home, _) = main_checkout();
        assert_eq!(
            resolve("~/.worktrees/{repo}", &main, Some(&home)).unwrap(),
            home.join(".worktrees").join("app")
        );
        assert_eq!(resolve("~", &main, Some(&home)).unwrap(), home);
        let e = resolve("~/x", &main, None).unwrap_err();
        assert_eq!(e.code, ErrorCode::Usage);
        assert!(e.message.contains("no home directory"), "{}", e.message);
    }

    #[cfg(windows)]
    #[test]
    fn windows_separators_work_too() {
        let (_d, base, main) = main_checkout();
        let (_h, home, _) = main_checkout();
        assert_eq!(
            resolve(r"..\.worktrees\{repo}", &main, None).unwrap(),
            base.join(".worktrees").join("app")
        );
        assert_eq!(
            resolve(r"~\.worktrees", &main, Some(&home)).unwrap(),
            home.join(".worktrees")
        );
    }

    #[test]
    fn a_dir_inside_the_git_directory_is_refused() {
        let (_d, _, main) = main_checkout();
        for setting in [".git", ".git/hallmark/assay", "./.git/../.git/x"] {
            let e = resolve(setting, &main, None).unwrap_err();
            assert_eq!(e.code, ErrorCode::Usage, "{setting}");
            assert!(
                e.message.contains("inside the git directory"),
                "{setting}: {}",
                e.message
            );
        }
    }
}
