//! `hall start` and `hall next --start` (ADR 0068): a backlog item moves to
//! development and gets its branch and worktree, within `[plan] wip`.

use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use super::new::{branch_name, checkout, fresh_start, shell_quote};
use super::{ItemView, next_for};
use crate::backlog::{self, Blocker, Lookup, Start};
use crate::cli::StartArgs;
use crate::error::{ErrorCode, HallError, Result};
use crate::event::Body;
use crate::git;
use crate::item::{HoldKind, Item, ItemId, State};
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
    /// What to build: the item's request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// The acceptance criteria to build to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<String>,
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
                if let Some(r) = &o.request {
                    s.push_str(&format!("\nRequest:\n{r}\n"));
                }
                if !o.criteria.is_empty() {
                    s.push_str("\nAcceptance criteria:\n");
                    for c in &o.criteria {
                        s.push_str(&format!("- {c}\n"));
                    }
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
    crate::repo::deny_worker("start", item.id)?;
    if item.state != State::Backlog {
        return already(&repo, item);
    }
    // Refused before any network call when the limit is reached.
    room(&repo, a.force)?;
    let at = Lookup::new(&repo)?
        .start(&item)?
        .map_err(|b| waiting(item.id, &b))?;
    let (item, started) = begin(&repo, &item, &at, a.force, &actor())?;
    if !started {
        return already(&repo, item);
    }
    Ok(reply(&repo, item, Some(at)))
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
                crate::repo::deny_worker("next --start", item.id)?;
                // Taken by another session meanwhile: the next one.
                if let (item, true) = begin(repo, item, &at, false, &actor())? {
                    return Ok(reply(repo, item, Some(at)));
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

/// How many items whose start fails one look tries.
const TRIES: usize = 3;

/// [`next`] for the daemon (ADR 0084): what it did, and whether an item
/// started. None when nothing can start. An item whose branch is already
/// there is held with the reason and how to clear it, so the ones behind it
/// aren't stuck; held items are skipped. After any other failure the next
/// item is tried, [`TRIES`] at most: when one starts, the failure was the
/// failed item's own, and it is held too. When none does, it may hit every
/// item, such as a broken worktree command: nothing is held, and the first
/// error is returned. `after` then names the last one tried, and the next look
/// begins behind it, so items that always fail don't block the rest. Those
/// aren't held: what failed for all of them may since have been put right.
pub fn on_autopilot(repo: &Repo, after: &mut Option<ItemId>) -> Result<Option<(String, bool)>> {
    let who = crate::autopilot::ACTOR;
    let items = repo.index()?.items(false)?;
    let mut lookup = Lookup::new(repo)?;
    let mut failed: Vec<(ItemId, HallError)> = Vec::new();
    let mut queue = backlog::ordered(&items);
    let last = after.take();
    if let Some(i) = queue.iter().position(|item| Some(item.id) == last) {
        queue.rotate_left(i + 1);
    }
    for item in queue {
        if item.hold.is_some() {
            continue;
        }
        let Ok(at) = lookup.start(item)? else {
            continue;
        };
        match begin(repo, item, &at, false, who) {
            Ok((_, true)) => {
                let mut what = format!("{} started {}", item.id, at.reason);
                for (id, e) in &failed {
                    what.push_str(&format!("; {}", hold(repo, *id, e)?));
                }
                return Ok(Some((what, true)));
            }
            // Taken by a session meanwhile: the next one.
            Ok((_, false)) => {}
            Err(e) if e.code == ErrorCode::WipFull => break,
            // The one failure that is surely the item's own: see `checkout`.
            Err(e) if e.code == ErrorCode::WrongState => {
                return Ok(Some((hold(repo, item.id, &e)?, false)));
            }
            Err(e) => {
                failed.push((item.id, e));
                if failed.len() == TRIES {
                    break;
                }
            }
        }
    }
    *after = failed.last().map(|(id, _)| *id);
    match failed.into_iter().next() {
        Some((_, e)) => Err(e),
        None => Ok(None),
    }
}

/// Holds a backlog item the daemon couldn't start, and says what it did.
fn hold(repo: &Repo, id: ItemId, e: &HallError) -> Result<String> {
    let mut reason = format!("it couldn't start: {}", e.message);
    // Only a branch left behind comes with steps that clear it.
    if e.code == ErrorCode::WrongState {
        reason.push_str(&format!(". To clear it: {}", e.next.join("; ")));
    } else {
        reason.push_str(&format!(". Fix what it names, then run `hall retry {id}`"));
    }
    let what = format!("{id} held: {reason}");
    repo.hall.with_repo_lock(|| {
        // A session may have started it meanwhile.
        if repo.hall.load_item(id)?.state != State::Backlog {
            return Ok(());
        }
        let kind = HoldKind::Other;
        let actor = crate::autopilot::ACTOR;
        let held = ev(actor, Some(id), Body::Held { kind, reason });
        repo.hall.append_item(id, &held)?;
        Ok(())
    })?;
    Ok(what)
}

/// Starting twice is fine; an item past development isn't started again.
fn already(repo: &Repo, item: Item) -> Result<Response> {
    if item.state == State::Development {
        return Ok(reply(repo, item, None));
    }
    Err(super::flow::wrong_state(
        &item,
        "only a backlog item can be started",
    ))
}

fn reply(repo: &Repo, item: Item, at: Option<Start>) -> Response {
    let events = repo.hall.read_item(item.id).unwrap_or_default();
    let mut next = vec![format!("cd {}", shell_quote(&item.worktree))];
    next.extend(next_for(&item));
    let out = StartOut {
        item: ItemView::from(&item),
        started: at.is_some(),
        stacked_on: at.as_ref().and_then(|a| a.stack.as_ref()).map(|s| s.0),
        reason: at.map(|a| a.reason),
        open: format!("cd {} && claude", shell_quote(&item.worktree)),
        request: crate::event::request_of(&events),
        criteria: crate::event::criteria_of(&events),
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
fn begin(repo: &Repo, item: &Item, at: &Start, force: bool, who: &str) -> Result<(Item, bool)> {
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
        let name = branch_name(repo, item.id, &item.title);
        let existed = git::branch_exists(&repo.main_root, &name);
        let (branch, worktree) = checkout(repo, item.id, &item.title, None, &base, from.as_deref())
            .map_err(|e| {
                if existed {
                    left_behind(repo, item.id, &name, e)
                } else {
                    undo(repo, &name, from.as_deref());
                    e
                }
            })?;
        let e = ev(
            who,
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

/// The worktree on `branch`, if there is one.
fn worktree_of(repo: &Repo, branch: &str) -> Option<String> {
    git::worktrees(&repo.main_root)
        .unwrap_or_default()
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(branch))
        .map(|w| paths::display(&w.path))
}

/// Removes the branch and worktree a failed start made, so it can be run
/// again. A branch with commits of its own is kept.
fn undo(repo: &Repo, branch: &str, from: Option<&str>) {
    let root = &repo.main_root;
    let tip = format!("refs/heads/{branch}");
    let empty = [from.unwrap_or("HEAD"), "HEAD"]
        .iter()
        .any(|r| git::ok(root, &["merge-base", "--is-ancestor", &tip, r]));
    if !empty {
        return;
    }
    if let Some(w) = worktree_of(repo, branch) {
        let _ = git::run(root, &["worktree", "remove", "--force", &w]);
    }
    let _ = git::run(root, &["branch", "-D", "-q", branch]);
}

/// The item's branch is already there, say from a start that was killed:
/// how to clear it and start again.
fn left_behind(repo: &Repo, id: ItemId, branch: &str, e: HallError) -> HallError {
    let base = &repo.config.base;
    let mut next = vec![format!(
        "git log {base}..{branch} (keep any commits you want)"
    )];
    if let Some(w) = worktree_of(repo, branch) {
        next.push(format!("git worktree remove {}", shell_quote(&w)));
    }
    next.push(format!("git branch -D {branch}"));
    next.push(format!("hall start {id}"));
    HallError::new(e.code, e.message).next(next)
}
