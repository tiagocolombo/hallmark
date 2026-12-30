//! The login service (ADR 0110): who may touch it, and its repair. The
//! definition is in a temporary directory with a stand-in manager
//! (`HALL_DAEMON_SERVICE_DIR`); nothing here reaches the real one. Unix
//! only: a scheduled task on Windows names no home, and its definition isn't
//! a file.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use assert_cmd::Command;
use hallmark::daemon::service_file::Format;

use crate::common::{Env, Reply, p, reply};

/// A person with an installed `hall`, a home and a login service directory,
/// all temporary.
struct Person {
    env: Env,
    hall: PathBuf,
}

impl Person {
    fn new() -> Person {
        let env = Env::new();
        let hall = copy_hall(&env.root.join("inst/bin"));
        Person { env, hall }
    }

    fn me(&self) -> PathBuf {
        self.env.root.join("me")
    }

    /// Where this person's `hall` keeps its state.
    fn home(&self) -> PathBuf {
        self.me().join(if cfg!(target_os = "macos") {
            "Library/Application Support/hallmark"
        } else {
            ".local/share/hallmark"
        })
    }

    fn definition(&self) -> PathBuf {
        self.env
            .root
            .join("login")
            .join(Format::native().file_name())
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.definition()).unwrap()
    }

    /// What the stand-in manager was asked.
    fn asked(&self) -> String {
        std::fs::read_to_string(self.env.root.join("login/manager.log")).unwrap_or_default()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.home().join("daemon/daemon.log")).unwrap_or_default()
    }

    fn turn_on(&self) {
        std::fs::create_dir_all(self.env.root.join("login")).unwrap();
        std::fs::write(self.env.root.join("login/at-login.fake"), "").unwrap();
    }

    /// Writes a login service that names `program` and `home`.
    fn service(&self, program: &Path, home: &Path) -> String {
        std::fs::create_dir_all(self.env.root.join("login")).unwrap();
        let env = [("HALL_HOME".to_string(), p(home))];
        let text = Format::native().render(&p(program), &env, "/");
        std::fs::write(self.definition(), &text).unwrap();
        text
    }

    /// Runs `exe` as this person, with no `HALL_HOME`.
    fn cmd(&self, exe: &Path) -> Command {
        let mut c = self.env.cmd_exe(exe, &self.env.root);
        c.env_remove("HALL_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("HALL_DAEMON_SERVICE_DRY")
            .env("HOME", self.me())
            // The daemon looks at the login service every 60 polls.
            .env("HALL_DAEMON_POLL", "10ms");
        c
    }

    fn run(&self, args: &[&str]) -> Reply {
        run(self.cmd(&self.hall).args(args))
    }

    fn login_check(&self) -> serde_json::Value {
        login_check(&self.run(&["doctor"]))
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        self.run(&["daemon", "stop"]);
    }
}

fn copy_hall(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let hall = dir.join("hall");
    std::fs::copy(env!("CARGO_BIN_EXE_hall"), &hall).unwrap();
    hall
}

/// Runs a copied `hall`: on Linux another test's fork can hold the fresh
/// copy open for a moment ("Text file busy").
fn run(c: &mut Command) -> Reply {
    for _ in 0..50 {
        match c.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                hallmark::daemon::nap(Duration::from_millis(100));
            }
            r => return reply(r.unwrap()),
        }
    }
    reply(c.output().unwrap())
}

fn login_check(doctor: &Reply) -> serde_json::Value {
    doctor.json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "login service")
        .cloned()
        .unwrap_or_default()
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(Instant::now() < deadline, "never: {what}");
        hallmark::daemon::nap(Duration::from_millis(50));
    }
}

#[test]
fn at_login_writes_loads_and_removes_your_service() {
    let me = Person::new();
    let r = me.run(&["daemon", "start", "--at-login"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["service"]["changed"], true, "{}", r.stdout);
    assert!(r.json["service"]["left_alone"].is_null());
    let named = Format::native().parse(me.text().as_bytes()).unwrap();
    assert_eq!(named.program, p(&me.hall));
    assert_eq!(named.home, Some(p(&me.home())));
    assert_eq!(me.asked(), "load dev.hallmark.daemon\n");
    assert_eq!(me.run(&["daemon", "status"]).json["at_login"], true);
    assert_eq!(me.login_check()["ok"], true);

    let r = me.run(&["daemon", "stop", "--at-login"]);
    assert_eq!(r.json["service"]["changed"], true, "{}", r.stdout);
    assert!(!me.definition().exists());
    assert_eq!(
        me.asked(),
        "load dev.hallmark.daemon\nremove dev.hallmark.daemon\n"
    );
    assert!(me.login_check().is_null());
}

#[test]
fn simulated_services_never_change_real_consent() {
    let me = Person::new();
    let marker = me.home().join("daemon/at-login");
    for dry in ["1", "0"] {
        let change = |action| {
            let r = run(me.cmd(&me.hall).env("HALL_DAEMON_SERVICE_DRY", dry).args([
                "daemon",
                action,
                "--at-login",
            ]));
            assert_eq!(r.code, 0, "{}", r.stdout);
        };
        change("start");
        assert!(!marker.exists());
        std::fs::write(&marker, "real").unwrap();
        change("stop");
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), "real");
        std::fs::remove_file(&marker).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn temporary_xdg_data_cannot_claim_the_account_service() {
    let me = Person::new();
    let data = me.env.root.join("data");
    refuses_home(&me, &data.join("hallmark"), Some(&data));
}

#[test]
fn a_parent_after_a_symlink_is_resolved_by_the_filesystem() {
    let me = Person::new();
    let data = me.home().parent().unwrap().to_owned();
    let child = me.env.root.join("other/child");
    std::fs::create_dir_all(&child).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::os::unix::fs::symlink(child, data.join("link")).unwrap();
    let home = data.join("link/../hallmark");
    refuses_home(&me, &home, None);
    me.service(&me.hall, &home);
    assert!(
        me.login_check()["detail"]
            .as_str()
            .unwrap()
            .contains("another home")
    );
}

fn refuses_home(me: &Person, home: &Path, xdg: Option<&Path>) {
    me.turn_on();
    let before = me.service(&me.env.root.join("gone"), home);
    let hall = |args: &[&str]| {
        let mut c = me.cmd(&me.hall);
        c.env("HALL_HOME", home);
        if let Some(data) = xdg {
            c.env("XDG_DATA_HOME", data);
        }
        run(c.args(args))
    };
    let start = hall(&["daemon", "start", "--at-login"]);
    let doctor = hall(&["doctor"]);
    let stop = hall(&["daemon", "stop", "--at-login"]);
    for r in [start, stop] {
        assert_eq!(r.json["service"]["changed"], false, "{}", r.stdout);
        assert!(r.stdout.contains("another home"));
    }
    assert!(
        login_check(&doctor)["detail"]
            .as_str()
            .unwrap()
            .contains("left alone")
    );
    assert_eq!(me.text(), before);
    assert_eq!(me.asked(), "");
}

/// Another home, or a linked worktree's build: every command leaves the
/// service byte for byte the same, a broken one too, and says why.
#[test]
fn another_hall_leaves_your_service_alone() {
    let me = Person::new();
    me.turn_on();
    let before = me.service(&me.env.root.join("gone"), &me.env.root.join("other"));
    let wt = me.env.root.join("app-H-0001");
    let built = copy_hall(&wt.join("target/debug"));
    std::fs::write(wt.join(".git"), "gitdir: /src/app/.git/worktrees/w\n").unwrap();
    let test_home = me.env.root.join("test home");

    for (exe, home, why) in [
        (&me.hall, Some(&test_home), "another home"),
        (&built, None, "linked worktree"),
    ] {
        let hall = |args: &[&str]| {
            let mut c = me.cmd(exe);
            if let Some(h) = home {
                c.env("HALL_HOME", h);
            }
            run(c.args(args))
        };
        let said = |text: &serde_json::Value| {
            let text = text.as_str().unwrap_or_default();
            assert!(text.contains("left alone") && text.contains(why), "{text}");
        };
        for args in [
            ["daemon", "start", "--at-login"],
            ["daemon", "stop", "--at-login"],
        ] {
            let r = hall(&args);
            assert_eq!(r.code, 0, "{}", r.stdout);
            assert_eq!(r.json["service"]["changed"], false, "{}", r.stdout);
            said(&r.json["note"]);
            assert_eq!(me.text(), before);
        }
        let r = hall(&["setup", "--defaults", "--no-notify", "--no-statusline"]);
        let steps = r.json["steps"].as_array().unwrap();
        let step = steps
            .iter()
            .find(|s| s["command"] == "hall daemon start --at-login")
            .unwrap();
        said(&step["detail"]);
        said(&login_check(&hall(&["doctor"]))["detail"]);
        hall(&["daemon", "stop"]);
        assert_eq!(me.text(), before, "no repair either");
    }
    assert_eq!(me.asked(), "", "the manager wasn't asked anything");
}

/// Even a test that forgets every switch: a `hall` in the real place, with a
/// temporary HOME and a `launchctl` that would tell.
#[test]
fn a_test_that_forgets_the_switches_reaches_no_manager() {
    use std::os::unix::fs::PermissionsExt;
    let me = Person::new();
    let real = me.me().join(if cfg!(target_os = "macos") {
        "Library/LaunchAgents"
    } else {
        ".config/systemd/user"
    });
    std::fs::create_dir_all(&real).unwrap();
    let file = real.join(Format::native().file_name());
    std::fs::write(&file, "mine").unwrap();
    let bin = me.env.root.join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let called = me.env.root.join("called");
    for tool in ["launchctl", "systemctl"] {
        let f = bin.join(tool);
        std::fs::write(&f, format!("#!/bin/sh\necho x >> '{}'\n", called.display())).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    for home in [Some(me.env.root.join("test home")), None] {
        for args in [
            &["daemon", "start", "--at-login"][..],
            &["daemon", "status"],
            &["doctor"],
            &["daemon", "stop", "--at-login"],
        ] {
            let mut c = me.cmd(&me.hall);
            c.env_remove("HALL_DAEMON_SERVICE_DIR")
                .env_remove("XDG_CONFIG_HOME")
                .env("PATH", &path);
            if let Some(h) = &home {
                c.env("HALL_HOME", h);
            }
            run(c.args(args));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine", "{args:?}");
            assert!(!called.exists(), "{args:?} asked the manager");
        }
    }
}

#[test]
fn doctor_says_what_is_wrong_and_repairs_it_once() {
    let me = Person::new();
    me.turn_on();
    let gone = me.env.root.join("gone");
    let other = me.env.root.join("other");
    for (program, home, missing, another) in [
        (&gone, &me.home(), true, false),
        (&me.hall, &other, false, true),
        (&gone, &other, true, true),
    ] {
        me.service(program, home);
        let c = me.login_check();
        let detail = c["detail"].as_str().unwrap();
        assert_eq!(c["ok"], true, "{detail}");
        assert!(detail.starts_with("repaired"), "{detail}");
        assert_eq!(detail.contains("a missing binary"), missing, "{detail}");
        assert_eq!(detail.contains("another home"), another, "{detail}");
        let named = Format::native().parse(me.text().as_bytes()).unwrap();
        assert_eq!(named.program, p(&me.hall));
        assert_eq!(named.home, Some(p(&me.home())));

        let repaired = me.text();
        let again = me.login_check();
        assert!(
            again["detail"].as_str().unwrap().starts_with("runs "),
            "{again}"
        );
        assert_eq!(me.text(), repaired);
    }
    // Loading it would start the daemon, which nobody asked for.
    assert_eq!(me.asked(), "");
    assert_eq!(me.run(&["daemon", "status"]).json["running"], false);
}

/// Never turned on, or turned off: doctor reports, and nobody repairs.
#[test]
fn without_start_at_login_nothing_is_installed_or_repaired() {
    let me = Person::new();
    // No service: neither installs one, also right after it was turned off.
    me.run(&["daemon", "start", "--at-login"]);
    me.run(&["daemon", "stop", "--at-login"]);
    me.run(&["daemon", "start"]);
    assert!(me.login_check().is_null());
    assert!(!me.definition().exists());

    let before = me.service(&me.env.root.join("gone"), &me.home());
    let c = me.login_check();
    assert_eq!(c["ok"], false, "{c}");
    assert!(
        c["detail"].as_str().unwrap().contains("a missing binary"),
        "{c}"
    );
    // The daemon started without it had looks at it since (every 0.6s).
    hallmark::daemon::nap(Duration::from_millis(1500));
    assert_eq!(me.text(), before);
    assert!(!me.log().contains("login service"), "{}", me.log());
}

#[test]
fn the_daemon_repairs_it_by_itself_and_leaves_a_healthy_one() {
    let me = Person::new();
    me.run(&["daemon", "start", "--at-login"]);
    let modified = || {
        std::fs::metadata(me.definition())
            .unwrap()
            .modified()
            .unwrap()
    };
    let (healthy, written) = (me.text(), modified());
    hallmark::daemon::nap(Duration::from_millis(1500));
    assert_eq!(modified(), written, "a healthy service isn't written");
    assert!(!me.log().contains("login service"), "{}", me.log());

    // Another hall overwrites it while the daemon runs.
    let other = me.env.root.join("other");
    me.service(&me.env.root.join("gone"), &other);
    until("repaired", || {
        me.log().contains("repaired the login service")
    });
    assert_eq!(me.text(), healthy);
    let log = me.log();
    let line = log.lines().find(|l| l.contains("repaired")).unwrap();
    assert!(line.contains("a missing binary"), "{line}");
    assert!(line.contains("another home"), "{line}");
    me.service(&me.env.root.join("gone"), &other);
    until("second repair logged", || {
        me.log().matches("repaired the login service").count() == 2
    });
    assert_eq!(me.text(), healthy);
    assert_eq!(me.log().matches("repaired the login service").count(), 2);
    assert_eq!(me.asked(), "load dev.hallmark.daemon\n", "loaded once");
    assert_eq!(me.run(&["daemon", "status"]).json["running"], true);
}
