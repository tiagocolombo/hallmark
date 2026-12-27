//! `hall start` and `hall next --start` (ADR 0068): a backlog item moves to
//! development and gets its branch and worktree, within `[plan] wip`.

use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use super::new::{checkout, fresh_start, shell_quote};
use super::{ItemView, next_for};
use crate::backlog::{self, Blocker, Lookup, Start};
use crate::cli::StartArgs;
use crate::error::{ErrorCode, HallError, Result};
use crate::event::Body;
use crate::item::{Item, ItemId, State};
use crate::journal::ev;
use crate::output::{Render, Response};
use crate::paths;
use crate::repo::{Repo, actor};

#[derive(Debug, Serialize, JsonSchema)]
pub struct StartOut {
    #[serde(flatten)]
    pub item: ItemView,
    /// False when the item was already in development.
    pub started: bool,
    /// The item whose open PR the branch stacks on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stacked_on: Option<ItemId>,
    /// Where the branch starts, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The command that opens Claude Code in the worktree.
    pub open: String,
}

/// What `hall next --start` returns when nothing can start.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NothingToStart {
    pub started: bool,
    /// The backlog items, each with what it waits for.
    pub waiting: Vec<Waiting>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Waiting {
    pub id: ItemId,
    pub waits_for: Vec<ItemId>,
}

/// The reply of `hall start` and `hall next --start`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum StartReply {
    Item(Box<StartOut>),
    Nothing(NothingToStart),
}

impl Render for StartReply {
    fn render(&self) -> String {
        match self {
            StartReply::Item(o) => {
                let verb = if o.started {
                    "Started"
                } else {
                    "Already started:"
                };
                let mut s = format!("{verb} {}.\n\n{}", o.item.id, o.item.render());
                if let Some(r) = &o.reason {
                    s.push_str(&format!("  start     {r}\n"));
                }
                s
            }
            StartReply::Nothing(n) if n.waiting.is_empty() => "The backlog is empty.\n".into(),
            StartReply::Nothing(n) => {
                let mut s = String::from("Nothing can start yet.\n");
                for w in &n.waiting {
                    let ids: Vec<String> = w.waits_for.iter().map(|i| i.to_string()).collect();
                    s.push_str(&format!("  {} waits for {}\n", w.id, ids.join(", ")));
                }
                s
            }
        }
    }
}

pub fn start(cwd: &Path, a: StartArgs) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    let item = repo.hall.load_item(a.id.parse()?)?;
    crate::repo::deny_fixer("start", item.id)?;
    if item.state != State::Backlog {
        return already(item);
    }
    // Refused before any network call when the limit is reached.
    room(&repo, a.force)?;
    let at = Lookup::new(&repo)?
        .start(&item)?
        .map_err(|b| waiting(item.id, &b))?;
    let (item, started) = begin(&repo, &item, &at, a.force)?;
    if !started {
        return already(item);
    }
    Ok(reply(item, Some(at)))
}

/// `hall next --start`: the first item that can start, by priority, then age.
pub fn next(repo: &Repo) -> Result<Response> {
    let items = repo.index()?.items(false)?;
    let backlog = backlog::ordered(&items);
    if !backlog.is_empty() {
        room(repo, false)?;
    }
    let mut lookup = Lookup::new(repo)?;
    let mut waiting = Vec::new();
    for item in backlog {
        match lookup.start(item)? {
            Err(b) => waiting.push(Waiting {
                id: item.id,
                waits_for: b.into_iter().map(|(id, _)| id).collect(),
            }),
            Ok(at) => {
                crate::repo::deny_fixer("next --start", item.id)?;
                // Taken by another session meanwhile: the next one.
                if let (item, true) = begin(repo, item, &at, false)? {
                    return Ok(reply(item, Some(at)));
                }
            }
        }
    }
    let next = vec![
        "hall status --open".to_string(),
        "hall new \"<request>\"".into(),
    ];
    let out = NothingToStart {
        started: false,
        waiting,
    };
    Ok(Response::new(StartReply::Nothing(out), next))
}

/// Starting twice is fine; an item past development isn't started again.
fn already(item: Item) -> Result<Response> {
    if item.state == State::Development {
        return Ok(reply(item, None));
    }
    Err(super::flow::wrong_state(
        &item,
        "only a backlog item can be started",
    ))
}

fn reply(item: Item, at: Option<Start>) -> Response {
    let mut next = vec![format!("cd {}", shell_quote(&item.worktree))];
    next.extend(next_for(&item));
    let out = StartOut {
        item: ItemView::from(&item),
        started: at.is_some(),
        stacked_on: at.as_ref().and_then(|a| a.stack.as_ref()).map(|s| s.0),
        reason: at.map(|a| a.reason),
        open: format!("cd {} && claude", shell_quote(&item.worktree)),
    };
    Response::new(StartReply::Item(Box::new(out)), next)
}

/// Errors when `[plan] wip` items are already in progress (0: no limit).
fn room(repo: &Repo, force: bool) -> Result<()> {
    let wip = repo.config.plan.wip as usize;
    if force || wip == 0 {
        return Ok(());
    }
    let items = repo.index()?.items(false)?;
    let busy = backlog::in_progress(&items);
    if busy.len() < wip {
        return Ok(());
    }
    let names: Vec<String> = busy
        .iter()
        .map(|i| format!("{} ({})", i.id, i.state))
        .collect();
    let mut next: Vec<String> = busy
        .iter()
        .take(3)
        .map(|i| format!("hall status {}", i.id))
        .collect();
    next.push("hall start <id> --force".into());
    next.push("hall config set plan.wip <n>".into());
    Err(HallError::new(
        ErrorCode::WipFull,
        format!(
            "{} in progress, and [plan] wip allows {wip}: {}",
            busy.len(),
            names.join(", ")
        ),
    )
    .next(next))
}

fn waiting(id: ItemId, blockers: &[Blocker]) -> HallError {
    let why: Vec<String> = blockers
        .iter()
        .map(|(d, why)| format!("{d} ({why})"))
        .collect();
    let mut next: Vec<String> = blockers
        .iter()
        .take(3)
        .map(|(d, _)| format!("hall status {d}"))
        .collect();
    next.push("hall next --start".into());
    HallError::new(
        ErrorCode::Waiting,
        format!("{id} waits for {}", why.join(", ")),
    )
    .next(next)
}

/// Makes the branch and worktree and records `started`. False when another
/// session started the item first.
fn begin(repo: &Repo, item: &Item, at: &Start, force: bool) -> Result<(Item, bool)> {
    let base = match &at.stack {
        Some((_, branch)) => branch.clone(),
        None => repo.config.base.clone(),
    };
    // Fetched before the lock: a slow network must not block it.
    let from = match &at.stack {
        Some((_, branch)) => Some(branch.clone()),
        None => fresh_start(repo, &base),
    };
    repo.hall.with_repo_lock(|| {
        let now = repo.hall.load_item(item.id)?;
        if now.state != State::Backlog {
            return Ok((now, false));
        }
        // Again under the lock: two starts at once can't both take the last place.
        room(repo, force)?;
        let (branch, worktree) =
            checkout(repo, item.id, &item.title, None, &base, from.as_deref())?;
        let e = ev(
            &actor(),
            Some(item.id),
            Body::Started {
                branch,
                worktree: paths::display(&worktree),
                base,
                stacked_on: at.stack.as_ref().map(|s| s.0),
                reason: at.reason.clone(),
            },
        );
        repo.hall.append_item(item.id, &e)?;
        Ok((repo.hall.refresh_item_json(item.id)?, true))
    })
}
