//! What a fix run leaves uncommitted in an item's worktree, and whose it is
//! (ADR 0105).
//!
//! A run can end with edits it never committed: a timeout, a plan limit, a
//! crash, a refused report. They are the next run's to finish. A person's
//! edits aren't, until they release the item with `hall retry`.
//!
//! Around every run of the fixer role, `left.json` in the item's directory
//! holds what the run left, by content. A file that still has that content is
//! the run's; one that changed since is someone else's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::event::{Body, Event};
use crate::git;
use crate::item::Item;
use crate::repo::Repo;

/// Uncommitted files by path, with the git hash of their content; None for
/// one that is deleted or can't be read.
type Files = BTreeMap<String, Option<String>>;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    /// The run started and hasn't ended: Hallmark died with it if nothing
    /// holds the item now.
    running: bool,
    /// The review round it ran in.
    round: u32,
    /// New files that were there before the run, so not its own.
    others: Files,
    /// What it left uncommitted.
    left: Files,
}

/// The uncommitted files in a worktree.
#[derive(Debug, Default, PartialEq)]
pub struct Leftovers {
    /// The next run's to finish or undo.
    pub ours: Vec<String>,
    /// Tracked files someone else changed: never Hallmark's to commit.
    pub theirs: Vec<String>,
    /// The last run never ended.
    pub died: bool,
}

fn path(repo: &Repo, item: &Item) -> PathBuf {
    repo.hall.item_dir(item.id).join("left.json")
}

fn read(repo: &Repo, item: &Item) -> Record {
    std::fs::read_to_string(path(repo, item))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Written whole or not at all: a crash is what this file is for.
fn write(repo: &Repo, item: &Item, record: &Record) -> Result<()> {
    let to = path(repo, item);
    let tmp = to.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(record)?)?;
    std::fs::rename(&tmp, &to)?;
    Ok(())
}

fn snapshot(wt: &Path, files: Vec<String>) -> Files {
    files
        .into_iter()
        .map(|f| {
            let hash = git::run(wt, &["hash-object", "--no-filters", "--", &f]).ok();
            (f, hash.map(|h| h.trim().to_string()))
        })
        .collect()
}

/// Runs `run`, a fix run in the item's worktree, and records what it left.
pub fn around<T>(repo: &Repo, item: &Item, run: impl FnOnce() -> T) -> Result<T> {
    let wt = Path::new(&item.worktree);
    let ours = read(repo, item).left;
    let tracked = git::changed(wt, false)?;
    let mut others = snapshot(wt, git::changed(wt, true)?);
    others.retain(|f, hash| !tracked.contains(f) && ours.get(f) != Some(hash));
    let mut record = Record {
        running: true,
        round: item.round,
        others,
        left: ours,
    };
    write(repo, item, &record)?;
    let out = run();
    record.left = snapshot(wt, git::changed(wt, true)?);
    record
        .left
        .retain(|f, hash| record.others.get(f) != Some(hash));
    record.running = false;
    write(repo, item, &record)?;
    Ok(out)
}

/// Sorts the worktree's uncommitted files into the next run's and others'.
pub fn sort(repo: &Repo, item: &Item, events: &[Event]) -> Result<Leftovers> {
    let wt = Path::new(&item.worktree);
    let record = read(repo, item);
    let died = record.running && record.round == item.round;
    let tracked = git::changed(wt, false)?;
    let released = just_released(events);
    let mut sorted = Leftovers {
        died,
        ..Default::default()
    };
    for (file, hash) in snapshot(wt, git::changed(wt, true)?) {
        let known = record.left.get(&file) == Some(&hash);
        let is_tracked = tracked.contains(&file);
        let since_it_died = died && record.others.get(&file) != Some(&hash);
        if known || since_it_died || (is_tracked && released) {
            sorted.ours.push(file);
        } else if is_tracked {
            sorted.theirs.push(file);
        }
    }
    Ok(sorted)
}

/// A person let the item go on, and nothing has run or stopped it since: it
/// goes on from the worktree as they left it.
fn just_released(events: &[Event]) -> bool {
    events
        .iter()
        .rev()
        .find_map(|e| match &e.body {
            Body::Released { .. } | Body::Retried { .. } => Some(true),
            Body::Held { .. } | Body::RunFailed { .. } | Body::Usage(_) => Some(false),
            b if b.action().is_some() => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// What a run's prompt says about them; empty when there are none.
pub fn section(ours: &[String]) -> String {
    if ours.is_empty() {
        return String::new();
    }
    format!(
        "\n## Uncommitted changes to finish\n\n\
         Earlier work on this item is uncommitted in the worktree: {}. Read its diff first, \
         then finish and commit it. Undo only what is wrong.\n",
        ours.join(", ")
    )
}
