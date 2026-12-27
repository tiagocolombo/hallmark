//! The sweeper (ADR 0040): removes the worktree of each item that is done
//! with it, so they don't pile up.
//!
//! An item is done with its worktree once it shipped and nothing can send it
//! back to development: its PR merged or closed (`delivered`), or it closed
//! without a PR for the Delivery office to watch. While the PR is open the
//! worktree stays, because a rebase, review comments or red CI reopen the
//! item there. The branch and the journal stay; the Library and the journal
//! live in the git common dir, never in a worktree.
//!
//! It runs `git worktree remove` without `--force`, so a worktree with
//! uncommitted or untracked changes is kept and said once in the live log; it
//! is tried again after half an hour. Only checkouts Hallmark made are swept:
//! one the user made and adopted is theirs.
//! It never removes the main checkout, a worktree that has another branch,
//! or one a live item still uses (an adopted branch). Parts merged into their
//! parent and dropped items are left to `hall merge` and `hall drop`, which
//! honour `--keep-worktree`.
//!
//! With `sweep_branches` (ADR 0091) it also moves the branch of each item
//! that is over, dropped items and merged parts too, to
//! `refs/hallmark/items/<id>`, and records `branch_swept`: one branch per
//! tick, the item whose worktree that tick removed first, then the oldest.
//! Only branches Hallmark made, never one a worktree has checked out or that
//! an open item uses as its branch or base, and never one a later item took
//! over. The delete is a compare-and-swap on the tip the ref saved.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::event::{Body, Event};
use crate::git;
use crate::item::{Item, ItemId, State};
use crate::paths;
use crate::repo::Repo;
use crate::worker::{Progress, WorkerCtx};

pub const ACTOR: &str = "sweeper";

/// Worktrees the sweeper couldn't remove, with why, so each is said once.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    noted: BTreeMap<String, String>,
    /// When each kept worktree was last tried (unix seconds): git scans the
    /// whole checkout before it refuses, so a kept one is retried only after
    /// [`RETRY_AFTER`].
    #[serde(default)]
    tried: BTreeMap<String, i64>,
}

/// How long a kept worktree waits before the next attempt, in seconds.
const RETRY_AFTER: i64 = 30 * 60;

impl Kept {
    fn path(repo: &Repo) -> PathBuf {
        repo.hall.root.join("sweeper.json")
    }

    fn load(repo: &Repo) -> Kept {
        std::fs::read_to_string(Self::path(repo))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Records a failed attempt at `key`, saying `what` in the live log the
    /// first time `why` is new.
    fn note(&mut self, repo: &Repo, key: String, now: i64, why: String, what: &str) {
        self.tried.insert(key.clone(), now);
        if self.noted.get(&key) != Some(&why) {
            repo.hall.live(what);
            self.noted.insert(key, why);
        }
    }

    fn save(&self, repo: &Repo) {
        if let Ok(s) = serde_json::to_string(self) {
            let _ = std::fs::write(Self::path(repo), s);
        }
    }
}

/// A shipped item that nothing can reopen: its PR merged or closed, or it
/// had no PR to watch. Parts and dropped items are not the sweeper's.
pub fn done_with_worktree(i: &Item) -> bool {
    i.state == State::Closed
        && i.parent.is_none()
        && i.own_worktree
        && !i.swept
        && !crate::delivery::is_watched(i)
}

/// The finished items whose worktree is still on disk, oldest first.
pub fn due(repo: &Repo, items: &[Item]) -> Vec<(Item, PathBuf)> {
    let live: Vec<PathBuf> = items
        .iter()
        .filter(|i| !i.state.is_terminal() || crate::delivery::is_watched(i))
        .map(|i| paths::normalize(Path::new(&i.worktree)))
        .collect();
    items
        .iter()
        .filter(|i| done_with_worktree(i))
        .filter_map(|i| {
            let wt = Path::new(&i.worktree);
            if !wt.is_dir() {
                return None;
            }
            let wt = paths::normalize(wt);
            (wt != repo.main_root && !live.contains(&wt)).then(|| (i.clone(), wt))
        })
        .collect()
}

pub fn tick(ctx: &WorkerCtx) -> Result<Progress> {
    let repo = ctx.repo;
    let items = repo.index()?.items(true)?;
    let due = due(repo, &items);
    let branches = repo.config.sweep_branches;
    if due.is_empty() && !branches {
        return Ok(Progress::Idle);
    }
    let mut kept = Kept::load(repo);
    let mut changed = false;
    let removed = remove_worktree(repo, due, &mut kept, &mut changed)?;
    // One branch per tick too: the item whose worktree just went, so both
    // events land in one pass; else, with no worktree to remove, the oldest.
    let moved = if !branches {
        None
    } else if let Some((item, _)) = &removed {
        move_branch(repo, &items, Some(item.id), &mut kept, &mut changed)?
    } else {
        move_branch(repo, &items, None, &mut kept, &mut changed)?
    };
    if changed {
        kept.save(repo);
    }
    let what = match (removed, moved) {
        (None, None) => return Ok(Progress::Idle),
        (Some((item, wt)), moved) => {
            let branch = match moved {
                Some((_, to)) => format!("moved to {to}"),
                None => "is kept".into(),
            };
            format!(
                "{} removed its worktree {}; branch {} {branch}",
                item.id,
                paths::display(&wt),
                item.branch
            )
        }
        (None, Some((item, to))) => format!("{} moved branch {} to {to}", item.id, item.branch),
    };
    repo.hall.live(&what);
    Ok(Progress::worked(what))
}

/// Removes the first due worktree that can go, and says once why any other
/// is kept. One removal per tick: removing a big worktree takes a while.
fn remove_worktree(
    repo: &Repo,
    due: Vec<(Item, PathBuf)>,
    kept: &mut Kept,
    changed: &mut bool,
) -> Result<Option<(Item, PathBuf)>> {
    if due.is_empty() {
        return Ok(None);
    }
    let worktrees = git::worktrees(&repo.main_root)?;
    for (item, wt) in due {
        let key = item.id.to_string();
        let now = jiff::Timestamp::now().as_second();
        if kept.tried.get(&key).is_some_and(|t| now - t < RETRY_AFTER) {
            continue;
        }
        // Only the item's own checkout: a path that now has another branch,
        // or isn't a worktree at all, isn't ours to remove.
        let ours = worktrees
            .iter()
            .any(|w| w.path == wt && w.branch.as_deref() == Some(item.branch.as_str()));
        let why = if !ours {
            Some(format!(
                "{} is not a worktree of {} any more",
                paths::display(&wt),
                item.branch
            ))
        } else {
            match git::run(
                &repo.main_root,
                &["worktree", "remove", &wt.to_string_lossy()],
            ) {
                Ok(_) => None,
                Err(e) => Some(e.message),
            }
        };
        if let Some(why) = why {
            let what = format!("{key}: kept its worktree {}: {why}", paths::display(&wt));
            kept.note(repo, key, now, why, &what);
            *changed = true;
            continue;
        }
        *changed |= kept.noted.remove(&key).is_some() | kept.tried.remove(&key).is_some();
        repo.hall.append_item(
            item.id,
            &Event::new(
                ACTOR,
                Some(item.id),
                Body::WorktreeRemoved {
                    path: paths::display(&wt),
                },
            ),
        )?;
        return Ok(Some((item, wt)));
    }
    Ok(None)
}

/// The ref an item's branch moves to: `refs/hallmark/items/H-0042`.
pub fn item_ref(id: ItemId) -> String {
    format!("{}{id}", git::ITEMS_REF)
}

/// An item whose branch the sweeper may move (ADR 0091): it is over (closed
/// with nothing to watch, or dropped; parts merged into their parent too),
/// Hallmark made the branch, the branch was never moved (one you bring back
/// is yours), and it isn't a base branch. The caller checks git: the branch
/// exists, no worktree has it, no open item uses it.
pub fn branch_due(i: &Item, base: &str) -> bool {
    i.state.is_terminal()
        && !crate::delivery::is_watched(i)
        && !i.adopted
        && i.branch_ref.is_none()
        && !i.branch.is_empty()
        && i.branch != base
        && i.branch != i.base
}

/// Moves one due branch to its item's ref and records `branch_swept`:
/// `only`'s, or else the oldest due one. Returns the item and the ref.
fn move_branch(
    repo: &Repo,
    items: &[Item],
    only: Option<ItemId>,
    kept: &mut Kept,
    changed: &mut bool,
) -> Result<Option<(Item, String)>> {
    let candidates: Vec<&Item> = items
        .iter()
        .filter(|i| only.is_none_or(|id| i.id == id))
        .filter(|i| branch_due(i, &repo.config.base))
        // The last item on a branch name owns it: a later item may have
        // adopted the same branch.
        .filter(|i| !items.iter().any(|o| o.id > i.id && o.branch == i.branch))
        .collect();
    if candidates.is_empty() {
        return Ok(None);
    }
    // Names an open item, or one whose PR is open, uses as its branch or
    // its base (a follow-up stacked on this branch).
    let in_use: Vec<&str> = items
        .iter()
        .filter(|i| !i.state.is_terminal() || crate::delivery::is_watched(i))
        .flat_map(|i| [i.branch.as_str(), i.base.as_str()])
        .collect();
    let refs = git::refs(&repo.main_root, &["refs/heads/", git::ITEMS_REF])?;
    let mut checked_out: Option<Vec<String>> = None;
    for item in candidates {
        let to = item_ref(item.id);
        let Some(tip) = refs.get(&format!("refs/heads/{}", item.branch)) else {
            // Moved, but hall stopped before the journal said so.
            if let Some(sha) = refs.get(&to) {
                record(repo, item, &to, sha)?;
                return Ok(Some((item.clone(), to)));
            }
            continue;
        };
        if in_use.contains(&item.branch.as_str()) {
            continue;
        }
        // `update-ref -d` doesn't refuse a checked-out branch: that worktree
        // would be left on an unborn branch.
        let checked_out = match &checked_out {
            Some(c) => c,
            None => checked_out.insert(
                git::worktrees(&repo.main_root)?
                    .into_iter()
                    .filter_map(|w| w.branch)
                    .collect(),
            ),
        };
        if checked_out.contains(&item.branch) {
            continue;
        }
        let key = format!("{}:branch", item.id);
        let now = jiff::Timestamp::now().as_second();
        if kept.tried.get(&key).is_some_and(|t| now - t < RETRY_AFTER) {
            continue;
        }
        if let Err(e) = git::move_branch(&repo.main_root, &item.branch, &to, tip) {
            let what = format!(
                "{}: kept its branch {}: {}",
                item.id, item.branch, e.message
            );
            kept.note(repo, key, now, e.message, &what);
            *changed = true;
            continue;
        }
        *changed |= kept.noted.remove(&key).is_some() | kept.tried.remove(&key).is_some();
        record(repo, item, &to, tip)?;
        return Ok(Some((item.clone(), to)));
    }
    Ok(None)
}

fn record(repo: &Repo, item: &Item, to: &str, sha: &str) -> Result<()> {
    repo.hall.append_item(
        item.id,
        &Event::new(
            ACTOR,
            Some(item.id),
            Body::BranchSwept {
                branch: item.branch.clone(),
                to: to.to_string(),
                sha: sha.to_string(),
            },
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(own: bool, swept: bool) -> Item {
        let e = Event::new(
            "you",
            Some(ItemId(1)),
            Body::Created {
                title: "t".into(),
                branch: "b".into(),
                worktree: "/tmp/w".into(),
                base: "main".into(),
                issue: None,
                request: None,
                adopted: !own,
                parent: None,
                follow_up: None,
                pr_url: None,
                pr_head: None,
                own_worktree: Some(own),
                criteria: vec![],
                backlog: None,
            },
        );
        let mut i = crate::event::fold(ItemId(1), &[e]).unwrap();
        i.state = State::Closed;
        i.swept = swept;
        i
    }

    #[test]
    fn only_unswept_worktrees_hallmark_made_are_due() {
        assert!(done_with_worktree(&closed(true, false)));
        assert!(!done_with_worktree(&closed(false, false)));
        assert!(!done_with_worktree(&closed(true, true)));
    }

    #[test]
    fn only_branches_hallmark_made_of_items_that_are_over_are_due() {
        // Closed with nothing to watch, dropped, or a part merged into its
        // parent: over.
        assert!(branch_due(&closed(true, false), "main"));
        let mut dropped = closed(true, false);
        dropped.state = State::Dropped;
        assert!(branch_due(&dropped, "main"));
        let mut part = closed(true, false);
        part.parent = Some(ItemId(9));
        assert!(branch_due(&part, "main"));

        // Still in the loop.
        let mut live = closed(true, false);
        live.state = State::Development;
        assert!(!branch_due(&live, "main"));
        // Its PR is open: the Delivery office may still reopen it.
        let mut watched = closed(true, false);
        watched.pr_url = Some("https://github.com/acme/app/pull/1".into());
        assert!(!branch_due(&watched, "main"));
        watched.delivered = Some("merged".into());
        assert!(branch_due(&watched, "main"));

        // An adopted branch is yours.
        assert!(!branch_due(&closed(false, false), "main"));
        // Moved once: a branch you brought back is yours too.
        let mut moved = closed(true, false);
        moved.branch_ref = Some("refs/hallmark/items/H-0001".into());
        assert!(!branch_due(&moved, "main"));
        // Never a base branch.
        assert!(!branch_due(&closed(true, false), "b"));
        let mut on_base = closed(true, false);
        on_base.base = "b".into();
        assert!(!branch_due(&on_base, "main"));
    }

    #[test]
    fn the_ref_is_named_by_the_item() {
        assert_eq!(item_ref(ItemId(42)), "refs/hallmark/items/H-0042");
    }
}
