//! Welcome (ADR 0100): the first project, from a name and what the person
//! wants to build. `GET /api/welcome` says where it is; `POST /api/welcome`
//! starts it, or tries it again. The work is one background run of `hall
//! project new`, which makes the project and plans its brief.
//!
//! What was asked is kept in `<user data dir>/welcome`, so any `hall web`
//! shows the same project. Where it is isn't kept but read: the registry has
//! the project, its journal has the plan, and a lock is held for as long as
//! a run goes. On Unix the run itself holds the lock too, as its stdin, so
//! it still counts when the server that started it is gone.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::run_hall;
use crate::commands::init::{RegisteredRepo, Registry};
use crate::commands::project;
use crate::error::{HallError, Result};
use crate::instances::write_private;
use crate::paths;
use crate::plans::{self, Plan};
use crate::repo::{Repo, user_dir};

const STOPPED: &str = "It stopped before it finished, perhaps because hall was closed.";

/// What the person asked for, and how the last run for it ended.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    name: String,
    /// The project's folder, as the registry names it.
    path: String,
    brief: String,
    /// A run finished with a plan.
    done: bool,
    /// Why the last run failed. Neither this nor `done`: it goes on, or it
    /// was cut off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    /// Nothing asked yet: the page shows the form.
    New,
    Creating,
    Planning,
    Failed,
    Replanning,
    Planned,
}

/// The reply of `/api/welcome`.
#[derive(Debug, Serialize)]
struct Status {
    state: State,
    /// The project exists, so trying again only plans it.
    registered: bool,
    name: Option<String>,
    path: Option<String>,
    brief: Option<String>,
    error: Option<String>,
    plan: Option<Plan>,
}

fn dir() -> PathBuf {
    user_dir().join("welcome")
}

fn record() -> Option<Record> {
    let text = std::fs::read_to_string(dir().join("state.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn save(r: &Record) -> Result<()> {
    let text = serde_json::to_string_pretty(r)?;
    Ok(write_private(&dir().join("state.json"), text.as_bytes())?)
}

fn lock_file() -> std::io::Result<File> {
    std::fs::create_dir_all(dir())?;
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir().join("lock"))
}

/// The claim a run holds from its start to its end; None when one is going.
/// A reader has it for a moment, so it is asked for more than once.
fn claim() -> Result<Option<File>> {
    let lock = lock_file()?;
    for _ in 0..20 {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => crate::daemon::nap(Duration::from_millis(25)),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    Ok(None)
}

/// Where the first project is. No run starts while it is read.
fn status() -> Result<Status> {
    let lock = lock_file()?;
    match lock.try_lock_shared() {
        Ok(()) => read(false),
        Err(TryLockError::WouldBlock) => read(true),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

fn read(running: bool) -> Result<Status> {
    let mut s = Status {
        state: if running { State::Creating } else { State::New },
        registered: false,
        name: None,
        path: None,
        brief: None,
        error: None,
        plan: None,
    };
    let Some(r) = record() else { return Ok(s) };
    let entry = registered(&r);
    // Made, planned, and since taken out of the registry: not a project now.
    if entry.is_none() && r.done && !running {
        return Ok(s);
    }
    s.registered = entry.is_some();
    // As the registry has them: the name may have been changed since.
    let (name, path) = match &entry {
        Some(e) => (e.name.clone(), e.path.clone()),
        None => (r.name, r.path),
    };
    s.name = Some(name);
    s.path = Some(path);
    s.brief = Some(r.brief);
    if running {
        if s.registered {
            s.state = State::Planning;
        }
        return Ok(s);
    }
    let mut plan = None;
    let mut replanning = false;
    if let Some(Ok(repo)) = entry.map(|e| Repo::discover(Path::new(&e.path)))
        && let Some(p) = project::brief_plan(&repo)
    {
        replanning = !p.held.is_empty() && plans::is_planning(&repo.hall, p.id);
        // The answers are in the inbox, not in the plan's journal.
        plan = Some(plans::with_answers(&repo.index()?, p)?);
    }
    if plan.is_some() {
        s.state = if replanning {
            State::Replanning
        } else {
            State::Planned
        };
        s.plan = plan;
    } else {
        s.state = State::Failed;
        s.error = Some(r.error.unwrap_or_else(|| STOPPED.into()));
    }
    Ok(s)
}

fn registered(r: &Record) -> Option<RegisteredRepo> {
    let path = paths::display(&paths::normalize(Path::new(&r.path)));
    Registry::load().repos.into_iter().find(|e| e.path == path)
}

/// Whether hall web opens on Welcome: no project is registered, or the only
/// one is Welcome's own and nothing is built from its plan yet.
pub fn opens() -> bool {
    let reg = Registry::load();
    match reg.repos.as_slice() {
        [] => true,
        [one] => {
            let Some(r) = record() else { return false };
            let ours = registered(&r).is_some_and(|e| e.path == one.path);
            ours && status().is_ok_and(|s| match s.state {
                State::New => false,
                State::Creating | State::Planning => true,
                State::Failed => !r.done,
                State::Planned | State::Replanning => s.plan.is_some_and(|p| p.applied.is_empty()),
            })
        }
        _ => false,
    }
}

/// Whether a bare `hall` opens hall web instead of the terminal app.
pub fn greets() -> bool {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    let desktop = cfg!(any(target_os = "macos", windows));
    let opener = desktop || crate::gh::which("xdg-open").is_some();
    greeting(has_browser(set, opener, desktop), opens)
}

/// Welcome greets only where a browser can show it and it is there to open.
fn greeting(browser: bool, opens: impl FnOnce() -> bool) -> bool {
    browser && opens()
}

/// Whether a browser can open on this screen: not over SSH, and elsewhere
/// than macOS and Windows (`desktop`) only with a display.
fn has_browser(set: impl Fn(&str) -> bool, opener: bool, desktop: bool) -> bool {
    let away = set("SSH_CONNECTION") || set("SSH_TTY");
    let screen = desktop || set("DISPLAY") || set("WAYLAND_DISPLAY");
    !away && opener && screen
}

pub fn get() -> Result<Value> {
    Ok(json!(status()?))
}

/// `POST /api/welcome {"name", "brief"}`, or `{"retry": true}`: starts the
/// run unless one is going or the project is there already, and says where
/// it is. A name or a brief that won't do is an error, and creates nothing.
pub fn post(exe: &Path, body: &Value) -> Result<Value> {
    let Some(lock) = claim()? else { return get() };
    let now = read(false)?;
    let asked = if body["retry"] == true {
        now.state == State::Failed
    } else {
        !now.registered
    };
    if !asked {
        return Ok(json!(now));
    }
    let record = match (now.name, now.path, now.brief) {
        (Some(name), Some(path), Some(brief)) if body["retry"] == true => Record {
            name,
            path,
            brief,
            done: false,
            error: None,
        },
        _ => {
            let text = |k: &str| body[k].as_str().unwrap_or_default();
            let (name, brief) = (text("name").trim(), text("brief"));
            if name.is_empty() {
                return Err(HallError::usage("Give the project a name."));
            }
            if brief.trim().is_empty() {
                return Err(HallError::usage("Say what you want to build."));
            }
            Record {
                path: paths::display(&project::vacant(name)?),
                name: name.into(),
                brief: brief.into(),
                done: false,
                error: None,
            }
        }
    };
    // In a file: a long brief doesn't fit in a command's arguments.
    let brief = dir().join("brief.md");
    write_private(&brief, record.brief.as_bytes())?;
    save(&record)?;
    let stdin = lock.try_clone()?.into();
    let exe = exe.to_path_buf();
    std::thread::spawn(move || run(&exe, record, &brief, lock, stdin));
    get()
}

/// Makes the project and plans it, then writes down how that ended.
fn run(exe: &Path, mut r: Record, brief: &Path, lock: File, stdin: Stdio) {
    let args = [
        "project".into(),
        "new".into(),
        "--path".into(),
        r.path.clone(),
        "--brief-file".into(),
        paths::display(brief),
        "--".into(),
        r.name.clone(),
    ];
    let ran = run_hall(exe, &dir(), &args, stdin);
    r.error = match ran {
        Err(e) => Some(e.message),
        Ok(v) => {
            let reply = &v["reply"];
            reply["error"]["message"]
                .as_str()
                .or(reply["planning_failed"].as_str())
                .map(str::to_string)
                .or_else(|| reply["plan"].is_null().then(|| "No plan was made.".into()))
        }
    };
    r.done = r.error.is_none();
    // Not saved, it reads as cut off, or as planned when it has its plan.
    let _ = save(&r);
    let _ = lock.unlock();
}

#[cfg(test)]
mod tests {
    use super::{greeting, has_browser};

    #[test]
    fn welcome_greets_only_with_a_browser_and_something_to_open() {
        assert!(greeting(true, || true));
        // A project is registered: the terminal app, as before.
        assert!(!greeting(true, || false));
        assert!(!greeting(false, || true));
        assert!(!greeting(false, || false));
    }

    #[test]
    fn a_browser_needs_a_screen_of_this_machine() {
        let with = |vars: &'static [&str]| move |k: &str| vars.contains(&k);
        assert!(has_browser(with(&[]), true, true));
        assert!(has_browser(with(&["DISPLAY"]), true, false));
        assert!(has_browser(with(&["WAYLAND_DISPLAY"]), true, false));
        assert!(!has_browser(with(&[]), true, false));
        assert!(!has_browser(with(&["DISPLAY"]), false, false));
        assert!(!has_browser(with(&["SSH_CONNECTION"]), true, true));
        assert!(!has_browser(with(&["SSH_TTY", "DISPLAY"]), true, false));
    }
}
