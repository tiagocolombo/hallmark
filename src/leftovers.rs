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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::git;
use crate::item::Item;
use crate::repo::Repo;

/// Uncommitted files by path, with their state; None for one that can't be
/// read, which matches nothing.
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
    /// The hold (`hold.since`) that recorded `refused`, so an unrelated retry
    /// (e.g. a later budget hold) never hands over a person's edits.
    #[serde(default)]
    refused_hold: Option<Timestamp>,
}

/// The uncommitted files in a worktree.
#[derive(Debug, Default, PartialEq)]
pub struct Leftovers {
    /// The next run's to finish or undo.
    pub ours: Vec<String>,
    /// Tracked files someone else changed: never Hallmark's to commit.
    pub theirs: Vec<String>,
    /// Subset of `theirs` whose content couldn't be read (e.g. a FIFO or
    /// unreadable permissions), so `hall retry` can't hand them over.
    pub unreadable: Vec<String>,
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

/// Reads the index entries for `wanted` in one `git ls-files -s -z` call.
fn index_entries(wt: &Path, wanted: &HashSet<&str>) -> Option<HashMap<String, String>> {
    let out = git::run(wt, &["--no-optional-locks", "ls-files", "-s", "-z"]).ok()?;
    let mut map: HashMap<String, String> = HashMap::new();
    for rec in out.split_terminator('\0') {
        let Some((meta, file)) = rec.split_once('\t') else {
            continue;
        };
        if wanted.contains(file) {
            let entry = map.entry(file.to_string()).or_default();
            if !entry.is_empty() {
                entry.push('\0');
            }
            entry.push_str(meta);
        }
    }
    Some(map)
}

/// Whether a path can be sent unquoted on a line to `git hash-object --stdin-paths`.
fn can_batch_path(file: &str) -> bool {
    !file.is_empty() && !file.starts_with('"') && !file.contains(['\n', '\r'])
}

/// Hashes `files` in one `git hash-object --no-filters --stdin-paths` call when
/// possible, falling back to individual calls only for paths that can't be
/// batched or when a batch fails (e.g. one file is unreadable).
fn hash_files(wt: &Path, files: &[String]) -> HashMap<String, Option<String>> {
    let mut out = HashMap::with_capacity(files.len());
    let mut batch: Vec<&str> = Vec::new();
    let mut single: Vec<&str> = Vec::new();
    for f in files {
        if can_batch_path(f) {
            batch.push(f.as_str());
        } else {
            single.push(f.as_str());
        }
    }
    if !batch.is_empty() {
        if let Some(hashes) = git::hash_objects(wt, &batch) {
            for (f, h) in batch.into_iter().zip(hashes) {
                out.insert(f.to_string(), Some(h));
            }
        } else {
            // One unreadable file fails the whole batch: filter out files that
            // can't be opened and retry the batch once before falling back.
            let mut readable: Vec<&str> = Vec::new();
            for f in batch {
                if std::fs::File::open(wt.join(f)).is_ok() {
                    readable.push(f);
                } else {
                    out.insert(f.to_string(), None);
                }
            }
            if let Some(hashes) = git::hash_objects(wt, &readable) {
                for (f, h) in readable.into_iter().zip(hashes) {
                    out.insert(f.to_string(), Some(h));
                }
            } else {
                single.extend(readable);
            }
        }
    }
    for f in single {
        let hash = git::run(wt, &["hash-object", "--no-filters", "--", f]).ok();
        out.insert(f.to_string(), hash);
    }
    out
}

/// Snapshots each file's index entry and worktree content in batched git calls
/// (one `ls-files`, one `hash-object`), so that staged changes, deletions,
/// symlinks, submodules and modes count too. A symlink is its own text, never
/// followed.
fn snapshot(wt: &Path, files: &[String]) -> Files {
    if files.is_empty() {
        return Files::new();
    }
    let wanted: HashSet<&str> = files.iter().map(String::as_str).collect();
    let Some(index_map) = index_entries(wt, &wanted) else {
        return files.iter().map(|f| (f.clone(), None)).collect();
    };
    let mut result: Files = Files::new();
    let mut to_hash: Vec<(String, String, bool)> = Vec::new();
    for file in files {
        let index = index_map.get(file).map(String::as_str).unwrap_or("");
        let full = wt.join(file);
        let tree = match std::fs::symlink_metadata(&full) {
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                Some("gone".to_string())
            }
            Err(_) => None,
            Ok(m) if m.file_type().is_symlink() => std::fs::read_link(&full)
                .ok()
                .and_then(|t| t.to_str().map(|s| format!("link {s}"))),
            Ok(m) if m.is_dir() => {
                if index.starts_with("160000 ") {
                    Some(
                        git::head(&full)
                            .ok()
                            .map(|sha| format!("sub {sha}"))
                            .unwrap_or_else(|| "gone".to_string()),
                    )
                } else {
                    Some("gone".to_string())
                }
            }
            // Anything else, such as a FIFO, could make `git` wait for ever.
            Ok(m) if !m.is_file() => None,
            Ok(m) => {
                #[cfg(unix)]
                let exec = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
                #[cfg(not(unix))]
                let exec = {
                    let _ = m;
                    false
                };
                to_hash.push((file.clone(), index.to_string(), exec));
                continue;
            }
        };
        result.insert(file.clone(), tree.map(|t| format!("{index}\n{t}")));
    }
    if !to_hash.is_empty() {
        let paths: Vec<String> = to_hash.iter().map(|(f, _, _)| f.clone()).collect();
        let hashes = hash_files(wt, &paths);
        for (file, index, exec) in to_hash {
            let state = hashes
                .get(&file)
                .and_then(|h| h.as_ref())
                .map(|hash| format!("{index}\nfile {exec} {hash}"));
            result.insert(file, state);
        }
    }
    result
}

fn changed_sets(wt: &Path) -> Result<(HashSet<String>, Vec<String>)> {
    let entries = git::changed_status(wt, true)?;
    let mut tracked = HashSet::new();
    let mut all = Vec::with_capacity(entries.len());
    for (is_tracked, file) in entries {
        if is_tracked {
            tracked.insert(file.clone());
        }
        all.push(file);
    }
    Ok((tracked, all))
}

fn sort_from(record: &Record, round: u32, tracked: &HashSet<String>, snap: &Files) -> Leftovers {
    let this_round = record.round == round;
    let died = record.running && this_round;
    let mut sorted = Leftovers {
        died,
        ..Default::default()
    };
    for (file, state) in snap {
        let known = this_round && state.is_some() && record.left.get(file) == Some(state);
        let since_it_died = died && state.is_some() && record.others.get(file) != Some(state);
        if known || since_it_died {
            sorted.ours.push(file.clone());
        } else if tracked.contains(file) {
            if state.is_none() {
                sorted.unreadable.push(file.clone());
            }
            sorted.theirs.push(file.clone());
        }
    }
    sorted
}

/// Unstages `files` in `wt` while keeping their worktree content intact.
pub(crate) fn unstage(wt: &Path, files: &[String]) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let hooks = tempfile::tempdir()?;
    let config = format!("core.hooksPath={}", hooks.path().display());
    let mut argv = vec![
        "-c",
        config.as_str(),
        "-c",
        "core.fsmonitor=false",
        "--literal-pathspecs",
        "reset",
        "-q",
        "HEAD",
        "--",
    ];
    argv.extend(files.iter().map(String::as_str));
    git::run(wt, &argv)?;
    Ok(())
}

/// Runs `run`, a fix run in the item's worktree, and records what it left.
/// When `unstage_ours` is true (mediated writers that cannot touch Git's
/// index), inherited leftovers are unstaged first while keeping their worktree
/// content, and recorded in their unstaged state as the run's.
///
/// Once `run` has executed, its return value is always returned along with the
/// post-run snapshot's result, so callers can record usage even if the
/// worktree disappeared during the run.
pub fn around<T>(
    repo: &Repo,
    item: &Item,
    unstage_ours: bool,
    run: impl FnOnce() -> T,
) -> Result<(T, Result<()>)> {
    let wt = Path::new(&item.worktree);
    let prev = read(repo, item);
    let (tracked, all) = changed_sets(wt)?;
    let before = snapshot(wt, &all);
    let ours_files = sort_from(&prev, item.round, &tracked, &before).ours;
    let mut ours: Files = ours_files
        .iter()
        .filter_map(|f| before.get(f).map(|s| (f.clone(), s.clone())))
        .collect();
    if unstage_ours && !ours_files.is_empty() {
        unstage(wt, &ours_files)?;
        ours = snapshot(wt, &ours_files);
        let (_, after_unstage) = changed_sets(wt)?;
        let present: HashSet<&str> = after_unstage.iter().map(String::as_str).collect();
        ours.retain(|f, _| present.contains(f.as_str()));
    }
    let mut others = before;
    others.retain(|f, _| !tracked.contains(f) && !ours.contains_key(f));
    let mut record = Record {
        running: true,
        round: item.round,
        others,
        left: ours,
        refused: Vec::new(),
        refused_hold: None,
    };
    write(repo, item, &record)?;
    let out = run();
    let snap = (|| -> Result<()> {
        let (_, after) = changed_sets(wt)?;
        record.left = snapshot(wt, &after);
        record
            .left
            .retain(|f, state| record.others.get(f) != Some(state));
        record.running = false;
        write(repo, item, &record)
    })();
    Ok((out, snap))
}

/// Forgets what has been committed or changed since the run, once Hallmark
/// has committed a run's work itself.
pub fn prune(repo: &Repo, item: &Item) -> Result<()> {
    let wt = Path::new(&item.worktree);
    let mut record = read(repo, item);
    if record.left.is_empty() {
        return Ok(());
    }
    let keys: Vec<String> = record.left.keys().cloned().collect();
    let (_, all) = changed_sets(wt)?;
    let present: HashSet<&str> = all.iter().map(String::as_str).collect();
    let still_dirty: Vec<String> = keys
        .into_iter()
        .filter(|f| present.contains(f.as_str()))
        .collect();
    let now = snapshot(wt, &still_dirty);
    record.left.retain(|f, state| now.get(f) == Some(state));
    write(repo, item, &record)
}

/// A run was refused over `theirs`: those are what a release of that hold
/// hands on.
pub fn refuse(repo: &Repo, item: &Item, theirs: &[String]) -> Result<()> {
    let mut record = read(repo, item);
    if let Some(hold) = item.hold.as_ref() {
        record.refused = theirs.to_vec();
        record.refused_hold = Some(hold.since);
    } else {
        record.refused.clear();
        record.refused_hold = None;
    }
    write(repo, item, &record)
}

/// A person let a held item go on: if this hold is the one that refused
/// uncommitted changes, those files — as they are now — are the next run's.
pub fn release(repo: &Repo, item: &Item) -> Result<()> {
    let Some(hold) = item.hold.as_ref() else {
        return Ok(());
    };
    let mut record = read(repo, item);
    if record.refused.is_empty() || record.refused_hold != Some(hold.since) {
        return Ok(());
    }
    let refused = std::mem::take(&mut record.refused);
    record.refused_hold = None;
    if record.round != item.round {
        record.left.clear();
        record.running = false;
        record.round = item.round;
    }
    let wt = Path::new(&item.worktree);
    record.left.extend(snapshot(wt, &refused));
    write(repo, item, &record)
}

/// Sorts the worktree's uncommitted files into the next run's and others'.
pub fn sort(repo: &Repo, item: &Item) -> Result<Leftovers> {
    let wt = Path::new(&item.worktree);
    let record = read(repo, item);
    let this_round = record.round == item.round;
    let died = record.running && this_round;
    if !died {
        if !this_round || record.left.is_empty() {
            // No run left anything for this round: only tracked files matter.
            let tracked_list = git::changed(wt, false)?;
            if tracked_list.is_empty() {
                return Ok(Leftovers::default());
            }
            let tracked: HashSet<String> = tracked_list.iter().cloned().collect();
            let snap = snapshot(wt, &tracked_list);
            return Ok(sort_from(&record, item.round, &tracked, &snap));
        }
        // Only tracked files and files in `record.left` can be `ours` or `theirs`.
        let (tracked, all) = changed_sets(wt)?;
        let relevant: Vec<String> = all
            .into_iter()
            .filter(|f| tracked.contains(f) || record.left.contains_key(f))
            .collect();
        let snap = snapshot(wt, &relevant);
        return Ok(sort_from(&record, item.round, &tracked, &snap));
    }
    let (tracked, all) = changed_sets(wt)?;
    let snap = snapshot(wt, &all);
    Ok(sort_from(&record, item.round, &tracked, &snap))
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
