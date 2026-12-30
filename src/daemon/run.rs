//! The loop behind `hall daemon run` (what `hall daemon start` launches).
//!
//! - One instance: the loop holds `daemon/daemon.lock` for its whole life.
//! - Every repo, worker and slot has its own schedule (ADR 0026): a job's
//!   next run starts one poll interval after its own last run ended, on its
//!   own thread, so a slow job never holds another's queue. The loop settles
//!   an expired pause, records a new one in every served repo's journal, and
//!   keeps the latest news per repo (`passes` counts finished jobs). The
//!   registry and each repo's `[parallel]` are re-read once per poll interval.
//! - A heartbeat (and what it is doing now) every few seconds, also while
//!   a long pass runs, so the inbox only flags a daemon that is really gone.
//! - It reads the state file every second and exits cleanly once `wanted`
//!   is false (`hall daemon stop`) or `restart` is set (`hall update`): no
//!   signals, so it works on every OS.
//! - Every few minutes it looks at the login service (ADR 0111).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use jiff::Timestamp;

use crate::error::{ErrorCode, HallError, Result};

use super::state::{self, DaemonState};
use super::targets::{self, Skip, Target};
use super::{Outcome, progress_line, record_pause};
use crate::journal::Hall;

/// The default pause between passes.
pub const DEFAULT_POLL: Duration = Duration::from_secs(5);
/// How often the heartbeat is written while nothing changes.
const BEAT: Duration = Duration::from_secs(5);
/// How often the loop reads `wanted`.
const CHECK: Duration = Duration::from_secs(1);

pub struct Options {
    /// Only these workers.
    pub only: Vec<String>,
    /// Only this repository; else every registered one, re-read each pass.
    pub repo: Option<Target>,
    pub poll: Duration,
    /// Start only if the daemon is still asked to restart.
    pub restart: bool,
}

/// How many poll intervals lie between two looks at the login service: five
/// minutes by default.
const LOGIN_CHECK_POLLS: u32 = 60;

fn login_if_due(last: &mut Option<Instant>, now: Instant, poll: Duration, inspect: impl FnOnce()) {
    if last.is_none_or(|t| now.duration_since(t) >= poll.saturating_mul(LOGIN_CHECK_POLLS)) {
        inspect();
        *last = Some(now);
    }
}

/// Looks at the login service, repairs a broken one and logs what was wrong.
/// Deduplicate persistent diagnostics, but log every repair (ADR 0111).
fn check_login(said: &mut Option<String>) {
    use super::service::{self, Login};
    if !service::turned_on() {
        return;
    }
    let news = match service::check() {
        Ok(Login::Absent | Login::LeftAlone(_) | Login::Healthy(_)) => None,
        Ok(Login::Repaired { faults, program }) => {
            log(&format!(
                "repaired the login service: it named {faults}; it runs {program} now"
            ));
            None
        }
        Ok(Login::Faulty { faults, why }) => Some(format!(
            "the login service names {faults}; not repaired: {why}"
        )),
        Err(e) => Some(e.message),
    };
    if news != *said {
        if let Some(n) = &news {
            log(n);
        }
        *said = news;
    }
}

/// `HALL_DAEMON_POLL` ("250ms", "2s", "1m", or seconds), else 5s.
pub fn poll_interval() -> Duration {
    std::env::var("HALL_DAEMON_POLL")
        .ok()
        .and_then(|v| parse_poll(&v))
        .unwrap_or(DEFAULT_POLL)
}

pub fn parse_poll(s: &str) -> Option<Duration> {
    let s = s.trim();
    if let Some(ms) = s.strip_suffix("ms") {
        return ms.trim().parse().ok().map(Duration::from_millis);
    }
    if let Ok(secs) = s.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    crate::config::parse_duration(s).map(|n| Duration::from_secs(n as u64))
}

/// A line for `daemon/daemon.log`, and for the terminal when the loop runs
/// in the foreground. The log is written directly, so a login service
/// (whose output goes nowhere) still leaves one.
pub fn log(line: &str) {
    use std::io::{IsTerminal, Write};
    let line = format!("{} {line}", Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ"));
    if std::io::stderr().is_terminal() {
        eprintln!("{line}");
    }
    let path = state::log_path();
    if let Ok(meta) = std::fs::metadata(&path)
        && meta.len() > 1024 * 1024
    {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Takes the single-instance lock, retrying briefly (a `status` probe may
/// hold it for a moment).
fn acquire() -> Result<std::fs::File> {
    for _ in 0..5 {
        if let Some(f) = state::try_instance_lock()? {
            return Ok(f);
        }
        crate::daemon::nap(Duration::from_millis(200));
    }
    let pid = state::load().map(|s| s.pid).unwrap_or(0);
    Err(HallError::new(
        ErrorCode::Claimed,
        format!("the Hallmark daemon is already running (pid {pid})"),
    )
    .next(["hall daemon status", "hall daemon stop"]))
}

/// Keeps the heartbeat and watches for `stop`.
struct Ctl {
    pid: u32,
    last_beat: Instant,
    last_check: Instant,
    current: Option<String>,
    stop: bool,
    misses: u32,
    /// The state file is unreadable and that has been logged: say so once,
    /// not every pass, so the reason isn't rotated out of daemon.log.
    unreadable: bool,
}

impl Ctl {
    fn note_unreadable(&mut self, what: &str, msg: &str) {
        if !self.unreadable {
            self.unreadable = true;
            log(&format!("could not read the daemon state, {what}: {msg}"));
        }
    }

    fn tick(&mut self, current: Option<String>) {
        if current != self.current || self.last_beat.elapsed() >= BEAT {
            let now = Timestamp::now();
            let c = current.clone();
            let _ = state::update(|s| {
                s.heartbeat = Some(now);
                s.current = c;
            });
            self.current = current;
            self.last_beat = Instant::now();
        }
        if self.last_check.elapsed() >= CHECK {
            self.check();
        }
    }

    fn check(&mut self) {
        self.last_check = Instant::now();
        match state::load_strict() {
            Ok(Some(s)) => {
                self.misses = 0;
                if !s.wanted || s.restart.is_some() || s.pid != self.pid {
                    self.stop = true;
                }
            }
            // The file exists but can't be read (out of file handles):
            // that says nothing about whether we should stop (ADR 0073).
            Err(e) => self.note_unreadable("carrying on", &e.message),
            // The state file is gone (or doesn't parse) three times running:
            // nobody can stop us any more, so stop now.
            Ok(None) => {
                self.misses += 1;
                if self.misses >= 3 {
                    self.stop = true;
                }
            }
        }
    }
}

/// The waiter `hall update` left behind waits for the old loop to end, long
/// after the updater exited. True when this process is to take its place;
/// false when the person stopped the daemon or the old loop restarts itself.
///
/// A loop that dropped the request predates it, and is ended by putting our
/// pid in the state: it finishes its runs, then exits. `wanted` stays as it
/// is, so false always means that a person stopped the daemon, also with a
/// hall that knows nothing of this waiter (ADR 0111).
fn wait_for_old_loop() -> Result<bool> {
    let me = std::process::id();
    let mut old: Option<u32> = None;
    loop {
        let (ours, running) = state::update(|s| -> Result<_> {
            let running = state::instance_running();
            // A slow modern loop still owns its restart (including its repo
            // and worker options).
            let restarts_itself =
                old.is_none() && s.restart.is_some() && (s.stopped_at.is_some() || !running);
            if state::awaiting_replacement() && (!s.wanted || restarts_itself) {
                state::cancel_replacement()?;
            }
            let ours = state::awaiting_replacement();
            if !ours {
                // Hand the state back, so the old loop records its exit.
                if let Some(pid) = old.filter(|_| s.pid == me) {
                    s.pid = pid;
                }
            } else if old.is_none() && s.restart.is_none() {
                old = Some(std::mem::replace(&mut s.pid, me));
            }
            Ok((ours, running))
        })??;
        if !ours || !running {
            return Ok(ours);
        }
        super::nap(CHECK);
    }
}

/// Runs passes until `hall daemon stop`. Returns the final state.
pub fn run_loop(opts: &Options) -> Result<DaemonState> {
    let raised = raise_open_files();
    // Synchronize with the updater publishing the waiting child's pid.
    if opts.restart && state::update(|_| state::awaiting_replacement())? && !wait_for_old_loop()? {
        return Ok(DaemonState::default());
    }
    let lock = acquire()?;
    let pid = std::process::id();
    let started = Timestamp::now();
    let called_off = state::update(|s| -> Result<_> {
        // Whoever starts the loop takes the request, so it starts only one.
        if opts.restart && !(s.wanted && (state::awaiting_replacement() || s.restart.is_some())) {
            return Ok(Some(s.clone()));
        }
        state::cancel_replacement()?;
        s.restart = None;
        s.pid = pid;
        s.started_at = Some(started);
        s.heartbeat = Some(started);
        s.wanted = true;
        s.stopped_at = None;
        s.current = None;
        s.passes = 0;
        Ok(None)
    })??;
    if let Some(st) = called_off {
        log("the restart was withdrawn: not starting");
        return Ok(st);
    }
    let current_ver = crate::recovery::hall_version();
    let upgraded_from = state::record_version(current_ver);
    log(&format!(
        "daemon started (pid {pid}, hall {current_ver}, a pass every {}ms)",
        opts.poll.as_millis()
    ));
    if let Some(prev) = upgraded_from {
        log(&format!("upgraded hall from {prev} to {current_ver}"));
    }
    if let Some((from, to)) = raised {
        log(&format!("raised the open-file limit from {from} to {to}"));
    }
    let mut ctl = Ctl {
        pid,
        last_beat: Instant::now(),
        last_check: Instant::now(),
        current: None,
        stop: false,
        misses: 0,
        unreadable: false,
    };
    let mut announced = Vec::<String>::new();
    // Each repo runs on its own schedule: its next pass starts one poll
    // interval after its own last pass ended, so a slow repo (a long review,
    // a cold build) never holds another repo's queue.
    let current: Arc<Mutex<BTreeMap<String, String>>> = Arc::default();
    let (done_tx, done_rx) = mpsc::channel::<(String, Outcome)>();
    // Jobs are keyed `<repo path>|<worker>|<slot>` (ADR 0026): each repo,
    // worker and slot runs on its own schedule.
    let mut running: BTreeMap<String, (Instant, Target, std::thread::JoinHandle<()>)> =
        BTreeMap::new();
    let mut halls: BTreeMap<String, Hall> = BTreeMap::new();
    let mut due: BTreeMap<String, Instant> = BTreeMap::new();
    // When each repo's worker last did something, to wake its extra slots.
    let mut busy: BTreeMap<String, Instant> = BTreeMap::new();
    let mut targets: Vec<(Target, crate::config::Parallel)> = Vec::new();
    let mut skips = targets::Skips::default();
    let mut refreshed: Option<Instant> = None;
    let mut login_checked: Option<Instant> = None;
    let mut login_said = None;
    loop {
        ctl.check();
        if !ctl.stop {
            login_if_due(&mut login_checked, Instant::now(), opts.poll, || {
                check_login(&mut login_said);
            });
        }
        // The registry and each repo's [parallel] are read again every poll
        // interval, so a repo added with `hall init` joins without a restart.
        // Each repo is opened once here: one that's gone or not set up gets
        // no worker jobs, and is logged once when it starts being skipped
        // and once when it's back (ADR 0089).
        if refreshed.is_none_or(|r| r.elapsed() >= opts.poll) {
            let list = match &opts.repo {
                Some(t) => vec![t.clone()],
                None => targets::registered(),
            };
            let round = list
                .into_iter()
                .map(|t| {
                    let opened =
                        targets::open(&t).map(|r| (r.config.parallel.clone(), r.hall.clone()));
                    (t, opened)
                })
                .collect();
            let (served, changes) = skips.sort(round);
            refreshed = Some(Instant::now());
            for (t, (_, hall)) in &served {
                let key = crate::paths::display(&t.path);
                if !announced.contains(&key) {
                    hall.live(&format!("daemon {pid} is watching {}", t.name));
                    announced.push(key);
                }
            }
            targets = served.into_iter().map(|(t, (par, _))| (t, par)).collect();
            for change in changes {
                record_skip_change(&change);
            }
        }
        // Start the jobs whose turn it is.
        if !ctl.stop {
            let now = Timestamp::now();
            // A state file that can't be read or written for a moment (out of
            // file handles) skips this round instead of ending the loop
            // (ADR 0073).
            let paused = match state::update(|s| -> Result<_> {
                if let Some(p) = super::pause::settle(s, now)? {
                    log(&format!("pause over ({})", p.reason));
                }
                Ok(s.pause_at(now).cloned())
            })
            .and_then(|r| r)
            {
                Ok(p) => {
                    if std::mem::take(&mut ctl.unreadable) {
                        log("the daemon state is readable again");
                    }
                    p
                }
                Err(e) => {
                    ctl.note_unreadable("trying again", &e.message);
                    ctl.tick(None);
                    crate::daemon::nap(Duration::from_millis(200));
                    continue;
                }
            };
            for (t, par) in &targets {
                let repo_key = crate::paths::display(&t.path);
                for (worker, _) in super::worker_order() {
                    if !opts.only.is_empty() && !opts.only.iter().any(|o| o == worker) {
                        continue;
                    }
                    let group = format!("{repo_key}|{worker}");
                    // Extra slots wake only while the worker has work: one
                    // of its jobs runs long, or one did something lately.
                    let working = busy
                        .get(&group)
                        .is_some_and(|t| t.elapsed() < opts.poll * 2)
                        || running.iter().any(|(k, (started, _, _))| {
                            k.starts_with(&format!("{group}|"))
                                && started.elapsed() > Duration::from_secs(1)
                        });
                    let slots = if working { par.slots(worker) } else { 1 };
                    for slot in 1..=slots {
                        let key = format!("{group}|{slot}");
                        if running.contains_key(&key)
                            || due.get(&key).is_some_and(|d| *d > Instant::now())
                        {
                            continue;
                        }
                        let t_key = t.clone();
                        let (t, paused) = (t.clone(), paused.clone());
                        let (cur, tx, k) = (Arc::clone(&current), done_tx.clone(), key.clone());
                        let handle = std::thread::spawn(move || {
                            let o = super::one_slot(&t, worker, slot, paused.as_ref(), &cur);
                            let _ = tx.send((k, o));
                        });
                        running.insert(key, (Instant::now(), t_key, handle));
                    }
                }
            }
        }
        // A thread that died without reporting: record a panic for it. This
        // runs before the drain, so an outcome sent just before a thread
        // finished is still in the channel when the drain looks.
        let mut ended: Vec<(String, Outcome)> = Vec::new();
        let dead: Vec<String> = running
            .iter()
            .filter(|(_, (_, _, h))| h.is_finished())
            .map(|(k, _)| k.clone())
            .collect();
        for k in dead {
            if let Some((_, t, h)) = running.remove(&k)
                && h.join().is_err()
            {
                log(&format!("the job {k} panicked"));
                ended.push((
                    k.clone(),
                    Outcome {
                        target: t,
                        hall: None,
                        steps: vec![],
                        skip: Some(Skip::Error("the job panicked".into())),
                    },
                ));
            }
            due.insert(k, Instant::now() + opts.poll);
        }
        // Collect the jobs that ended.
        while let Ok((key, o)) = done_rx.try_recv() {
            if let Some((_, _, h)) = running.remove(&key) {
                let _ = h.join();
            }
            ended.push((key, o));
        }
        for (key, o) in ended {
            due.insert(key.clone(), Instant::now() + opts.poll);
            if let Some(h) = &o.hall {
                halls.insert(crate::paths::display(&o.target.path), h.clone());
            }
            let did = o
                .steps
                .iter()
                .any(|s| s.error.is_some() || !matches!(s.progress, crate::worker::Progress::Idle));
            if did && let Some((group, _)) = key.rsplit_once('|') {
                busy.insert(group.to_string(), Instant::now());
            }
            for line in progress_lines(&o) {
                log(&line);
            }
            let now = Timestamp::now();
            // A pause reaches every served repo's journal, not just the
            // reporting one (ADR 0017).
            let journals: Vec<Hall> = targets
                .iter()
                .filter_map(|(t, _)| halls.get(&crate::paths::display(&t.path)).cloned())
                .collect();
            let new_pause = match state::update(|s| -> Result<_> {
                let p = record_pause(s, std::slice::from_ref(&o), &journals, now)?;
                let sum = o.summary();
                // Keep the latest news per repo: an idle job doesn't hide
                // what another job just did.
                if did || o.skip.is_some() || !s.repos.iter().any(|r| r.path == sum.path) {
                    s.repos.retain(|r| r.path != sum.path);
                    s.repos.push(sum);
                }
                s.passes += 1;
                s.heartbeat = Some(now);
                Ok(p)
            })
            .and_then(|r| r)
            {
                Ok(p) => p,
                Err(e) => {
                    log(&format!(
                        "could not record {key} in the daemon state: {}",
                        e.message
                    ));
                    None
                }
            };
            if let Some(p) = new_pause {
                log(&format!(
                    "paused until {}: {}",
                    p.until
                        .map(|u| u.display_with_offset(jiff::tz::Offset::UTC).to_string())
                        .unwrap_or_default(),
                    p.reason
                ));
            }
        }
        if ctl.stop && running.is_empty() {
            break;
        }
        let doing = current.lock().map(|m| m.clone()).unwrap_or_default();
        let now_doing = (!doing.is_empty()).then(|| {
            doing
                .iter()
                .map(|(r, w)| format!("{r}: {w}"))
                .collect::<Vec<_>>()
                .join(" · ")
        });
        ctl.tick(now_doing);
        crate::daemon::nap(Duration::from_millis(200));
    }
    let stopped = Timestamp::now();
    let st = state::update(|s| {
        if s.pid == pid {
            s.heartbeat = None;
            s.current = None;
            s.stopped_at = Some(stopped);
        }
        s.clone()
    })?;
    for t in match &opts.repo {
        Some(t) => vec![t.clone()],
        None => targets::registered(),
    } {
        if let Ok(r) = targets::open(&t) {
            r.hall.live(&format!("daemon {pid} stopped"));
        }
    }
    log("daemon stopped");
    drop(lock);
    Ok(st)
}

/// Raises the soft open-file limit to the hard one, at most 10240. A login
/// service starts with few (256 under launchd), and the loop's first
/// round, or the one after a pause, opens a few hundred files at once
/// (ADR 0073). The old and new limits, when it changed.
#[allow(clippy::unnecessary_cast)] // rlim_t is not u64 on every Unix
#[cfg(unix)]
pub fn raise_open_files() -> Option<(u64, u64)> {
    const WANT: libc::rlim_t = 10240;
    let mut r = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit and setrlimit only read and write the struct we pass.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) != 0 {
            return None;
        }
        let target = WANT.min(r.rlim_max);
        if r.rlim_cur >= target {
            return None;
        }
        let before = r.rlim_cur;
        r.rlim_cur = target;
        if libc::setrlimit(libc::RLIMIT_NOFILE, &r) != 0 {
            return None;
        }
        Some((before as u64, target as u64))
    }
}

/// Windows has no such per-process limit to raise.
#[cfg(not(unix))]
pub fn raise_open_files() -> Option<(u64, u64)> {
    None
}

/// A repo started or stopped being skipped: one log line, and its entry in
/// the daemon state, so `hall daemon status` says why. Rounds in between
/// write neither (ADR 0089).
fn record_skip_change(change: &targets::Change) {
    let (line, path, entry) = match change {
        targets::Change::Skipped(t, skip) => {
            let o = Outcome {
                target: t.clone(),
                hall: None,
                steps: vec![],
                skip: Some(skip.clone()),
            };
            (
                format!("{}: skipped until it's back: {}", t.name, skip.note()),
                crate::paths::display(&t.path),
                Some(o.summary()),
            )
        }
        targets::Change::Back(t) => (
            format!("{}: back; its workers start again", t.name),
            crate::paths::display(&t.path),
            None,
        ),
    };
    log(&line);
    // Back: drop the skip entry, so the next pass is recorded even if idle.
    if let Err(e) = state::update(|s| {
        s.repos.retain(|r| r.path != path);
        if let Some(e) = entry {
            s.repos.push(e);
        }
    }) {
        log(&format!(
            "could not record {path} in the daemon state: {}",
            e.message
        ));
    }
}

/// What a pass did, one line per worker that did something.
fn progress_lines(o: &Outcome) -> Vec<String> {
    if let Some(s) = &o.skip {
        return vec![format!("{}: skipped: {}", o.target.name, s.note())];
    }
    o.steps
        .iter()
        .filter_map(|s| progress_line(s).map(|l| format!("{} {:9} {l}", s.repo, s.worker)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_check_cadence() {
        let start = Instant::now();
        let mut last = None;
        let mut reads = 0;
        for second in 0..=600 {
            login_if_due(
                &mut last,
                start + Duration::from_secs(second),
                DEFAULT_POLL,
                || {
                    reads += 1;
                },
            );
            assert_eq!(reads, 1 + second / 300);
        }
    }

    /// A login service's 256 open files are raised, up to the hard limit.
    #[allow(clippy::unnecessary_cast)]
    #[cfg(unix)]
    #[test]
    fn the_open_file_limit_is_raised() {
        let mut r = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: plain reads and writes of the struct we pass.
        unsafe {
            assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut r), 0);
            if r.rlim_max <= 256 {
                return;
            }
            r.rlim_cur = 256;
            assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &r), 0);
        }
        let want = r.rlim_max.min(10240) as u64;
        assert_eq!(raise_open_files(), Some((256, want)));
        // Already there: nothing to change.
        assert_eq!(raise_open_files(), None);
    }

    #[test]
    fn poll_intervals() {
        assert_eq!(parse_poll("250ms"), Some(Duration::from_millis(250)));
        assert_eq!(parse_poll("2s"), Some(Duration::from_secs(2)));
        assert_eq!(parse_poll("3"), Some(Duration::from_secs(3)));
        assert_eq!(parse_poll("1m"), Some(Duration::from_secs(60)));
        assert_eq!(parse_poll("soon"), None);
    }
}
