//! The backlog (ADR 0068): items that have a story but no branch yet, the
//! order they start in, and where each one starts from. Where an item starts
//! is decided here, in code, when it starts: no model run, and nothing kept
//! from the plan that may have gone stale since.

use std::collections::HashMap;

use crate::error::Result;
use crate::gh::GhPr;
use crate::git;
use crate::index::Index;
use crate::item::{Item, ItemId, State};
use crate::repo::Repo;

/// `now` before `next` before `later`; no priority counts as `next`.
fn rank(priority: Option<&str>) -> u8 {
    match priority {
        Some("now") => 0,
        Some("later") => 2,
        _ => 1,
    }
}

/// The backlog in the order it starts: by priority, then oldest first.
pub fn ordered(items: &[Item]) -> Vec<&Item> {
    let mut v: Vec<&Item> = items.iter().filter(|i| i.state == State::Backlog).collect();
    v.sort_by_key(|i| (rank(i.priority.as_deref()), i.id));
    v
}

/// The items that count against `[plan] wip`: in development or waiting for
/// you. A parallel part counts with its parent.
pub fn in_progress(items: &[Item]) -> Vec<&Item> {
    items
        .iter()
        .filter(|i| {
            matches!(i.state, State::Development | State::AwaitingYou) && i.parent.is_none()
        })
        .collect()
}

/// Where an item it waits for is.
#[derive(Debug, Clone, PartialEq)]
enum Dep {
    /// Nothing more comes from it, and why.
    Over(String),
    /// Its PR is open at the commit Hallmark reviewed: a branch can start
    /// from this one.
    Stack { branch: String, url: String },
    /// Not there yet, and why.
    Waits(String),
}

/// Where a backlog item starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The item whose open PR the new branch stacks on, and its branch.
    pub stack: Option<(ItemId, String)>,
    pub reason: String,
}

/// An item that isn't ready to be built on, and why.
pub type Blocker = (ItemId, String);

/// The items `item` still waits for, from what the index knows: a shipped
/// PR counts until it ends. For lists: no network.
pub fn waits_for(ix: &Index, item: &Item) -> Vec<ItemId> {
    let open = |id: &ItemId| matches!(ix.item(*id), Ok(Some(d)) if over(&d).is_none());
    item.after.iter().copied().filter(open).collect()
}

/// Why nothing more comes from this item, if so, as far as its journal says.
fn over(d: &Item) -> Option<String> {
    let id = d.id;
    let has_pr = d.pr_url.as_deref().is_some_and(|u| u.contains("/pull/"));
    match d.state {
        State::Dropped => Some(format!("{id} was dropped")),
        State::Closed if d.merged.is_some() || d.delivered.as_deref() == Some("merged") => {
            Some(format!("{id} is merged"))
        }
        State::Closed if d.delivered.is_some() => Some(format!("{id}'s PR was closed")),
        State::Closed if !has_pr => Some(format!("{id} is closed")),
        _ => None,
    }
}

/// The branch to stack on, when `item`'s PR is open in this repository, still
/// at the commit Hallmark reviewed, and the local branch is there too: the
/// rules a stacked change is reviewed under were then reviewed themselves.
pub fn stack_on(repo: &Repo, item: &Item, pr: &GhPr) -> Option<String> {
    let tip = git::rev(&repo.main_root, &format!("refs/heads/{}", item.branch));
    stackable(item, pr, tip.as_deref()).then(|| item.branch.clone())
}

fn stackable(item: &Item, pr: &GhPr, tip: Option<&str>) -> bool {
    pr.state == "OPEN"
        && !pr.cross_repo
        && !pr.head_oid.is_empty()
        && item.hallmark_sha.as_deref() == Some(pr.head_oid.as_str())
        && tip == Some(pr.head_oid.as_str())
}

/// Reads a shipped item's PR as GitHub has it now. `base` is the
/// repository's configured base.
fn from_pr(d: &Item, pr: &GhPr, tip: Option<&str>, base: &str) -> Dep {
    let id = d.id;
    match pr.state.as_str() {
        "MERGED" => Dep::Over(format!("{id} is merged")),
        "CLOSED" => Dep::Over(format!("{id}'s PR was closed")),
        // Someone pointed the PR at another branch: it no longer goes where
        // this item goes, so there is nothing to stack on or wait for.
        _ if !pr.base.is_empty() && pr.base != d.base && pr.base != base => {
            Dep::Over(format!("{id}'s PR now targets {}", pr.base))
        }
        _ if stackable(d, pr, tip) => Dep::Stack {
            branch: d.branch.clone(),
            url: pr.url.clone(),
        },
        _ => Dep::Waits(format!(
            "its PR {} is not at the commit Hallmark reviewed",
            pr.url
        )),
    }
}

/// Looks up what items wait for, each one once.
pub struct Lookup<'a> {
    repo: &'a Repo,
    ix: Index,
    seen: HashMap<ItemId, Dep>,
}

impl<'a> Lookup<'a> {
    pub fn new(repo: &'a Repo) -> Result<Lookup<'a>> {
        Ok(Lookup {
            repo,
            ix: repo.index()?,
            seen: HashMap::new(),
        })
    }

    fn dep(&mut self, id: ItemId) -> Result<Dep> {
        if let Some(d) = self.seen.get(&id) {
            return Ok(d.clone());
        }
        let dep = self.read(id)?;
        self.seen.insert(id, dep.clone());
        Ok(dep)
    }

    fn read(&self, id: ItemId) -> Result<Dep> {
        let Some(d) = self.ix.item(id)? else {
            return Ok(Dep::Over(format!("{id} is gone")));
        };
        if let Some(why) = over(&d) {
            return Ok(Dep::Over(why));
        }
        let (State::Closed, Some(url)) = (d.state, &d.pr_url) else {
            return Ok(Dep::Waits(format!("it is in {}", d.state)));
        };
        Ok(match crate::gh::pr(&self.repo.main_root, url) {
            Ok(pr) => {
                let tip = git::rev(&self.repo.main_root, &format!("refs/heads/{}", d.branch));
                from_pr(&d, &pr, tip.as_deref(), &self.repo.config.base)
            }
            Err(e) => Dep::Waits(format!("its PR can't be read: {}", e.message)),
        })
    }

    /// Where `item` starts, or what it still waits for.
    pub fn start(&mut self, item: &Item) -> Result<std::result::Result<Start, Vec<Blocker>>> {
        let deps = item
            .after
            .iter()
            .map(|id| Ok((*id, self.dep(*id)?)))
            .collect::<Result<Vec<_>>>()?;
        let root = &self.repo.main_root;
        let holds = |upper: &str, lower: &str| {
            git::ok(root, &["merge-base", "--is-ancestor", lower, upper])
        };
        Ok(choose(&deps, &self.repo.config.base, holds))
    }
}

/// `holds(upper, lower)`: whether branch `upper` has everything on `lower`.
fn choose(
    deps: &[(ItemId, Dep)],
    base: &str,
    holds: impl Fn(&str, &str) -> bool,
) -> std::result::Result<Start, Vec<Blocker>> {
    let mut waits: Vec<Blocker> = Vec::new();
    let mut open: Vec<(ItemId, &str, &str)> = Vec::new();
    let mut over: Vec<&str> = Vec::new();
    for (id, d) in deps {
        match d {
            Dep::Waits(why) => waits.push((*id, why.clone())),
            Dep::Stack { branch, url } => open.push((*id, branch, url)),
            Dep::Over(why) => over.push(why),
        }
    }
    if !waits.is_empty() {
        return Err(waits);
    }
    if open.is_empty() {
        let why = match over.as_slice() {
            [] => "it waits for nothing".to_string(),
            _ => over.join(", "),
        };
        return Ok(Start {
            stack: None,
            reason: format!("from the latest {base}: {why}"),
        });
    }
    // A branch has one parent: with several open PRs, the one that already
    // holds the others (a stack's top) will do.
    let top = open
        .iter()
        .find(|(_, b, _)| open.iter().all(|(_, o, _)| o == b || holds(b, o)));
    match top {
        Some((id, branch, url)) => Ok(Start {
            stack: Some((*id, branch.to_string())),
            reason: format!("stacked on {id}: its PR {url} is still open"),
        }),
        None => Err(open
            .iter()
            .map(|(id, _, url)| {
                let why = format!("its PR {url} is open, and a branch can stack on only one");
                (*id, why)
            })
            .collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Body, Event, fold};

    fn item(n: u32, state: State, priority: &str) -> Item {
        let e = Event::new(
            "dev",
            Some(ItemId(n)),
            Body::Created {
                title: "t".into(),
                branch: "b".into(),
                worktree: String::new(),
                base: "main".into(),
                issue: None,
                request: None,
                adopted: false,
                parent: None,
                follow_up: None,
                pr_url: None,
                pr_head: None,
                own_worktree: None,
                criteria: Vec::new(),
                backlog: None,
            },
        );
        let mut i = fold(ItemId(n), &[e]).unwrap();
        i.state = state;
        i.priority = (!priority.is_empty()).then(|| priority.to_string());
        i
    }

    fn shipped() -> Item {
        let mut i = item(1, State::Closed, "");
        i.pr_url = Some("https://x/pull/7".into());
        i.hallmark_sha = Some("abc".into());
        i
    }

    fn pr(state: &str, base: &str, head: &str) -> GhPr {
        serde_json::from_value(serde_json::json!({
            "number": 7, "title": "t", "url": "https://x/pull/7", "state": state,
            "baseRefName": base, "headRefOid": head
        }))
        .unwrap()
    }

    #[test]
    fn the_backlog_starts_by_priority_then_age() {
        let items = [
            item(1, State::Backlog, "later"),
            item(2, State::Backlog, ""),
            item(3, State::Backlog, "next"),
            item(4, State::Backlog, "now"),
            item(5, State::Development, "now"),
        ];
        let ids: Vec<u32> = ordered(&items).iter().map(|i| i.id.0).collect();
        assert_eq!(ids, [4, 2, 3, 1]);
    }

    #[test]
    fn parts_and_items_past_development_do_not_count_as_in_progress() {
        let mut part = item(4, State::Development, "");
        part.parent = Some(ItemId(1));
        let items = [
            item(1, State::Development, ""),
            item(2, State::AwaitingYou, ""),
            item(3, State::Review, ""),
            part,
            item(5, State::Backlog, ""),
        ];
        let ids: Vec<u32> = in_progress(&items).iter().map(|i| i.id.0).collect();
        assert_eq!(ids, [1, 2]);
    }

    #[test]
    fn a_pr_is_stacked_on_only_at_the_reviewed_commit() {
        let d = shipped();
        let read = |p: &GhPr, tip| from_pr(&d, p, tip, "main");
        let open = pr("OPEN", "main", "abc");
        assert!(matches!(read(&open, Some("abc")), Dep::Stack { .. }));
        assert!(matches!(read(&open, Some("other")), Dep::Waits(_)));
        assert!(matches!(read(&open, None), Dep::Waits(_)));
        let moved = pr("OPEN", "main", "def");
        assert!(matches!(read(&moved, Some("def")), Dep::Waits(_)));
        let mut fork = pr("OPEN", "main", "abc");
        fork.cross_repo = true;
        assert!(matches!(read(&fork, Some("abc")), Dep::Waits(_)));
    }

    #[test]
    fn a_pr_that_merged_closed_or_went_elsewhere_is_over() {
        let mut d = shipped();
        for p in [
            pr("MERGED", "main", "abc"),
            pr("CLOSED", "main", "abc"),
            pr("OPEN", "release", "abc"),
        ] {
            assert!(matches!(from_pr(&d, &p, Some("abc"), "main"), Dep::Over(_)));
        }
        // Retargeted to the base once the PR below it merged: still a stack.
        d.base = "hm/below".into();
        let up = pr("OPEN", "main", "abc");
        assert!(matches!(
            from_pr(&d, &up, Some("abc"), "main"),
            Dep::Stack { .. }
        ));
    }

    #[test]
    fn the_journal_alone_says_when_an_item_is_over() {
        assert!(over(&shipped()).is_none());
        for edit in [
            |i: &mut Item| i.delivered = Some("merged".into()),
            |i: &mut Item| i.delivered = Some("closed".into()),
            |i: &mut Item| i.merged = Some("abc".into()),
            |i: &mut Item| i.pr_url = None,
            |i: &mut Item| i.state = State::Dropped,
        ] {
            let mut i = shipped();
            edit(&mut i);
            assert!(over(&i).is_some());
        }
        assert!(over(&item(1, State::Review, "")).is_none());
        assert!(over(&item(1, State::Backlog, "")).is_none());
    }

    #[test]
    fn several_open_prs_stack_only_on_one_that_holds_the_others() {
        let on = |b: &str| Dep::Stack {
            branch: b.into(),
            url: format!("https://x/{b}"),
        };
        let deps = [
            (ItemId(1), on("low")),
            (ItemId(2), on("top")),
            (ItemId(3), Dep::Over("H-0003 is merged".into())),
        ];
        let s = choose(&deps, "main", |u, l| (u, l) == ("top", "low")).unwrap();
        assert_eq!(s.stack, Some((ItemId(2), "top".into())));
        let blocked = choose(&deps, "main", |_, _| false).unwrap_err();
        let ids: Vec<u32> = blocked.iter().map(|b| b.0.0).collect();
        assert_eq!(ids, [1, 2]);
        // One that isn't ready holds the item, whatever the others say.
        let deps = [(ItemId(1), on("low")), (ItemId(2), Dep::Waits("w".into()))];
        let blocked = choose(&deps, "main", |_, _| true).unwrap_err();
        assert_eq!(blocked, [(ItemId(2), "w".to_string())]);
    }
}
