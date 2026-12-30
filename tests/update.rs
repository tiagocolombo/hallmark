//! `hall update`: the latest commit on main, read from a local source
//! repository, and a fake `cargo` that logs what it was asked to install.
//! Nothing is built or fetched from the network.

use std::path::{Path, PathBuf};
use std::process::Output;

use assert_cmd::Command;

use crate::common::{Env, Reply, git, p, reply};

/// A bare repository whose `main` is the test repo's one commit, and that
/// commit. git takes a path where cargo would need a URL; the fake cargo
/// doesn't mind.
fn source(env: &Env) -> (String, String) {
    let bare = env.root.join("source.git");
    git(
        &env.root,
        &["clone", "-q", "--bare", &p(&env.repo), &p(&bare)],
    );
    let sha = git(&bare, &["rev-parse", "main"]).trim().to_string();
    (p(&bare), sha)
}

/// A copy of `hall` installed at `<root>/inst/bin`, as cargo would put it.
fn installed(env: &Env) -> PathBuf {
    let bin = env.root.join("inst").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join(Path::new(env!("CARGO_BIN_EXE_hall")).file_name().unwrap());
    std::fs::copy(env!("CARGO_BIN_EXE_hall"), &exe).unwrap();
    exe
}

/// Runs the copied `hall`. On Linux, exec fails with "Text file busy" while
/// any process still holds the file open for writing: a test on another
/// thread can fork just as [`installed`] writes the copy, and its child keeps
/// that descriptor until it execs. It closes within moments, so try again.
fn output(c: &mut Command) -> Output {
    for _ in 0..50 {
        match c.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                hallmark::daemon::nap(std::time::Duration::from_millis(100));
            }
            r => return r.unwrap(),
        }
    }
    c.output().unwrap()
}

/// A fake `cargo` that appends its arguments and environment to
/// `<root>/cargo.log` and, when it succeeds, writes a new `hall` at `exe`.
fn fake_cargo(env: &Env, exe: &Path, exit: i32) -> PathBuf {
    let log = env.root.join("cargo.log");
    let real = env!("CARGO_BIN_EXE_hall");
    // The staging root `hall update` builds in, beside the installed bin.
    let staged = exe.parent().unwrap().parent().unwrap().join(".hall-update");
    let staged_exe = staged.join("bin").join(exe.file_name().unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = env.root.join("cargo");
        let install = if exit == 0 {
            format!(
                "mkdir -p '{d}' && cp '{real}' '{e}'\n",
                d = staged_exe.parent().unwrap().display(),
                e = staged_exe.display()
            )
        } else {
            String::new()
        };
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho \"$@\" >> '{l}'\n\
                 echo \"HALL_BUILD_COMMIT=$HALL_BUILD_COMMIT \
                 CARGO_NET_GIT_FETCH_WITH_CLI=$CARGO_NET_GIT_FETCH_WITH_CLI\" >> '{l}'\n\
                 {install}exit {exit}\n",
                l = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        fake
    }
    #[cfg(windows)]
    {
        let fake = env.root.join("cargo.cmd");
        let install = if exit == 0 {
            format!(
                "@mkdir \"{}\" 2> nul\r\n@copy /y \"{real}\" \"{}\" > nul\r\n",
                staged_exe.parent().unwrap().display(),
                staged_exe.display()
            )
        } else {
            String::new()
        };
        std::fs::write(
            &fake,
            format!(
                "@echo %* >> \"{l}\"\r\n\
                 @echo HALL_BUILD_COMMIT=%HALL_BUILD_COMMIT% \
                 CARGO_NET_GIT_FETCH_WITH_CLI=%CARGO_NET_GIT_FETCH_WITH_CLI% >> \"{l}\"\r\n\
                 {install}@exit /b {exit}\r\n",
                l = log.display()
            ),
        )
        .unwrap();
        fake
    }
}

/// A `claude` that does nothing and succeeds.
fn noop(env: &Env) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = env.root.join("claude");
        std::fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        fake
    }
    #[cfg(windows)]
    {
        let fake = env.root.join("claude.cmd");
        std::fs::write(&fake, "@exit /b 0\r\n").unwrap();
        fake
    }
}

fn cargo_log(env: &Env) -> Option<String> {
    std::fs::read_to_string(env.root.join("cargo.log"))
        .ok()
        .map(|s| s.replace('\\', "/"))
}

/// Runs `exe update <args>` with the fake cargo.
fn update(env: &Env, exe: &Path, cargo: &Path, args: &[&str]) -> Reply {
    let out = output(
        env.cmd_exe(exe, &env.root)
            .env("HALL_CARGO", cargo)
            .env_remove("HALL_UPDATE_SOURCE")
            .arg("update")
            .args(args),
    );
    reply(out)
}

/// Tags `main` of the bare source `src` as an annotated `tag`, and returns
/// the commit it points at.
fn tag(src: &str, tag: &str) -> String {
    let bare = Path::new(src);
    git(bare, &["tag", "-a", tag, "-m", tag, "main"]);
    git(bare, &["rev-parse", "main"]).trim().to_string()
}

#[test]
fn check_reports_a_newer_release_and_remembers_it() {
    let env = Env::new();
    let (src, _) = source(&env);
    tag(&src, "v0.0.1");
    let sha = tag(&src, "v99.1.0");
    tag(&src, "v100.0.0-rc.1");
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let r = update(&env, &exe, &cargo, &["--check", "--source", &src]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["status"], "available");
    assert_eq!(r.json["latest_version"], "99.1.0");
    assert_eq!(r.json["tag"], "v99.1.0");
    // Main is what installs; the release names its version.
    assert_eq!(r.json["latest"], sha.as_str());
    assert_eq!(r.json["branch"], "main");
    assert_eq!(r.json["installed_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(cargo_log(&env), None, "--check must not install");

    // Remembered, so doctor says so without asking the source again.
    let seen: serde_json::Value =
        serde_json::from_slice(&std::fs::read(env.home.join("update.json")).unwrap()).unwrap();
    assert_eq!(seen["latest"]["tag"], "v99.1.0");
    let doctor = reply(output(
        env.cmd_exe(&exe, &env.root)
            .env("HALL_UPDATE_SOURCE", &src)
            .arg("doctor"),
    ));
    let hall = &doctor.json["checks"][0];
    assert_eq!(hall["name"], "hall");
    assert!(
        hall["detail"]
            .as_str()
            .unwrap()
            .contains("hall 99.1.0 is available"),
        "{}",
        doctor.stdout
    );
    assert!(
        doctor.json["next"]
            .as_array()
            .unwrap()
            .contains(&"hall update".into()),
        "{}",
        doctor.stdout
    );
}

#[test]
fn an_update_installs_main_and_says_which_version_it_got() {
    let env = Env::new();
    let (src, sha) = source(&env);
    tag(&src, "v99.0.0");
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let r = update(&env, &exe, &cargo, &["--source", &src, "--no-setup"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["status"], "updated");
    assert_eq!(r.json["latest_version"], "99.0.0");
    let log = cargo_log(&env).expect("cargo ran");
    assert!(
        log.contains(&format!("install --locked --force --git {src} --rev {sha}")),
        "{log}"
    );
    // The new hall (here a copy of this one) is asked for its version.
    assert_eq!(r.json["new_version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn check_reports_an_update_without_installing_it() {
    let env = Env::new();
    let (src, sha) = source(&env);
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let r = update(&env, &exe, &cargo, &["--check", "--source", &src]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["status"], "available");
    assert_eq!(r.json["latest"], sha.as_str());
    assert_eq!(r.json["branch"], "main");
    // The source has no releases, and that is fine.
    assert!(r.json["latest_version"].is_null(), "{}", r.stdout);
    assert!(r.json["tag"].is_null(), "{}", r.stdout);
    let next = r.json["next"][0].as_str().unwrap();
    assert!(next.starts_with("hall update --source "), "{next}");
    assert!(next.contains(&src), "{next}");
    assert_eq!(cargo_log(&env), None, "--check must not install");
}

#[test]
fn installs_the_latest_main_over_the_running_copy() {
    let env = Env::new();
    let (src, sha) = source(&env);
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let r = update(&env, &exe, &cargo, &["--source", &src]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["status"], "updated");
    assert_eq!(r.json["latest"], sha.as_str());

    let log = cargo_log(&env).expect("cargo ran");
    let root = p(&env.root.join("inst").join(".hall-update"));
    assert!(
        log.contains(&format!(
            "install --locked --force --git {src} --rev {sha} --root {root}"
        )),
        "{log}"
    );
    // The new binary is told its commit, and cargo fetches with git.
    assert!(log.contains(&format!("HALL_BUILD_COMMIT={sha}")), "{log}");
    assert!(log.contains("CARGO_NET_GIT_FETCH_WITH_CLI=true"), "{log}");

    let steps: Vec<(&str, &str)> = r.json["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["command"].as_str().unwrap(),
                s["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(steps[0].1, "done", "{steps:?}");
    assert!(steps[0].0.starts_with("cargo install --git"), "{steps:?}");
    // No plugin was installed and no daemon runs here: nothing to refresh.
    assert_eq!(steps[1], ("hall setup claude", "skipped"));
    assert_eq!(steps[2], ("restart the daemon", "skipped"));
    assert!(exe.is_file());
    assert!(
        !env.root.join("inst/.hall-update").exists(),
        "staging is cleaned"
    );
}

#[cfg(unix)]
#[test]
fn restarts_a_running_daemon_on_the_new_hall() {
    let env = Env::initialized();
    let (src, _) = source(&env);
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let script = env.script(serde_json::json!([]));
    let run = |args: &[&str]| {
        reply(output(
            env.cmd_exe(&exe, &env.root)
                .env("HALL_CARGO", &cargo)
                .env("HALL_RUNNER", format!("fake:{}", script.display()))
                .env("HALL_DAEMON_POLL", "200ms")
                .env("HALL_DAEMON_SERVICE_DRY", "1")
                .env_remove("HALL_UPDATE_SOURCE")
                .args(args),
        ))
    };
    let started = run(&["daemon", "start"]);
    let _stop = StopOnDrop(&run);
    assert_eq!(started.json["running"], true, "{}", started.stdout);
    // Not the pid: on Unix the old daemon turns into the new one.
    let before = started.json["state"]["started_at"].clone();

    let r = run(&["update", "--source", &src]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["steps"][2]["command"], "restart the daemon");
    assert_eq!(r.json["steps"][2]["status"], "done", "{}", r.stdout);

    let after = run(&["daemon", "status"]);
    assert_eq!(after.json["running"], true, "{}", after.stdout);
    assert_ne!(after.json["state"]["started_at"], before);
    let log = std::fs::read_to_string(env.home.join("daemon/daemon.log")).unwrap();
    assert!(log.contains(&format!("restarting on {}", p(&exe))), "{log}");
}

/// An installed `hall` whose daemon is in the middle of a run: a gate that
/// waits for the test.
#[cfg(unix)]
struct Busy {
    env: Env,
    exe: PathBuf,
    cargo: PathBuf,
    script: PathBuf,
    src: String,
}

#[cfg(unix)]
impl Busy {
    fn new() -> Busy {
        let b = Self::prepared();
        let r = b.run(&["daemon", "start"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        b.until("the gate runs", || b.env.root.join("began").exists());
        b
    }

    fn prepared() -> Busy {
        let env = Env::initialized();
        let (src, _) = source(&env);
        let exe = installed(&env);
        let cargo = fake_cargo(&env, &exe, 0);
        let script = env.script(serde_json::json!([]));
        let at = |f: &str| env.root.join(f).display().to_string();
        let gate = format!(
            "echo x >> '{}'; until [ -f '{}' ]; do sleep 0.1; done; echo x >> '{}'",
            at("began"),
            at("release"),
            at("ended")
        );
        let cfg = env.repo.join(".hallmark.toml");
        let text = std::fs::read_to_string(&cfg).unwrap();
        let text = text
            .lines()
            .map(|l| match l.starts_with("gates") {
                true => format!("gates = [\"{gate}\"]"),
                false => l.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&cfg, text).unwrap();
        git(&env.repo, &["commit", "-qam", "gates"]);
        let (_, wt) = env.new_item("Slow gate");
        crate::common::commit_file(&wt, "work.txt", "x");
        assert_eq!(env.hall(&wt, &["ready"]).code, 0);
        Busy {
            env,
            exe,
            cargo,
            script,
            src,
        }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = self.env.cmd_exe(&self.exe, &self.env.root);
        c.env("HALL_CARGO", &self.cargo)
            .env("HALL_RUNNER", format!("fake:{}", self.script.display()))
            .env("HALL_DAEMON_POLL", "200ms")
            .env("HALL_DAEMON_SERVICE_DRY", "1")
            .env_remove("HALL_UPDATE_SOURCE")
            .args(args);
        c
    }

    fn run(&self, args: &[&str]) -> Reply {
        reply(output(&mut self.cmd(args)))
    }

    /// The update's daemon step.
    fn update(&self) -> serde_json::Value {
        let r = self.run(&["update", "--source", &self.src]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        assert!(!r.stdout.contains("hall daemon start"), "{}", r.stdout);
        r.json["steps"][2].clone()
    }

    /// `hall daemon stop`, which waits for the run: ends it once asked.
    fn stop_during_the_run(&self) {
        std::thread::scope(|s| {
            let stop = s.spawn(|| self.run(&["daemon", "stop"]));
            self.until("stop is asked", || self.state()["wanted"] == false);
            self.release();
            assert_eq!(stop.join().unwrap().json["running"], false);
        });
    }

    fn release(&self) {
        std::fs::write(self.env.root.join("release"), "").unwrap();
    }

    fn state(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.env.home.join("daemon/state.json"));
        serde_json::from_str(&text.unwrap_or_default()).unwrap_or_default()
    }

    /// How many daemons ever started here.
    fn starts(&self) -> usize {
        std::fs::read_to_string(self.env.home.join("daemon/daemon.log"))
            .unwrap()
            .matches("daemon started")
            .count()
    }

    fn ended(&self) -> bool {
        self.env.root.join("ended").exists()
    }

    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !f() {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            hallmark::daemon::nap(std::time::Duration::from_millis(50));
        }
    }

    /// Long enough for a daemon that shouldn't start to do so.
    fn stays_stopped(&self) {
        hallmark::daemon::nap(std::time::Duration::from_secs(2));
        let st = self.run(&["daemon", "status"]);
        assert_eq!(st.json["running"], false, "{}", st.stdout);
        assert!(st.json["state"]["restart"].is_null(), "{}", st.stdout);
        assert_eq!(self.starts(), 1);
    }
}

#[cfg(unix)]
impl Drop for Busy {
    fn drop(&mut self) {
        self.release();
        self.run(&["daemon", "stop"]);
    }
}

#[cfg(unix)]
#[test]
fn legacy_restart_waits_for_the_old_lock() {
    legacy_restart(false, false);
}

#[cfg(unix)]
#[test]
fn legacy_restart_survives_a_heartbeat_after_update_exits() {
    legacy_restart(false, true);
}

#[cfg(unix)]
#[test]
fn legacy_restart_can_be_cancelled() {
    legacy_restart(true, false);
}

#[cfg(unix)]
fn legacy_restart(cancel: bool, delayed: bool) {
    let b = Busy::prepared();
    let dir = b.env.home.join("daemon");
    std::fs::create_dir_all(&dir).unwrap();
    let lock = std::fs::File::create(dir.join("daemon.lock")).unwrap();
    fs4::FileExt::lock(&lock).unwrap();
    let path = dir.join("state.json");
    let mut state = hallmark::daemon::state::DaemonState {
        pid: std::process::id(),
        wanted: true,
        started_at: Some(jiff::Timestamp::now()),
        ..Default::default()
    };
    let publish = |state: &hallmark::daemon::state::DaemonState| {
        let guard = std::fs::File::create(dir.join("state.lock")).unwrap();
        fs4::FileExt::lock(&guard).unwrap();
        let tmp = path.with_extension("json.legacy.tmp");
        std::fs::write(&tmp, serde_json::to_vec(state).unwrap()).unwrap();
        std::fs::rename(tmp, &path).unwrap();
    };
    publish(&state);
    std::thread::scope(|scope| {
        let update = scope.spawn(|| b.update());
        b.until("restart requested", || b.state()["restart"].is_string());
        if delayed {
            b.until("updater exited", || update.is_finished());
        }
        let snapshot = std::fs::File::open(&path).unwrap();
        // An old heartbeat drops the unknown request.
        state.heartbeat = Some(jiff::Timestamp::now());
        publish(&state);
        let previous: serde_json::Value = serde_json::from_reader(snapshot).unwrap();
        assert!(
            previous["restart"].is_string(),
            "heartbeat overwrote an open reader"
        );
        b.until("old daemon draining", || b.state()["wanted"] == false);
        hallmark::daemon::nap(std::time::Duration::from_secs(11));
        let step = update.join().unwrap();
        assert_eq!(step["status"], "done", "{step}");
        assert!(step["detail"].as_str().unwrap().contains("by itself"));
        if cancel {
            assert_eq!(b.run(&["daemon", "stop"]).json["running"], true);
        }
        state.wanted = false;
        state.heartbeat = None;
        state.stopped_at = Some(jiff::Timestamp::now());
        publish(&state);
        drop(lock);
    });
    b.release();
    if !cancel {
        b.until("replacement", || b.state()["wanted"] == true);
    }
    hallmark::daemon::nap(std::time::Duration::from_secs(2));
    assert_eq!(b.run(&["daemon", "status"]).json["running"], !cancel);
    let log = std::fs::read_to_string(dir.join("daemon.log")).unwrap_or_default();
    assert_eq!(log.matches("daemon started").count(), usize::from(!cancel));
}

#[cfg(unix)]
#[test]
fn an_update_during_a_run_restarts_the_daemon_once_the_run_ends() {
    let b = Busy::new();
    let before = b.state()["started_at"].clone();
    let step = b.update();
    assert_eq!(step["command"], "restart the daemon");
    assert_eq!(step["status"], "done", "{step}");
    let detail = step["detail"].as_str().unwrap();
    assert!(detail.contains("by itself"), "{detail}");
    // The run goes on, on the old daemon, with the request beside it.
    assert!(!b.ended());
    assert_eq!(b.state()["started_at"], before);
    assert_eq!(b.state()["restart"], p(&b.exe).as_str());
    let status = b.run(&["daemon", "status"]);
    assert_eq!(status.json["running"], true, "{}", status.stdout);

    b.release();
    b.until("the new daemon runs", || {
        b.state()["started_at"] != before && b.state()["heartbeat"].is_string()
    });
    assert!(b.ended(), "the run wasn't interrupted");
    hallmark::daemon::nap(std::time::Duration::from_secs(1));
    let status = b.run(&["daemon", "status"]);
    assert_eq!(status.json["running"], true, "{}", status.stdout);
    assert_eq!(status.json["state"]["wanted"], true);
    assert!(status.json["state"]["restart"].is_null());
    assert_eq!(b.starts(), 2, "the old one and one new one");
    let began = std::fs::read_to_string(b.env.root.join("began")).unwrap();
    assert_eq!(began, "x\n", "the gate ran once");
}

#[cfg(unix)]
#[test]
fn foreground_restart_keeps_the_resolved_repo_and_workers() {
    foreground_restart(false);
}

#[cfg(unix)]
#[test]
fn foreground_restart_honors_stop_during_exec() {
    foreground_restart(true);
}

#[cfg(unix)]
fn foreground_restart(cancel: bool) {
    use std::os::unix::fs::PermissionsExt;
    let b = Busy::prepared();
    let args = b.env.root.join("args");
    let resume = b.env.root.join("resume");
    let wrapper = b.env.root.join("wrapper");
    let real = env!("CARGO_BIN_EXE_hall");
    std::fs::write(&wrapper, format!(
        "#!/bin/sh\nif [ \"$1 $2\" = 'daemon run' ]; then\nprintf '%s\\n' \"$@\" > '{}'\nwhile [ ! -f '{}' ]; do sleep 0.1; done\nfi\nexec '{real}' \"$@\"\n",
        args.display(), resume.display()
    )).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cargo = std::fs::read_to_string(&b.cargo).unwrap();
    std::fs::write(&b.cargo, cargo.replace(real, &p(&wrapper))).unwrap();
    let mut old = b
        .env
        .std_cmd(&b.env.repo)
        .env("HALL_RUNNER", format!("fake:{}", b.script.display()))
        .args(["daemon", "run", "--repo", ".", "--only", "watchman"])
        .spawn()
        .unwrap();
    b.until("first loop", || b.state()["wanted"] == true);
    std::thread::scope(|scope| {
        let update = scope.spawn(|| b.update());
        b.until("handoff", || args.exists());
        if cancel {
            assert_eq!(b.run(&["daemon", "stop"]).json["running"], false);
        }
        std::fs::write(resume, "").unwrap();
        let step = update.join().unwrap();
        assert_eq!(
            step["status"],
            if cancel { "skipped" } else { "done" },
            "{step}"
        );
    });
    if cancel {
        b.stays_stopped();
    } else {
        b.until("new loop", || b.starts() == 2);
        b.run(&["daemon", "stop"]);
    }
    assert!(old.wait().unwrap().success());
    assert_eq!(
        std::fs::read_to_string(args).unwrap(),
        format!(
            "daemon\nrun\n--restart\n--only\nwatchman\n--repo\n{}\n",
            p(&b.env.repo)
        )
    );
}

#[cfg(unix)]
#[test]
fn a_stop_after_the_update_withdraws_the_restart() {
    let b = Busy::new();
    b.update();
    b.stop_during_the_run();
    b.stays_stopped();
    // Nor does a restart that was already on its way.
    let r = b.run(&["daemon", "run", "--restart"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    b.stays_stopped();
}

#[cfg(unix)]
#[test]
fn an_update_does_not_undo_a_stop() {
    let b = Busy::new();
    std::thread::scope(|s| {
        let stop = s.spawn(|| b.run(&["daemon", "stop"]));
        b.until("stop is asked", || b.state()["wanted"] == false);
        let step = b.update();
        assert_eq!(step["status"], "skipped", "{step}");
        b.release();
        stop.join().unwrap();
    });
    b.until("the old daemon ends", || {
        b.run(&["daemon", "status"]).json["running"] == false
    });
    b.stays_stopped();
    // Not running at all: an update leaves it that way.
    assert_eq!(b.update()["status"], "skipped");
    b.stays_stopped();
}

/// Stops the daemon when the test ends, even if an assertion fails.
#[cfg(unix)]
struct StopOnDrop<'a, F: Fn(&[&str]) -> Reply>(&'a F);

#[cfg(unix)]
impl<F: Fn(&[&str]) -> Reply> Drop for StopOnDrop<'_, F> {
    fn drop(&mut self) {
        (self.0)(&["daemon", "stop"]);
    }
}

#[test]
fn refreshes_an_installed_plugin_with_the_new_hall() {
    let env = Env::new();
    let (src, _) = source(&env);
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    std::fs::create_dir_all(env.home.join("claude-plugin")).unwrap();
    let out = output(
        env.cmd_exe(&exe, &env.root)
            .env("HALL_CARGO", &cargo)
            .env("HALL_CLAUDE", noop(&env))
            .args(["update", "--source", &src]),
    );
    let r = reply(out);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["steps"][1]["command"], "hall setup claude");
    assert_eq!(r.json["steps"][1]["status"], "done", "{}", r.stdout);
    // The hooks it wrote call the installed hall.
    let hooks = std::fs::read_to_string(
        env.home
            .join("claude-plugin/plugins/hallmark/hooks/hooks.json"),
    )
    .unwrap()
    .replace("\\\\", "/");
    assert!(hooks.contains(&p(&exe)), "{hooks}");
}

#[test]
fn skips_and_says_so_when_already_the_latest() {
    let env = Env::new();
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    // The commit this hall was built from, as main of a source repo.
    let (src, _) = source(&env);
    let r = update(&env, &exe, &cargo, &["--check", "--source", &src]);
    let Some(built) = r.json["installed"].as_str() else {
        eprintln!("this hall was built without git; skipping");
        return;
    };
    let bare = env.root.join("built.git");
    git(&env.root, &["init", "-q", "--bare", &p(&bare)]);
    // CI checks out one commit (a shallow clone), so `built` is a shallow
    // root: without --update-shallow git skips the ref and still exits 0.
    git(
        &bare,
        &[
            "fetch",
            "-q",
            "--update-shallow",
            env!("CARGO_MANIFEST_DIR"),
            &format!("{built}:refs/heads/main"),
        ],
    );
    let src = p(&bare);

    let r = update(&env, &exe, &cargo, &["--source", &src]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["status"], "up_to_date");
    assert_eq!(r.json["installed"], r.json["latest"]);
    assert_eq!(r.json["steps"], serde_json::json!([]));
    assert_eq!(r.json["next"], serde_json::json!(["hall doctor"]));
    assert_eq!(cargo_log(&env), None, "nothing to install");
}

#[test]
fn a_failed_build_leaves_the_installed_hall_alone() {
    let env = Env::new();
    let (src, _) = source(&env);
    let exe = installed(&env);
    let before = std::fs::read(&exe).unwrap();
    let cargo = fake_cargo(&env, &exe, 101);
    let r = update(&env, &exe, &cargo, &["--source", &src]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "COMMAND_FAILED");
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(msg.contains("cargo install failed"), "{msg}");
    assert_eq!(std::fs::read(&exe).unwrap(), before);
}

#[test]
fn an_unknown_branch_is_an_error() {
    let env = Env::new();
    let (src, _) = source(&env);
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let r = update(&env, &exe, &cargo, &["--source", &src, "--branch", "nope"]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "COMMAND_FAILED");
    let msg = r.json["error"]["message"].as_str().unwrap();
    assert!(msg.contains("has no branch nope"), "{msg}");
    assert_eq!(cargo_log(&env), None);
}

#[test]
fn an_unreachable_source_is_an_error() {
    let env = Env::new();
    let exe = installed(&env);
    let cargo = fake_cargo(&env, &exe, 0);
    let missing = p(&env.root.join("missing.git"));
    let r = update(&env, &exe, &cargo, &["--source", &missing]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "COMMAND_FAILED");
    assert!(
        r.json["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("could not read main from"),
        "{}",
        r.stdout
    );
}

#[test]
fn a_build_directory_is_not_updated_in_place() {
    let env = Env::new();
    let (src, _) = source(&env);
    let cargo = fake_cargo(&env, Path::new(env!("CARGO_BIN_EXE_hall")), 0);
    let r = update(
        &env,
        Path::new(env!("CARGO_BIN_EXE_hall")),
        &cargo,
        &["--source", &src],
    );
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "COMMAND_FAILED");
    assert_eq!(cargo_log(&env), None);
}
