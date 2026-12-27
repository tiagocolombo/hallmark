//! Autopilot (ADR 0084): on a project whose level is `autopilot`, the daemon
//! starts the backlog by itself, one item a tick, within `[plan] wip`. A
//! script: no model run.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::backlog;
use crate::commands::init::{Autopilot, Registry};
use crate::commands::start;
use crate::error::Result;
use crate::repo::Repo;
use crate::worker::{Progress, WorkerCtx};

/// The actor of what the daemon starts.
pub const ACTOR: &str = "autopilot";

/// How long after a look that started nothing the next one is: it may ask
/// GitHub about the PRs the backlog waits for.
const AGAIN: Duration = Duration::from_secs(60);

/// When each repository was last looked at in vain.
static LOOKED: Mutex<Option<HashMap<PathBuf, Instant>>> = Mutex::new(None);

/// The project's level, read from the registry each time, so a change needs
/// no restart. A repository that isn't registered is on `assisted`.
pub fn level(repo: &Repo) -> Autopilot {
    Registry::load()
        .by_path(&repo.main_root)
        .map(|r| r.autopilot)
        .unwrap_or_default()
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
        || looked_lately(repo)
    {
        return Ok(Progress::Idle);
    }
    let progress = start::on_autopilot(repo)?;
    if !matches!(&progress, Some((_, true))) {
        looked(repo);
    }
    Ok(match progress {
        Some((what, _)) => Progress::worked(what),
        None => Progress::Idle,
    })
}

fn looked_lately(repo: &Repo) -> bool {
    LOOKED.lock().is_ok_and(|m| {
        m.as_ref()
            .and_then(|m| m.get(&repo.main_root))
            .is_some_and(|t| t.elapsed() < AGAIN)
    })
}

fn looked(repo: &Repo) {
    if let Ok(mut m) = LOOKED.lock() {
        m.get_or_insert_default()
            .insert(repo.main_root.clone(), Instant::now());
    }
}
