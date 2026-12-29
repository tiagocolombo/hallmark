//! What a fix run leaves uncommitted in an item's worktree, and whose it is
//! (ADR 0105).
//!
//! A run can end with edits it never committed: a timeout, a plan limit, a
//! crash, a refused report. They are the next run's to finish. A person's
//! edits aren't, until they release the item with `hall retry` after it was
//! stopped for them.
//!
//! Around every run of the fixer role, `left.json` in the item's directory
//! holds what the run left: each file's index entry and worktree content. A
//! file that still has both is the run's, for that review round; one that
//! changed since is someone else's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::git;
use crate::item::Item;
use crate::repo::Repo;

/// Uncommitted files by path, with their state (see [`state`]); None for one
/// that can't be read, which matches nothing.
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
    /// The files a run was last refused over, which a release hands on.
    #[serde(default)]
    refused: Vec<String>,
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

/// A file's index entry and what is in the worktree, so that staged changes,
/// deletions and modes count too. A symlink is its own text, never followed.
fn state(wt: &Path, file: &str) -> Option<String> {
    let literal = format!(":(literal){file}");
    let index = git::run(wt, &["ls-files", "-s", "-z", "--", &literal]).ok()?;
    let path = wt.join(file);
    let tree = match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "gone".to_string(),
        Err(_) => return None,
        Ok(m) if m.file_type().is_symlink() => {
            format!("link {}", std::fs::read_link(&path).ok()?.to_str()?)
        }
        // Anything else, such as a FIFO, could make `git` wait for ever.
        Ok(m) if !m.is_file() => return None,
        Ok(m) => {
            #[cfg(unix)]
            let exec = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let exec = {
                let _ = m;
                false
            };
            let hash = git::run(wt, &["hash-object", "--no-filters", "--", file]).ok()?;
            format!("file {exec} {hash}")
        }
    };
    Some(format!("{index}\n{tree}"))
}

fn snapshot(wt: &Path, files: Vec<String>) -> Files {
    files
        .into_iter()
        .map(|f| {
            let state = state(wt, &f);
            (f, state)
        })
        .collect()
}

/// Runs `run`, a fix run in the item's worktree, and records what it left.
pub fn around<T>(repo: &Repo, item: &Item, run: impl FnOnce() -> T) -> Result<T> {
    let wt = Path::new(&item.worktree);
    // What is already the run's to finish, a dead run's new files included.
    let ours = snapshot(wt, sort(repo, item)?.ours);
    let tracked = git::changed(wt, false)?;
    let mut others = snapshot(wt, git::changed(wt, true)?);
    others.retain(|f, _| !tracked.contains(f) && !ours.contains_key(f));
    let mut record = Record {
        running: true,
        round: item.round,
        others,
        left: ours,
        refused: Vec::new(),
    };
    write(repo, item, &record)?;
    let out = run();
    record.left = snapshot(wt, git::changed(wt, true)?);
    record
        .left
        .retain(|f, state| record.others.get(f) != Some(state));
    record.running = false;
    write(repo, item, &record)?;
    Ok(out)
}

/// Forgets what has been committed or changed since the run, once Hallmark
/// has committed a run's work itself.
pub fn prune(repo: &Repo, item: &Item) -> Result<()> {
    let wt = Path::new(&item.worktree);
    let mut record = read(repo, item);
    let now = snapshot(wt, git::changed(wt, true)?);
    record.left.retain(|f, state| now.get(f) == Some(state));
    write(repo, item, &record)
}

/// A run was refused over `theirs`: those are what a release hands on.
pub fn refuse(repo: &Repo, item: &Item, theirs: &[String]) -> Result<()> {
    let mut record = read(repo, item);
    record.refused = theirs.to_vec();
    write(repo, item, &record)
}

/// A person let a held item go on: the files it was refused over, as they are
/// now, are the next run's.
pub fn release(repo: &Repo, item: &Item) -> Result<()> {
    let mut record = read(repo, item);
    let refused = std::mem::take(&mut record.refused);
    if refused.is_empty() {
        return Ok(());
    }
    if record.round != item.round {
        record.left.clear();
        record.running = false;
        record.round = item.round;
    }
    let wt = Path::new(&item.worktree);
    record.left.extend(snapshot(wt, refused));
    write(repo, item, &record)
}

/// Sorts the worktree's uncommitted files into the next run's and others'.
pub fn sort(repo: &Repo, item: &Item) -> Result<Leftovers> {
    let wt = Path::new(&item.worktree);
    let record = read(repo, item);
    let this_round = record.round == item.round;
    let died = record.running && this_round;
    let tracked = git::changed(wt, false)?;
    let mut sorted = Leftovers {
        died,
        ..Default::default()
    };
    for (file, state) in snapshot(wt, git::changed(wt, true)?) {
        let known = this_round && state.is_some() && record.left.get(&file) == Some(&state);
        let since_it_died = died && state.is_some() && record.others.get(&file) != Some(&state);
        if known || since_it_died {
            sorted.ours.push(file);
        } else if tracked.contains(&file) {
            sorted.theirs.push(file);
        }
    }
    Ok(sorted)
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
