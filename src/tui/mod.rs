//! The terminal app (Stage 3, ADR 0022): `hall` with no arguments on a
//! terminal.
//!
//! It only reads: the journal, the index, `live.log`, the registry and the
//! daemon state. A file watcher on each repo's `<git-common-dir>/hallmark/`
//! marks the repo stale, and the app re-reads it once the writes settle.
//! Its actions (`r`, `p`, `x`, and each inbox entry's actions in your
//! office) run the same commands as the CLI, in-process. Closing it never
//! stops work. `t` follows the selected item's latest headless run, read
//! a whole line at a time from its stream in `runs/` (ADR 0041).
//!
//! [`App`] holds the state and handles keys; [`ui::draw`] renders it.
//! Neither needs a terminal, so tests drive them with ratatui's
//! `TestBackend`.

pub mod app;
pub mod data;
pub mod ui;

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event as TermEvent};
use jiff::Timestamp;

pub use app::{App, Effect, Input, Trace, UsageGroup, View};

use crate::error::{HallError, Result};
use crate::output::Response;
use crate::repo::user_dir;

/// Quiet time after the last file change before re-reading a repo.
const SETTLE: Duration = Duration::from_millis(250);
/// The longest a busy repo waits for a re-read while it keeps changing.
const MAX_WAIT: Duration = Duration::from_secs(1);
/// The slow tick: clock, daemon state, and a full re-read when the watcher
/// isn't available.
const TICK: Duration = Duration::from_secs(2);
/// How often the Trace view reads what its run wrote since the last look.
const TRACE_POLL: Duration = Duration::from_millis(500);

/// Opens the app on the repo at `cwd` (or the first registered one).
pub fn run(cwd: &Path) -> Result<Response> {
    let _running = crate::instances::register(crate::instances::Kind::App, cwd);
    let mut app = App::load(cwd, &user_dir().join("repos.json"));
    app.daemon = crate::daemon::state::load();
    let (tx, rx) = channel::<PathBuf>();
    let watcher = watch(&app, tx);
    // try_init enters raw mode and the alternate screen, and installs a
    // panic hook that restores the terminal before the panic prints.
    let mut terminal = ratatui::try_init().map_err(|e| {
        HallError::internal(format!("could not open the terminal app: {e}"))
            .next(["hall status", "hall inbox"])
    })?;
    let r = event_loop(&mut terminal, &mut app, &rx, watcher.is_some());
    ratatui::restore();
    drop(watcher);
    match r? {
        Exit::Quit => Ok(Response::raw(None)),
        Exit::Updated(exe) => restart(&exe),
    }
}

/// Why the event loop ended.
enum Exit {
    Quit,
    /// `hall` was replaced on disk (`hall update`): this process still runs
    /// the old build, which must not keep reading, or syncing, the journal.
    Updated(PathBuf),
}

/// The running executable as it is on disk: a new install changes it.
#[derive(Debug, Clone, PartialEq)]
struct Build {
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    inode: u64,
}

impl Build {
    /// `exe` is resolved once at startup: on Linux `current_exe()` turns into
    /// "... (deleted)" once an update renames a new binary over this one.
    fn of(exe: &Path) -> Option<Build> {
        let m = std::fs::metadata(exe).ok()?;
        Some(Build {
            len: m.len(),
            modified: m.modified().ok(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&m),
        })
    }
}

/// Runs the new `hall` in this terminal, with the same arguments.
#[cfg(unix)]
fn restart(exe: &Path) -> Result<Response> {
    use std::os::unix::process::CommandExt;
    let e = crate::process::command(exe)
        .args(std::env::args_os().skip(1))
        .exec();
    Err(
        HallError::internal(format!("hall was updated, and restarting it failed: {e}"))
            .next(["hall"]),
    )
}

#[cfg(not(unix))]
fn restart(_exe: &Path) -> Result<Response> {
    Ok(Response::raw(Some(serde_json::json!(
        "hall was updated: run `hall` again to open the new version"
    ))))
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    rx: &Receiver<PathBuf>,
    watching: bool,
) -> Result<Exit> {
    let exe = std::env::current_exe().ok();
    let build = exe.as_deref().and_then(Build::of);
    let mut stale: BTreeSet<usize> = BTreeSet::new();
    let mut first_change: Option<Instant> = None;
    let mut last_change = Instant::now();
    let mut last_tick = Instant::now();
    let mut last_trace = Instant::now();
    let mut redraw = true;
    let mut waiting = app.inbox().len();
    loop {
        if redraw {
            terminal.draw(|f| ui::draw(f, app))?;
            redraw = false;
        }
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                TermEvent::Key(k) => {
                    match app.handle_key(k) {
                        Effect::Quit => return Ok(Exit::Quit),
                        Effect::Open { target, fallback } => {
                            if open(&target).is_err() {
                                app.open_failed(&fallback);
                            }
                        }
                        Effect::Run { program, args, cwd } => {
                            ratatui::restore();
                            let r = run_here(&program, &args, &cwd);
                            *terminal = ratatui::try_init().map_err(|e| {
                                HallError::internal(format!(
                                    "could not reopen the terminal app: {e}"
                                ))
                            })?;
                            terminal.clear()?;
                            app.now = Timestamp::now();
                            app.ran(&program, r);
                        }
                        Effect::None => {}
                    }
                    redraw = true;
                }
                TermEvent::Resize(..) => {
                    terminal.autoresize()?;
                    redraw = true;
                }
                _ => {}
            }
        }
        while let Ok(p) = rx.try_recv() {
            if let Some(i) = repo_for(app, &p) {
                stale.insert(i);
                last_change = Instant::now();
                first_change.get_or_insert(last_change);
            }
        }
        if let Some(first) = first_change
            && (last_change.elapsed() >= SETTLE || first.elapsed() >= MAX_WAIT)
        {
            app.now = Timestamp::now();
            for i in std::mem::take(&mut stale) {
                app.reload_repo(i);
            }
            first_change = None;
            redraw = true;
        }
        // A run grows a line at a time; the Trace view reads only what's new.
        if app.view == View::Trace && last_trace.elapsed() >= TRACE_POLL {
            last_trace = Instant::now();
            if app.poll_trace() {
                redraw = true;
            }
        }
        if last_tick.elapsed() >= TICK {
            last_tick = Instant::now();
            if let (Some(exe), Some(old)) = (&exe, &build)
                && Build::of(exe).is_some_and(|b| &b != old)
            {
                return Ok(Exit::Updated(exe.clone()));
            }
            app.now = Timestamp::now();
            app.daemon = crate::daemon::state::load();
            if !watching {
                for i in 0..app.repos.len() {
                    app.reload_repo(i);
                }
            }
            redraw = true;
        }
        // The bell rings when something new lands in your office.
        if redraw {
            let now_waiting = app.inbox().len();
            if now_waiting > waiting {
                let _ = std::io::stdout().write_all(b"\x07");
                let _ = std::io::stdout().flush();
            }
            waiting = now_waiting;
        }
    }
}

/// Which repo a changed path belongs to. Writes the app itself causes (the
/// index catching up) and temporary files are ignored.
fn repo_for(app: &App, p: &Path) -> Option<usize> {
    let name = p.file_name()?.to_string_lossy();
    if name.starts_with("index.sqlite") || name.ends_with(".tmp") || name == ".lock" {
        return None;
    }
    let p = crate::paths::normalize(p);
    app.repos.iter().position(|r| {
        r.hall()
            .is_some_and(|h| crate::paths::is_within(&p, &crate::paths::normalize(&h.root)))
    })
}

/// Watches every initialized repo's journal directory. `None` when the
/// platform watcher can't start; the slow tick then re-reads instead.
fn watch(app: &App, tx: std::sync::mpsc::Sender<PathBuf>) -> Option<::notify::RecommendedWatcher> {
    use ::notify::{RecursiveMode, Watcher};
    let mut w = ::notify::recommended_watcher(move |res: ::notify::Result<::notify::Event>| {
        if let Ok(ev) = res {
            for p in ev.paths {
                let _ = tx.send(p);
            }
        }
    })
    .ok()?;
    let mut any = false;
    for r in &app.repos {
        if let Some(h) = r.hall()
            && w.watch(&h.root, RecursiveMode::Recursive).is_ok()
        {
            any = true;
        }
    }
    any.then_some(w)
}

/// Runs a program on this terminal and waits for it (`claude --resume`).
/// On Windows it goes through `cmd /C`, which finds `.cmd` shims.
fn run_here(
    program: &str,
    args: &[String],
    cwd: &Path,
) -> std::io::Result<std::process::ExitStatus> {
    let mut c = if cfg!(windows) {
        let mut c = crate::process::command("cmd");
        c.arg("/C").arg(program);
        c
    } else {
        crate::process::command(program)
    };
    c.args(args).current_dir(cwd).status()
}

/// Opens a folder or URL with the system opener, without waiting for it.
pub fn open(target: &str) -> std::io::Result<()> {
    let mut c = if cfg!(target_os = "macos") {
        crate::process::command("open")
    } else if cfg!(windows) {
        crate::process::command("explorer")
    } else {
        crate::process::command("xdg-open")
    };
    let mut child = c
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reap it in the background so it never blocks the app.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
