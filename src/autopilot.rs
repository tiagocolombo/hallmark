//! Autopilot (ADR 0084): on a project whose level is `autopilot`, the daemon
//! starts the backlog by itself, one item a tick, within `[plan] wip`. A
//! script: no model run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::backlog;
use crate::commands::init::{Autopilot, Registry};
use crate::commands::start;
use crate::error::Result;
use crate::item::ItemId;
use crate::repo::Repo;
use crate::worker::{Progress, WorkerCtx};

/// The actor of what the daemon starts.
pub const ACTOR: &str = "autopilot";

/// How long after a look that started nothing the next one is: it may ask
/// GitHub about the PRs the backlog waits for.
const AGAIN: Duration = Duration::from_secs(60);

/// When each repository was last looked at in vain.
type Looked = Mutex<BTreeMap<PathBuf, Instant>>;

static LOOKED: Looked = Mutex::new(BTreeMap::new());

/// Where each repository's next look begins: behind the items that just failed.
static AFTER: Resume = Mutex::new(BTreeMap::new());

type Resume = Mutex<BTreeMap<PathBuf, ItemId>>;

/// The project's level, read from the registry each time, so a change needs
/// no restart. A repository that isn't registered is on `assisted`.
pub fn level(repo: &Repo) -> Autopilot {
    Registry::load()
        .by_path(&repo.main_root)
        .map(|r| r.autopilot)
        .unwrap_or_else(Autopilot::unrecorded)
}

pub fn tick(ctx: &WorkerCtx) -> Result<Progress> {
    let repo = ctx.repo;
    if level(repo) != Autopilot::Autopilot {
        return Ok(Progress::Idle);
    }
    // What the index knows first: a full or empty board costs nothing more.
    let items = repo.index()?.items(false)?;
    let wip = repo.config.plan.wip as usize;
    if (wip > 0 && backlog::in_progress(&items).len() >= wip)
        || !backlog::ordered(&items).iter().any(|i| i.hold.is_none())
    {
        return Ok(Progress::Idle);
    }
    look(&LOOKED, &repo.main_root, Instant::now, || {
        carry(&AFTER, &repo.main_root, |after| {
            start::on_autopilot(repo, after)
        })
    })
}

/// Runs `go` with the resume point kept for `repo` in `kept`, and keeps what
/// it leaves behind for the next look.
fn carry<T>(kept: &Resume, repo: &Path, go: impl FnOnce(&mut Option<ItemId>) -> T) -> T {
    let mut after = kept.lock().ok().and_then(|m| m.get(repo).copied());
    let found = go(&mut after);
    if let Ok(mut m) = kept.lock() {
        match after {
            Some(id) => m.insert(repo.to_path_buf(), id),
            None => m.remove(repo),
        };
    }
    found
}

/// Runs `start` unless a look at `repo` started nothing less than [`AGAIN`]
/// ago. A look that fails started nothing too. The wait counts from when the
/// look ended, so a slow failure isn't retried at once.
fn look(
    looked: &Looked,
    repo: &Path,
    clock: impl Fn() -> Instant,
    start: impl FnOnce() -> Result<Option<(String, bool)>>,
) -> Result<Progress> {
    let lately = looked.lock().is_ok_and(|m| {
        m.get(repo)
            .is_some_and(|t| clock().saturating_duration_since(*t) < AGAIN)
    });
    if lately {
        return Ok(Progress::Idle);
    }
    let found = start();
    if !matches!(&found, Ok(Some((_, true))))
        && let Ok(mut m) = looked.lock()
    {
        m.insert(repo.to_path_buf(), clock());
    }
    Ok(match found? {
        Some((what, _)) => Progress::worked(what),
        None => Progress::Idle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{ErrorCode, HallError};

    /// Whether a look `after` the first one, which found `first`, runs.
    fn looks_again(first: Result<Option<(String, bool)>>, after: Duration) -> bool {
        let looked = Looked::default();
        let repo = Path::new("repo");
        let t = Instant::now();
        let _ = look(&looked, repo, || t, || first);
        let mut ran = false;
        look(
            &looked,
            repo,
            || t + after,
            || {
                ran = true;
                Ok(None)
            },
        )
        .unwrap();
        ran
    }

    #[test]
    fn the_resume_point_is_carried_between_looks_and_a_start_clears_it() {
        let kept = Resume::default();
        let repo = Path::new("repo");
        carry(&kept, repo, |after| {
            assert_eq!(*after, None);
            *after = Some(ItemId(3));
        });
        carry(&kept, repo, |after| {
            assert_eq!(*after, Some(ItemId(3)));
            *after = None;
        });
        carry(&kept, repo, |after| assert_eq!(*after, None));
        assert!(kept.lock().unwrap().is_empty());
    }

    #[test]
    fn the_minute_counts_from_the_end_of_a_slow_look() {
        let looked = Looked::default();
        let repo = Path::new("repo");
        let t = Instant::now();
        let now = std::cell::Cell::new(t);
        let clock = || now.get();
        let _ = look(&looked, repo, clock, || {
            now.set(t + Duration::from_secs(90));
            Ok(None)
        });
        now.set(t + Duration::from_secs(91));
        look(&looked, repo, clock, || panic!("retried at once")).unwrap();
    }

    #[test]
    fn a_look_that_started_nothing_waits_a_minute() {
        let soon = Duration::from_millis(59_999);
        let minute = Duration::from_secs(60);
        let nothing = || Ok(None);
        let held = || Ok(Some(("held".to_string(), false)));
        let failed = || Err(HallError::new(ErrorCode::CommandFailed, "no"));
        for first in [nothing, held, failed] {
            assert!(!looks_again(first(), soon));
            assert!(looks_again(first(), minute));
        }
        let started = Ok(Some(("started".to_string(), true)));
        assert!(looks_again(started, Duration::ZERO));
    }
}
