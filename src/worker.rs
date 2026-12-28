//! The daemon's workers (ADR 0014). Each one is a `tick`: look at one
//! repository, do at most one piece of work, and say what happened. The
//! daemon calls them in [`ORDER`]; tests call them through
//! `hall daemon run --once`.

use jiff::Timestamp;
use serde::Serialize;

use crate::error::Result;
use crate::repo::Repo;
use crate::runner::Runner;

/// The time a worker decides by: the watchman's `stuck_after` and a
/// question's wait are measured against it. `HALL_WORKER_NOW` (RFC 3339)
/// pins it, for tests, so a check of "not yet" doesn't race the clock on a
/// slow machine.
pub fn now() -> Timestamp {
    std::env::var("HALL_WORKER_NOW")
        .ok()
        .and_then(|s| s.parse::<Timestamp>().ok())
        .unwrap_or_else(Timestamp::now)
}

/// What a worker gets.
pub struct WorkerCtx<'a> {
    pub repo: &'a Repo,
    pub runner: &'a dyn Runner,
    /// The lease holder name: `daemon:<pid>:<worker>.<slot>`, one per slot.
    pub holder: String,
}

/// What a tick did.
#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(tag = "progress", rename_all = "snake_case")]
pub enum Progress {
    /// Nothing to do.
    Idle,
    /// Did something; the text says what.
    Worked { what: String },
    /// Stop the daemon until `until` (a rate limit, the daily budget).
    Pause {
        reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        until: Option<Timestamp>,
    },
}

impl Progress {
    pub fn worked(what: impl Into<String>) -> Progress {
        Progress::Worked { what: what.into() }
    }
}

pub type Tick = fn(&WorkerCtx) -> Result<Progress>;

/// The workers, in the order a daemon pass runs them.
pub const ORDER: &[(&str, Tick)] = &[
    ("watchman", crate::watchman::tick),
    ("resume", crate::resume::tick),
    ("planner", crate::replan::tick),
    ("autopilot", crate::autopilot::tick),
    ("assayer", crate::assayer::tick),
    ("fixer", crate::fixer::tick),
    ("builder", crate::builder::tick),
    ("shipper", crate::shipper::tick),
    ("delivery", crate::delivery::tick),
    ("delivery-watch", crate::delivery::watch_tick),
    ("merger", crate::merger::tick),
    ("ci", crate::ci::tick),
    ("sweeper", crate::sweeper::tick),
    ("reverts", crate::reverts::tick),
    ("librarian", crate::library::librarian_tick),
    ("notify", crate::notify::tick),
];

pub fn names() -> Vec<&'static str> {
    ORDER.iter().map(|(n, _)| *n).collect()
}
