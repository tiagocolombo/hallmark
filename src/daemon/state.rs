//! The daemon's state file, `<user data dir>/hallmark/daemon/state.json`.
//! The inbox reads it to flag a daemon that stopped without being asked to.
//!
//! Several processes write it (the loop, `start`, `stop`, `run --once`), so
//! every read-modify-write goes through [`update`], under `state.lock`.
//! Whether a daemon is running at all is answered by the instance lock
//! (`daemon.lock`), which the loop holds for its whole life: see
//! [`instance_running`].

use std::fs::{File, OpenOptions};
use std::path::PathBuf;

use fs4::FileExt;
use jiff::{SignedDuration, Timestamp};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::repo::user_dir;

/// A heartbeat older than this means the daemon is gone.
pub const STALE_AFTER_SECS: i64 = 180;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct DaemonState {
    pub pid: u32,
    pub started_at: Option<Timestamp>,
    /// Refreshed every few seconds while the loop runs; cleared when it
    /// stops cleanly.
    pub heartbeat: Option<Timestamp>,
    /// True between `hall daemon start` and `hall daemon stop`.
    pub wanted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<Pause>,
    /// What it is doing now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// The hall `hall update` asked the daemon to restart on: the loop ends
    /// once its runs do, and starts this one. `hall daemon stop` withdraws
    /// it (ADR 0111).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<String>,
    /// When the loop last exited cleanly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<Timestamp>,
    /// Passes run since `started_at`.
    #[serde(default)]
    pub passes: u64,
    /// The last pass over each repository.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<RepoPass>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pause {
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    pub since: Timestamp,
    /// The repository whose worker asked for the pause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The journals (`hallmark` directories) that recorded `paused`; they
    /// get the matching `unpaused`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub journals: Vec<String>,
}

/// The last pass over one repository.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RepoPass {
    pub name: String,
    /// The main checkout, as registered.
    pub path: String,
    pub at: Timestamp,
    /// idle, worked, paused, error, missing, not_initialized.
    pub result: String,
    /// What the workers did, or why the repo was skipped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

pub fn dir() -> PathBuf {
    user_dir().join("daemon")
}

pub fn path() -> PathBuf {
    dir().join("state.json")
}

/// Old loops discard unknown state fields. Keep the waiting child's pid
/// separately, changing it only under state.lock.
pub(crate) fn replacement() -> PathBuf {
    dir().join("replacement")
}

pub(crate) fn awaiting_replacement() -> bool {
    std::fs::read_to_string(replacement()).is_ok_and(|p| p == std::process::id().to_string())
}

pub(crate) fn cancel_replacement() -> Result<()> {
    match std::fs::remove_file(replacement()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Held by the running loop for its whole life.
pub fn lock_path() -> PathBuf {
    dir().join("daemon.lock")
}

/// Where `hall daemon start` sends the loop's stdout and stderr.
pub fn log_path() -> PathBuf {
    dir().join("daemon.log")
}

/// Records the last `hall` version that ran the daemon loop, so restarts on a
/// newer version are detected without altering `DaemonState`'s JSON contract.
pub fn record_version(current: &str) -> Option<String> {
    let _ = std::fs::create_dir_all(dir());
    let p = dir().join("version");
    let prev = std::fs::read_to_string(&p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let upgraded = prev
        .as_deref()
        .is_some_and(|v| crate::recovery::is_newer_version(current, v));
    if prev.as_deref() != Some(current) {
        let _ = std::fs::write(&p, format!("{current}\n"));
    }
    upgraded.then_some(prev).flatten()
}

pub fn load() -> Option<DaemonState> {
    serde_json::from_str(&std::fs::read_to_string(path()).ok()?).ok()
}

/// Like [`load`], for a writer: a missing file is `None`, but one that
/// exists and can't be read (out of file handles, say) is an error, so
/// [`update`] never saves a fresh default over it. A default has
/// `wanted = false`, which stops the loop as `hall daemon stop` would
/// (ADR 0073). A file that reads but doesn't parse starts over.
pub fn load_strict() -> Result<Option<DaemonState>> {
    match std::fs::read_to_string(path()) {
        Ok(text) => Ok(serde_json::from_str(&text).ok()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn save(s: &DaemonState) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    let p = path();
    let tmp = p.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(s)?)?;
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

/// Reads, changes and saves the state under `state.lock`, so concurrent
/// writers (the loop's heartbeat, `stop`) never undo each other.
pub fn update<R>(f: impl FnOnce(&mut DaemonState) -> R) -> Result<R> {
    std::fs::create_dir_all(dir())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir().join("state.lock"))?;
    FileExt::lock(&lock)?;
    let r = (|| {
        let mut s = load_strict()?.unwrap_or_default();
        let before = s.clone();
        let r = f(&mut s);
        if s != before {
            save(&s)?;
        }
        Ok(r)
    })();
    let _ = FileExt::unlock(&lock);
    r
}

/// The single-instance lock. `Ok(Some(file))` means this process now holds
/// it (keep the file open); `Ok(None)` means another process does.
pub fn try_instance_lock() -> Result<Option<File>> {
    std::fs::create_dir_all(dir())?;
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path())?;
    match FileExt::try_lock(&f) {
        Ok(()) => Ok(Some(f)),
        Err(fs4::TryLockError::WouldBlock) => Ok(None),
        Err(fs4::TryLockError::Error(e)) => Err(e.into()),
    }
}

/// True when a daemon loop holds the instance lock. More exact than the
/// heartbeat: a loop that crashed releases the lock at once.
pub fn instance_running() -> bool {
    match try_instance_lock() {
        Ok(Some(f)) => {
            let _ = FileExt::unlock(&f);
            false
        }
        Ok(None) => true,
        // Can't tell: trust the heartbeat.
        Err(_) => load().is_some_and(|s| s.alive(Timestamp::now())),
    }
}

impl DaemonState {
    /// Running: a fresh heartbeat.
    pub fn alive(&self, now: Timestamp) -> bool {
        self.heartbeat
            .is_some_and(|h| now.duration_since(h) < SignedDuration::from_secs(STALE_AFTER_SECS))
    }

    /// Wanted, but no fresh heartbeat: since when it has been silent.
    pub fn stopped_unexpectedly(&self, now: Timestamp) -> Option<Timestamp> {
        (self.wanted && !self.alive(now)).then(|| {
            self.heartbeat
                .or(self.stopped_at)
                .or(self.started_at)
                .unwrap_or(now)
        })
    }

    /// The pause in force at `now`, if any (an expired one doesn't count).
    pub fn pause_at(&self, now: Timestamp) -> Option<&Pause> {
        self.paused
            .as_ref()
            .filter(|p| p.until.is_none_or(|u| u > now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_wanted_daemon_is_flagged() {
        let now = Timestamp::now();
        let mut s = DaemonState {
            wanted: true,
            heartbeat: Some(now - SignedDuration::from_secs(STALE_AFTER_SECS + 5)),
            ..Default::default()
        };
        assert!(!s.alive(now));
        assert_eq!(s.stopped_unexpectedly(now), s.heartbeat);
        s.heartbeat = Some(now);
        assert!(s.alive(now));
        assert_eq!(s.stopped_unexpectedly(now), None);
        // A clean stop clears `wanted` first, so it is never flagged.
        s.wanted = false;
        s.heartbeat = None;
        assert_eq!(s.stopped_unexpectedly(now), None);
    }

    #[test]
    fn an_expired_pause_is_not_in_force() {
        let now = Timestamp::now();
        let mut s = DaemonState {
            paused: Some(Pause {
                reason: "rate limited".into(),
                until: Some(now - SignedDuration::from_secs(1)),
                since: now - SignedDuration::from_mins(30),
                repo: None,
                journals: vec![],
            }),
            ..Default::default()
        };
        assert!(s.pause_at(now).is_none());
        s.paused.as_mut().unwrap().until = Some(now + SignedDuration::from_mins(1));
        assert!(s.pause_at(now).is_some());
    }
}
