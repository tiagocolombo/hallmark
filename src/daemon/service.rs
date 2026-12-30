//! `hall daemon start|stop --at-login`: a user-level login service labelled
//! `dev.hallmark.daemon` that runs `<this binary> daemon run`.
//!
//! - macOS: a launchd agent (`~/Library/LaunchAgents`), through
//!   service-manager.
//! - Linux: a `systemd --user` unit, through service-manager.
//! - Windows: service-manager only knows system services there, so a Task
//!   Scheduler task (`schtasks /SC ONLOGON`) instead.
//!
//! It never restarts the daemon on its own: `hall daemon stop` means
//! stopped.
//!
//! There is one login service per person, so only the person's own hall
//! touches it ([`refusal`], ADR 0110): not one with another home, nor a
//! build in a linked worktree. [`check`] finds a service that names a
//! missing binary or another home, and repairs it.
//!
//! For tests: `HALL_DAEMON_SERVICE_DRY=1` reports the definition without
//! installing anything, and `HALL_DAEMON_SERVICE_DIR=<dir>` keeps the
//! definition in that directory, with a stand-in manager that only notes
//! what it was asked in `manager.log` there.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::error::{ErrorCode, HallError, Result};

use super::service_file::{Format, Named};
use super::state;

pub const LABEL: &str = "dev.hallmark.daemon";

/// Passed to the service, when set: launchd and systemd start it with a
/// bare environment, where `claude`, `git` and `gh` may not be found.
const PASS_ENV: &[&str] = &["PATH", "HALL_CLAUDE", "HALL_GH"];

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ServiceOut {
    pub label: String,
    /// launchd, systemd, schtasks, or another service-manager kind.
    pub manager: String,
    /// install or uninstall.
    pub action: String,
    /// True when `HALL_DAEMON_SERVICE_DRY` is set: nothing was touched.
    pub dry_run: bool,
    /// Whether the service was added or removed by this call.
    pub changed: bool,
    /// Why this hall left the login service alone, when it did: it isn't
    /// the installed hall with your own home.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_alone: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    /// The environment variables passed to the service (names only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// What gets installed, in the manager's words.
    pub definition: String,
}

pub fn dry_run() -> bool {
    std::env::var("HALL_DAEMON_SERVICE_DRY").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// A test's stand-in for the real place and manager.
fn fake_dir() -> Option<PathBuf> {
    std::env::var_os("HALL_DAEMON_SERVICE_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// The account's service outlives the shell's XDG_DATA_HOME override.
fn owner_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let data = dirs::home_dir()?.join(".local/share");
    #[cfg(not(target_os = "linux"))]
    let data = dirs::data_dir()?;
    Some(data.join("hallmark"))
}

fn same_home(home: &Path, own: &Path) -> bool {
    if !home.is_absolute() || !own.is_absolute() {
        return false;
    }
    // An exact default may not have been created yet. For aliases let
    // the filesystem resolve symlinks before any following parent.
    home == own
        || matches!(
            (dunce::canonicalize(home), dunce::canonicalize(own)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// Why this hall must leave the person's login service alone, not even
/// reading it; `None` when it may touch it.
fn refusal() -> Option<String> {
    let Some(own) = owner_dir() else {
        return Some("could not verify your data directory".into());
    };
    let home = crate::repo::user_dir();
    if !same_home(&home, &own) {
        return Some(format!(
            "this hall uses another home ({}), not yours ({})",
            crate::paths::display(&home),
            crate::paths::display(&own)
        ));
    }
    if fake_dir().is_none() {
        if cfg!(test) {
            return Some("this is a test".into());
        }
        // Another HOME moves the default home too, but launchd and systemd
        // would still be the person's.
        let (Some(account), Some(env)) = (account_home(), dirs::home_dir()) else {
            return Some("could not verify your home directory".into());
        };
        if !same_home(&account, &env) {
            return Some(format!(
                "this hall runs with another home directory ({}), not yours ({})",
                crate::paths::display(&env),
                crate::paths::display(&account)
            ));
        }
    }
    let Ok(program) = program() else {
        return Some("this hall's own binary is gone".into());
    };
    match build_checkout(&program) {
        Some((root, true)) => Some(format!(
            "this hall is a build in a linked worktree ({})",
            crate::paths::display(&root)
        )),
        _ => None,
    }
}

/// The home directory of the account, whatever `HOME` says.
#[cfg(unix)]
fn account_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buf: Vec<libc::c_char> = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: getpwuid_r fills `pw`, whose strings point into `buf`; both
    // outlive the read of `pw_dir`, which is copied out.
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let r = libc::getpwuid_r(
            libc::getuid(),
            &mut pw,
            buf.as_mut_ptr(),
            buf.len(),
            &mut found,
        );
        if r != 0 || found.is_null() || pw.pw_dir.is_null() {
            return None;
        }
        let dir = std::ffi::CStr::from_ptr(pw.pw_dir).to_bytes().to_vec();
        Some(PathBuf::from(OsString::from_vec(dir)))
    }
}

/// Windows asks the system for the home directory, never the environment.
#[cfg(not(unix))]
fn account_home() -> Option<PathBuf> {
    dirs::home_dir()
}

/// The checkout `exe` was built in, and whether that is a linked worktree;
/// `None` for an installed hall.
fn build_checkout(exe: &Path) -> Option<(PathBuf, bool)> {
    let root = exe.ancestors().skip(1).find(|d| d.join(".git").exists())?;
    // A linked worktree's `.git` is a file that names its git directory.
    let linked = std::fs::read_to_string(root.join(".git"))
        .is_ok_and(|t| t.replace('\\', "/").contains("/worktrees/"));
    let built = exe
        .strip_prefix(root)
        .is_ok_and(|p| p.iter().any(|c| c == "target"));
    (linked || built).then(|| (root.to_path_buf(), linked))
}

fn manager_name() -> String {
    if cfg!(windows) {
        return "schtasks".into();
    }
    match service_manager::ServiceManagerKind::native() {
        Ok(k) => format!("{k:?}").to_lowercase(),
        Err(_) => "none".into(),
    }
}

fn program() -> Result<PathBuf> {
    Ok(dunce::canonicalize(std::env::current_exe()?)?)
}

fn args() -> Vec<String> {
    vec!["daemon".into(), "run".into()]
}

fn env() -> Vec<(String, String)> {
    let home = owner_dir()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    PASS_ENV
        .iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
        .chain([("HALL_HOME".to_string(), home)])
        .collect()
}

fn definition(manager: &str, program: &str) -> String {
    let cmd = format!("{program} daemon run");
    match manager {
        "launchd" => format!(
            "launchd agent {LABEL} (~/Library/LaunchAgents/{LABEL}.plist): RunAtLoad, no KeepAlive, runs `{cmd}`"
        ),
        "systemd" => format!(
            "systemd --user unit hallmark-daemon.service: WantedBy=default.target, Restart=no, runs `{cmd}`"
        ),
        "schtasks" => format!(
            "schtasks /Create /SC ONLOGON /TN {LABEL} /TR \"\\\"{program}\\\" daemon run\" /F"
        ),
        other => format!("{other} service {LABEL}: runs `{cmd}`"),
    }
}

fn out(action: &str, changed: bool, left_alone: Option<String>) -> Result<ServiceOut> {
    let manager = manager_name();
    let program = crate::paths::display(&program()?);
    Ok(ServiceOut {
        label: LABEL.into(),
        definition: definition(&manager, &program),
        manager,
        action: action.into(),
        dry_run: dry_run(),
        changed,
        left_alone,
        program,
        args: args(),
        env: env().into_iter().map(|(k, _)| k).collect(),
    })
}

fn failed(what: &str, e: impl std::fmt::Display) -> HallError {
    HallError::new(
        ErrorCode::CommandFailed,
        format!("could not {what} the login service {LABEL}: {e}"),
    )
    .next(["hall daemon start", "hall doctor"])
}

/// Installs (or refreshes) the login service.
pub fn install() -> Result<ServiceOut> {
    if !dry_run()
        && let Some(why) = refusal()
    {
        return out("install", false, Some(why));
    }
    locked(|| {
        let was = installed()?;
        if !dry_run() {
            let program = program()?;
            match fake_dir() {
                Some(_) => write_definition(&program).and_then(|()| fake_manager("load")),
                None => imp::install(&program, &env()),
            }
            .map_err(|e| failed("install", e))?;
        }
        std::fs::write(installed_marker(), LABEL)?;
        out("install", !was, None)
    })
}

/// Removes the login service. Removing nothing is fine.
pub fn uninstall() -> Result<ServiceOut> {
    if !dry_run()
        && let Some(why) = refusal()
    {
        return out("uninstall", false, Some(why));
    }
    locked(|| {
        let was = installed()?;
        if was && !dry_run() {
            match fake_dir() {
                Some(_) => fake_manager("remove"),
                None => imp::uninstall(),
            }
            .and_then(|()| remove_definition())
            .map_err(|e| failed("remove", e))?;
        }
        let _ = std::fs::remove_file(installed_marker());
        out("uninstall", was, None)
    })
}

/// Is the login service installed? (`hall daemon status`.) No, for a hall
/// that must leave it alone.
pub fn installed() -> Result<bool> {
    if dry_run() {
        return Ok(turned_on());
    }
    if refusal().is_some() {
        return Ok(false);
    }
    match definition_path() {
        Some(p) => Ok(p.exists()),
        None => Ok(imp::query().map_err(|e| failed("query", e))?.is_some()),
    }
}

/// Simulations have their own consent, never the account's repair opt-in.
fn installed_marker() -> PathBuf {
    if dry_run() {
        return state::dir().join("at-login.dry");
    }
    match fake_dir() {
        Some(dir) => dir.join("at-login.fake"),
        None => state::dir().join("at-login"),
    }
}

pub fn turned_on() -> bool {
    installed_marker().exists()
}

/// One change of the login service at a time, so a repair never brings back
/// the one `hall daemon stop --at-login` is removing.
fn locked<R>(f: impl FnOnce() -> Result<R>) -> Result<R> {
    std::fs::create_dir_all(state::dir())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state::dir().join("login.lock"))?;
    fs4::FileExt::lock(&lock)?;
    f()
}

/// The file with the definition; `None` when the real manager keeps it
/// itself (Task Scheduler).
fn definition_path() -> Option<PathBuf> {
    let dir = match fake_dir() {
        Some(d) => d,
        None if cfg!(windows) => return None,
        None if cfg!(target_os = "macos") => dirs::home_dir()?.join("Library/LaunchAgents"),
        None => dirs::config_dir()?.join("systemd/user"),
    };
    Some(dir.join(Format::native().file_name()))
}

fn render(program: &Path, env: &[(String, String)]) -> String {
    Format::native().render(
        &program.to_string_lossy(),
        env,
        &state::dir().to_string_lossy(),
    )
}

/// Writes the definition and loads nothing.
fn write_definition(program: &Path) -> std::io::Result<()> {
    let Some(path) = definition_path() else {
        return imp::install(program, &env());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, render(program, &env()))?;
    std::fs::rename(&tmp, &path)
}

/// The manager removes its file too, except perhaps one it never loaded.
fn remove_definition() -> std::io::Result<()> {
    match definition_path().map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The stand-in manager notes what it was asked.
fn fake_manager(what: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(fake_dir().unwrap_or_default().join("manager.log"))?;
    writeln!(f, "{what} {LABEL}")
}

/// What [`check`] found, and did.
#[derive(Debug, Clone, PartialEq)]
pub enum Login {
    /// There is no login service, or this is a dry run.
    Absent,
    /// This hall must not touch it: why.
    LeftAlone(String),
    /// It runs this program.
    Healthy(String),
    /// What is wrong with it, and why it wasn't repaired.
    Faulty { faults: String, why: String },
    /// What was wrong with it, and the program it runs now.
    Repaired { faults: String, program: String },
}

/// Looks at the login service, and repairs one that names a missing binary
/// or another home when start at login is turned on. A healthy one costs
/// reading its definition.
///
/// A repair only rewrites the definition, which is read at the next login.
/// Loading it now would run it, starting a daemon the person stopped, and
/// unloading the old one could kill the daemon that is doing the repair.
pub fn check() -> Result<Login> {
    if dry_run() {
        return Ok(Login::Absent);
    }
    if let Some(why) = refusal() {
        return Ok(Login::LeftAlone(why));
    }
    let faults = match look()? {
        Login::Faulty { faults, .. } if turned_on() => faults,
        other => return Ok(other),
    };
    let program = program()?;
    if let Some((root, _)) = build_checkout(&program) {
        let why = format!(
            "this hall is a build in {}, not the installed one",
            crate::paths::display(&root)
        );
        return Ok(Login::Faulty { faults, why });
    }
    locked(|| match look()? {
        // Again, under the lock: another hall may have repaired or removed
        // it since.
        Login::Faulty { faults, .. } if turned_on() => {
            write_definition(&program).map_err(|e| failed("repair", e))?;
            Ok(Login::Repaired {
                faults,
                program: crate::paths::display(&program),
            })
        }
        other => Ok(other),
    })
}

/// [`check`] without the repair.
fn look() -> Result<Login> {
    let bytes = match definition_path() {
        Some(p) => match std::fs::read(p) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(failed("read", e)),
        },
        None => imp::query().map_err(|e| failed("query", e))?,
    };
    let Some(bytes) = bytes else {
        return Ok(Login::Absent);
    };
    let Some(named) = Format::native().parse(&bytes) else {
        return Err(failed("read", "its definition doesn't say what it runs"));
    };
    let own = owner_dir().ok_or_else(|| failed("read", "unknown data directory"))?;
    let faults = faults(&named, &own);
    Ok(if faults.is_empty() {
        Login::Healthy(named.program)
    } else {
        Login::Faulty {
            faults: faults.join(" and "),
            why: "start at login isn't turned on".into(),
        }
    })
}

fn faults(named: &Named, own: &Path) -> Vec<String> {
    let mut f = Vec::new();
    if !Path::new(&named.program).exists() {
        f.push(format!("a missing binary ({})", named.program));
    }
    if let Some(h) = &named.home
        && !same_home(Path::new(h), own)
    {
        f.push(format!(
            "another home ({h}, not {})",
            crate::paths::display(own)
        ));
    }
    f
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    use service_manager::{
        RestartPolicy, ServiceInstallCtx, ServiceLabel, ServiceLevel, ServiceManager,
        ServiceUninstallCtx,
    };

    fn label() -> std::io::Result<ServiceLabel> {
        LABEL.parse()
    }

    fn manager() -> std::io::Result<Box<dyn ServiceManager>> {
        let mut m = <dyn ServiceManager>::native()?;
        m.set_level(ServiceLevel::User)?;
        if !m.available()? {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "no user-level service manager is available",
            ));
        }
        Ok(m)
    }

    pub fn install(program: &Path, env: &[(String, String)]) -> std::io::Result<()> {
        manager()?.install(ServiceInstallCtx {
            label: label()?,
            program: program.to_path_buf(),
            args: super::args().into_iter().map(OsString::from).collect(),
            // The same text a repair writes.
            contents: Some(render(program, env)),
            username: None,
            working_directory: Some(state::dir()),
            environment: Some(env.to_vec()),
            autostart: true,
            restart_policy: RestartPolicy::Never,
        })
    }

    pub fn uninstall() -> std::io::Result<()> {
        manager()?.uninstall(ServiceUninstallCtx { label: label()? })
    }

    /// Only for a manager without a definition file: there is none here.
    pub fn query() -> std::io::Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    fn schtasks(args: &[OsString]) -> std::io::Result<std::process::Output> {
        crate::process::command("schtasks").args(args).output()
    }

    fn check(o: std::process::Output) -> std::io::Result<()> {
        if o.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                String::from_utf8_lossy(&o.stderr).trim().to_string(),
            ))
        }
    }

    pub fn install(program: &Path, _env: &[(String, String)]) -> std::io::Result<()> {
        let tr = format!("\"{}\" daemon run", program.display());
        let args: Vec<OsString> = ["/Create", "/SC", "ONLOGON", "/TN", LABEL, "/TR"]
            .iter()
            .map(OsString::from)
            .chain([OsString::from(tr), OsString::from("/F")])
            .collect();
        check(schtasks(&args)?)
    }

    pub fn uninstall() -> std::io::Result<()> {
        let args: Vec<OsString> = ["/Delete", "/TN", LABEL, "/F"]
            .iter()
            .map(OsString::from)
            .collect();
        check(schtasks(&args)?)
    }

    /// The task's definition; `None` when there is no such task.
    pub fn query() -> std::io::Result<Option<Vec<u8>>> {
        let args: Vec<OsString> = ["/Query", "/TN", LABEL, "/XML"]
            .iter()
            .map(OsString::from)
            .collect();
        let o = schtasks(&args)?;
        Ok(o.status.success().then_some(o.stdout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever a test forgets to set, it never reaches the real service.
    #[test]
    fn a_test_never_touches_the_login_service() {
        if fake_dir().is_none() {
            assert!(refusal().is_some());
        }
    }

    #[test]
    fn tells_an_installed_hall_from_a_build() {
        let d = tempfile::tempdir().unwrap();
        let main = d.path().join("app");
        let linked = d.path().join("app-H-0001");
        std::fs::create_dir_all(main.join(".git")).unwrap();
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::write(
            linked.join(".git"),
            "gitdir: /src/app/.git/worktrees/app-H-0001\n",
        )
        .unwrap();
        assert_eq!(
            build_checkout(&linked.join("target/debug/hall")),
            Some((linked.clone(), true))
        );
        assert_eq!(
            build_checkout(&main.join("target/debug/hall")),
            Some((main.clone(), false))
        );
        assert_eq!(build_checkout(&main.join("bin/hall")), None);
        assert_eq!(build_checkout(&d.path().join("bin/hall")), None);
    }

    #[test]
    fn names_each_fault() {
        let d = tempfile::tempdir().unwrap();
        let own = d.path().join("home");
        let exe = d.path().join("hall");
        std::fs::write(&exe, "").unwrap();
        let named = |program: &Path, home: Option<&Path>| Named {
            program: program.to_string_lossy().into_owned(),
            home: home.map(|h| h.to_string_lossy().into_owned()),
        };
        assert!(faults(&named(&exe, None), &own).is_empty());
        assert!(faults(&named(&exe, Some(&own)), &own).is_empty());
        let gone = d.path().join("gone");
        let f = faults(&named(&gone, Some(&own)), &own);
        assert_eq!(f.len(), 1);
        assert!(f[0].starts_with("a missing binary"), "{f:?}");
        let f = faults(&named(&exe, Some(&gone)), &own);
        assert_eq!(f.len(), 1);
        assert!(f[0].starts_with("another home"), "{f:?}");
        assert_eq!(faults(&named(&gone, Some(&gone)), &own).len(), 2);
    }
}
