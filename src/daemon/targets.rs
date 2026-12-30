//! Which repositories the daemon serves: the registry that `hall init`
//! writes (`<user data dir>/hallmark/repos.json`), or one chosen with
//! `--repo`.

use std::path::{Path, PathBuf};

use crate::commands::init::Registry;
use crate::error::{ErrorCode, Result};
use crate::paths;
use crate::repo::{Repo, user_dir};

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub name: String,
    /// The main checkout.
    pub path: PathBuf,
}

/// Why a registered repository was skipped.
#[derive(Debug, Clone, PartialEq)]
pub enum Skip {
    /// The directory is gone.
    Missing,
    /// It is no longer a git repository, or Hallmark isn't set up there.
    NotInitialized,
    Error(String),
}

impl Skip {
    pub fn result(&self) -> &'static str {
        match self {
            Skip::Missing => "missing",
            Skip::NotInitialized => "not_initialized",
            Skip::Error(_) => "error",
        }
    }

    pub fn note(&self) -> String {
        match self {
            Skip::Missing => "the directory no longer exists".into(),
            Skip::NotInitialized => "Hallmark isn't set up here (hall init)".into(),
            Skip::Error(e) => e.clone(),
        }
    }
}

pub fn registry_path() -> PathBuf {
    user_dir().join("repos.json")
}

/// Every registered repository, in registration order.
pub fn registered() -> Vec<Target> {
    let reg: Registry = std::fs::read_to_string(registry_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    reg.repos
        .into_iter()
        .map(|r| Target {
            name: r.name,
            path: PathBuf::from(r.path),
        })
        .collect()
}

/// `--repo`: a registered name, or a path inside a repository.
pub fn resolve(arg: &str) -> Result<Target> {
    if let Some(t) = registered().into_iter().find(|t| t.name == arg) {
        return Ok(t);
    }
    // Resolve relative paths in the caller's directory before discovery
    // normalizes "." away. A restarted loop runs from the state directory.
    let repo = Repo::discover(&std::path::absolute(arg)?)?;
    Ok(Target {
        name: repo.name.clone(),
        path: repo.main_root.clone(),
    })
}

/// Opens a target for a pass, or says why it is skipped.
pub fn open(t: &Target) -> std::result::Result<Repo, Skip> {
    if !t.path.is_dir() {
        return Err(Skip::Missing);
    }
    match Repo::discover(&t.path) {
        Ok(r) if r.initialized() => Ok(r),
        Ok(_) => Err(Skip::NotInitialized),
        Err(e) if e.code == ErrorCode::NotARepo => Err(Skip::NotInitialized),
        Err(e) => Err(Skip::Error(e.message)),
    }
}

/// Same path, however it was spelled.
pub fn same(a: &Path, b: &Path) -> bool {
    paths::display(&paths::normalize(a)) == paths::display(&paths::normalize(b))
}

/// What happened to a registered repository between two rounds.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// It started being skipped, or skipped for another reason.
    Skipped(Target, Skip),
    /// It was skipped and its workers can start again.
    Back(Target),
}

/// Remembers which registered repositories are skipped, so the daemon opens
/// each one once a round and starts no worker for a skipped one, and says
/// so once when it starts and once when it ends, not every round (ADR 0089).
#[derive(Debug, Default)]
pub struct Skips {
    skipped: std::collections::BTreeMap<String, Skip>,
}

impl Skips {
    /// Sorts one round's repositories, each opened once (`Ok` with what the
    /// workers need, `Err` with why it's skipped), into those the workers
    /// serve and the changes since the last round. A repository no longer
    /// registered is forgotten without a change.
    pub fn sort<T>(
        &mut self,
        round: Vec<(Target, std::result::Result<T, Skip>)>,
    ) -> (Vec<(Target, T)>, Vec<Change>) {
        let mut served = Vec::new();
        let mut changes = Vec::new();
        let mut now = std::collections::BTreeMap::new();
        for (t, opened) in round {
            let key = paths::display(&t.path);
            match opened {
                Ok(v) => {
                    if self.skipped.contains_key(&key) {
                        changes.push(Change::Back(t.clone()));
                    }
                    served.push((t, v));
                }
                Err(skip) => {
                    if self.skipped.get(&key) != Some(&skip) {
                        changes.push(Change::Skipped(t.clone(), skip.clone()));
                    }
                    now.insert(key, skip);
                }
            }
        }
        self.skipped = now;
        (served, changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(name: &str) -> Target {
        Target {
            name: name.into(),
            path: PathBuf::from(format!("/repos/{name}")),
        }
    }

    #[test]
    fn a_skipped_repo_is_reported_once_until_it_is_back() {
        let mut skips = Skips::default();
        let round = |gone: bool| {
            vec![
                (t("app"), Ok(1)),
                (t("old"), if gone { Err(Skip::Missing) } else { Ok(2) }),
            ]
        };

        // First round: the gone repo gets no workers, and one change.
        let (served, changes) = skips.sort(round(true));
        assert_eq!(served, vec![(t("app"), 1)]);
        assert_eq!(changes, vec![Change::Skipped(t("old"), Skip::Missing)]);

        // Later rounds while it's still gone: nothing to say.
        for _ in 0..3 {
            let (served, changes) = skips.sort(round(true));
            assert_eq!(served, vec![(t("app"), 1)]);
            assert!(changes.is_empty());
        }

        // It's back: its workers are served again, and one change says so.
        let (served, changes) = skips.sort(round(false));
        assert_eq!(served, vec![(t("app"), 1), (t("old"), 2)]);
        assert_eq!(changes, vec![Change::Back(t("old"))]);
        let (_, changes) = skips.sort(round(false));
        assert!(changes.is_empty());
    }

    #[test]
    fn a_new_reason_is_a_new_change_and_an_unregistered_repo_is_forgotten() {
        let mut skips = Skips::default();
        skips.sort(vec![(t("x"), Err::<(), _>(Skip::Missing))]);
        // The directory came back without Hallmark set up: say so.
        let (_, changes) = skips.sort(vec![(t("x"), Err::<(), _>(Skip::NotInitialized))]);
        assert_eq!(changes, vec![Change::Skipped(t("x"), Skip::NotInitialized)]);
        // Removed from the registry: no "back", and no memory of it.
        let (served, changes) = skips.sort(Vec::<(Target, std::result::Result<(), Skip>)>::new());
        assert!(served.is_empty() && changes.is_empty());
        let (_, changes) = skips.sort(vec![(t("x"), Ok(()))]);
        assert!(changes.is_empty(), "a repo registered again isn't 'back'");
    }
}
