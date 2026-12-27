//! Workstream A: the daemon. One pass over every registered repo, pauses,
//! the watchman, and start/stop/status of the background loop. No test
//! spends model usage: the fake runner is set everywhere, and no worker
//! here has model work to do.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common::{Env, Reply, commit_file, git, p};
use insta::assert_json_snapshot;
use jiff::Timestamp;
use serde_json::{Value, json};

/// Replaces the temp directory with `[root]` everywhere.
fn scrub(env: &Env, v: &Value) -> Value {
    let s = v.to_string().replace(&p(&env.root), "[root]");
    serde_json::from_str(&s).unwrap()
}

/// A second repository under the same home, set up with `hall init`.
fn second_repo(env: &Env, name: &str) -> PathBuf {
    let dir = env.root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), format!("# {name}\n")).unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    let r = env.hall(&dir, &["init"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "Adopt Hallmark"]);
    dir
}

fn state_path(env: &Env) -> PathBuf {
    env.home.join("daemon").join("state.json")
}

fn write_state(env: &Env, v: Value) {
    std::fs::create_dir_all(env.home.join("daemon")).unwrap();
    std::fs::write(state_path(env), v.to_string()).unwrap();
}

fn read_state(env: &Env) -> Value {
    serde_json::from_str(&std::fs::read_to_string(state_path(env)).unwrap()).unwrap()
}

fn hall_root(repo: &Path) -> String {
    repo.join(".git")
        .join("hallmark")
        .to_string_lossy()
        .to_string()
}

fn events(journal: &[Value]) -> Vec<String> {
    journal
        .iter()
        .map(|e| e["event"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn run_once_covers_every_registered_repo() {
    let env = Env::initialized();
    let api = second_repo(&env, "api");
    // A registered repo that has since been deleted is skipped, not fatal.
    let reg = env.home.join("repos.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&reg).unwrap()).unwrap();
    v["repos"].as_array_mut().unwrap().push(json!({
        "name": "gone",
        "path": p(&env.root.join("gone")),
    }));
    std::fs::write(&reg, v.to_string()).unwrap();

    let script = env.script(json!([]));
    // Outside any repository, a pass covers the whole registry.
    let r = env.hall_fake(&env.root, &script, &["daemon", "run", "--once"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let steps = r.json["steps"].as_array().unwrap();
    assert_eq!(
        steps.len(),
        2 * hallmark::worker::ORDER.len(),
        "{}",
        r.stdout
    );
    for name in ["app", "api"] {
        assert_eq!(
            steps.iter().filter(|s| s["repo"] == name).count(),
            hallmark::worker::ORDER.len(),
            "{name}"
        );
    }
    let repos = r.json["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 3);
    assert_eq!(repos[0]["status"], "ok");
    assert_eq!(repos[0]["last_pass"]["result"], "idle");
    assert_eq!(repos[2]["name"], "gone");
    assert_eq!(repos[2]["status"], "missing");
    // `run --once` is not the daemon: it never marks it wanted.
    assert!(
        !state_path(&env).exists() || read_state(&env)["wanted"] == false,
        "run --once must not ask for a daemon"
    );

    // --repo picks one, by registered name or by path.
    let r = env.hall_fake(
        &env.root,
        &script,
        &["daemon", "run", "--once", "--repo", "api"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let steps = r.json["steps"].as_array().unwrap();
    assert!(steps.iter().all(|s| s["repo"] == "api"), "{}", r.stdout);
    let r = env.hall_fake(
        &env.root,
        &script,
        &[
            "daemon",
            "run",
            "--once",
            "--repo",
            &p(&api),
            "--only",
            "watchman",
        ],
    );
    assert_eq!(r.json["steps"].as_array().unwrap().len(), 1);
    // Inside a repository, only that one.
    let r = env.hall_fake(&env.repo, &script, &["daemon", "run", "--once"]);
    let steps = r.json["steps"].as_array().unwrap();
    assert!(steps.iter().all(|s| s["repo"] == "app"), "{}", r.stdout);

    // A worker that doesn't exist is a usage error.
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["daemon", "run", "--once", "--only", "janitor"],
    );
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
    // An unregistered, uninitialized repo named with --repo is an error.
    let bare = env.root.join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "-b", "main"]);
    let r = env.hall_fake(
        &env.root,
        &script,
        &["daemon", "run", "--once", "--repo", &p(&bare)],
    );
    assert_eq!(r.code, 3, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "NOT_INITIALIZED");
}

#[test]
fn the_watchman_flags_a_silent_item_once() {
    let env = Env::initialized();
    // The main checkout's settings are the ones that count.
    let cfg = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(&cfg, format!("stuck_after = \"10m\"\n{text}")).unwrap();
    let (id, wt) = env.new_item("Retry webhooks");
    commit_file(&wt, "retry.rs", "fn retry() {}");
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    let script = env.script(json!([]));
    let watchman = ["daemon", "run", "--once", "--only", "watchman"];
    // The workers' clock is pinned, counted from the item's last event, so
    // a slow machine can't make "too soon" late.
    let quiet_since: Timestamp = env.journal(&id).last().unwrap()["t"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let after = |d: jiff::SignedDuration| quiet_since + d;

    // Too soon: nothing to flag.
    let r = env.hall_fake_at(
        &env.repo,
        &script,
        after(jiff::SignedDuration::from_secs(599)),
        &watchman,
    );
    assert_eq!(r.json["steps"][0]["progress"], "idle", "{}", r.stdout);

    let r = env.hall_fake_at(
        &env.repo,
        &script,
        after(jiff::SignedDuration::from_mins(10)),
        &watchman,
    );
    assert_eq!(r.json["steps"][0]["progress"], "worked", "{}", r.stdout);
    assert!(
        r.json["steps"][0]["what"].as_str().unwrap().contains(&id),
        "{}",
        r.stdout
    );
    let journal = env.journal(&id);
    let last = journal.last().unwrap();
    assert_eq!(last["event"], "stuck");
    assert_eq!(last["actor"], "watchman");
    assert_eq!(last["state"], "checks");

    // Flagged once: the next patrol leaves it alone.
    let r = env.hall_fake_at(
        &env.repo,
        &script,
        after(jiff::SignedDuration::from_mins(30)),
        &watchman,
    );
    assert_eq!(r.json["steps"][0]["progress"], "idle", "{}", r.stdout);
    assert_eq!(
        events(&env.journal(&id))
            .iter()
            .filter(|e| *e == "stuck")
            .count(),
        1
    );

    // A notice, not an escalation: your office stays empty.
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert_eq!(
        inbox.json["entries"],
        serde_json::json!([]),
        "{}",
        inbox.stdout
    );
    let inbox = env.hall(&env.repo, &["inbox", "--notices"]);
    let entries = inbox.json["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["kind"] == "stuck" && e["item"] == id.as_str()),
        "{}",
        inbox.stdout
    );
    // The live log says so.
    let live = std::fs::read_to_string(env.repo.join(".git/hallmark/live.log")).unwrap();
    assert!(live.contains("stuck in checks"), "{live}");
}

#[test]
fn a_pause_skips_the_model_workers_until_it_ends() {
    let env = Env::initialized();
    let script = env.script(json!([]));
    let now = Timestamp::now();
    // A pause from an earlier daemon (it survives restarts in state.json).
    write_state(
        &env,
        json!({
            "pid": 0, "started_at": null, "heartbeat": null, "wanted": false,
            "paused": {
                "reason": "rate limited",
                "until": (now + jiff::SignedDuration::from_mins(10)).display_with_offset(jiff::tz::Offset::UTC).to_string(),
                "since": now.display_with_offset(jiff::tz::Offset::UTC).to_string(),
                "repo": "app",
                "journals": [hall_root(&env.repo)],
            }
        }),
    );
    let r = env.hall_fake(&env.repo, &script, &["daemon", "run", "--once"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let steps = r.json["steps"].as_array().unwrap();
    assert_eq!(steps.len(), hallmark::worker::ORDER.len());
    for s in steps {
        let model = [
            "resume",
            "planner",
            "assayer",
            "fixer",
            "builder",
            "librarian",
        ]
        .contains(&s["worker"].as_str().unwrap());
        assert_eq!(s["skipped"].is_string(), model, "{s}");
    }
    assert!(
        r.json["next"]
            .as_array()
            .unwrap()
            .contains(&json!("hall daemon status"))
    );
    // Naming a worker drives it by hand, pause or not.
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["daemon", "run", "--once", "--only", "assayer"],
    );
    assert!(r.json["steps"][0]["skipped"].is_null(), "{}", r.stdout);
    // status shows it.
    let st = env.hall(&env.repo, &["daemon", "status"]);
    assert_eq!(st.json["state"]["paused"]["reason"], "rate limited");

    // Once its time has passed, the next pass ends it and says so in the
    // journal that recorded it.
    let mut s = read_state(&env);
    s["paused"]["until"] = json!(
        (now - jiff::SignedDuration::from_secs(1))
            .display_with_offset(jiff::tz::Offset::UTC)
            .to_string()
    );
    write_state(&env, s);
    let r = env.hall_fake(&env.repo, &script, &["daemon", "run", "--once"]);
    let steps = r.json["steps"].as_array().unwrap();
    assert!(steps.iter().all(|s| s["skipped"].is_null()), "{}", r.stdout);
    assert!(read_state(&env).get("paused").is_none());
    let repo_journal = env.repo_journal();
    let last = repo_journal.last().unwrap();
    assert_eq!(last["event"], "unpaused");
    assert_eq!(last["actor"], "daemon");
}

#[test]
fn the_inbox_flags_a_daemon_that_died_until_you_stop_it() {
    let env = Env::initialized();
    let old = Timestamp::now() - jiff::SignedDuration::from_mins(10);
    write_state(
        &env,
        json!({
            "pid": 999_999, "started_at": old.display_with_offset(jiff::tz::Offset::UTC).to_string(),
            "heartbeat": old.display_with_offset(jiff::tz::Offset::UTC).to_string(), "wanted": true,
        }),
    );
    let flagged = |env: &Env| {
        env.hall(&env.repo, &["inbox"]).json["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "daemon_stopped")
    };
    assert!(flagged(&env));
    let st = env.hall(&env.repo, &["daemon", "status"]);
    assert_eq!(st.json["running"], false, "{}", st.stdout);
    assert_eq!(st.json["next"][0], "hall daemon start");
    // `stop` says you don't want it, which settles the flag.
    let r = env.hall(&env.repo, &["daemon", "stop"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert!(!flagged(&env));
    let r = env.hall(&env.repo, &["daemon", "stop"]);
    assert_eq!(r.json["changed"], false, "stop is idempotent");
}

/// Always stops the background daemon, even when an assertion fails.
#[cfg(unix)]
struct StopOnDrop<'a>(&'a Env);

#[cfg(unix)]
impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        let _ = self.0.cmd(&self.0.root).args(["daemon", "stop"]).output();
    }
}

#[cfg(unix)]
fn bg(env: &Env, script: &Path, args: &[&str]) -> Reply {
    let out = env
        .cmd(&env.root)
        .env("HALL_RUNNER", format!("fake:{}", script.display()))
        .env("HALL_DAEMON_POLL", "200ms")
        .env("HALL_DAEMON_SERVICE_DRY", "1")
        .args(args)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    Reply {
        json: serde_json::from_str(stdout.trim()).unwrap_or(Value::Null),
        code: out.status.code().unwrap_or(-1),
        stdout,
    }
}

// Unix only: it runs a real background process, and process lifetime and
// file locks on Windows CI are too slow to make this test reliable.
#[cfg(unix)]
#[test]
fn start_status_stop_in_the_background() {
    let env = Env::initialized();
    let script = env.script(json!([]));
    let _guard = StopOnDrop(&env);

    let r = bg(&env, &script, &["daemon", "status"]);
    assert_eq!(r.json["running"], false, "{}", r.stdout);

    let r = bg(&env, &script, &["daemon", "start", "--at-login"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["running"], true);
    assert_eq!(r.json["changed"], true);
    assert_eq!(r.json["state"]["wanted"], true);
    assert!(r.json["state"]["pid"].as_u64().unwrap() > 0);
    assert!(r.json["state"]["heartbeat"].is_string());
    let svc = &r.json["service"];
    assert_eq!(svc["dry_run"], true, "{}", r.stdout);
    assert_eq!(svc["action"], "install");
    assert_eq!(svc["changed"], true);
    assert_eq!(svc["label"], "dev.hallmark.daemon");
    assert_eq!(svc["args"], json!(["daemon", "run"]));

    // Idempotent.
    let again = bg(&env, &script, &["daemon", "start", "--at-login"]);
    assert_eq!(again.json["changed"], false, "{}", again.stdout);
    assert_eq!(again.json["state"]["pid"], r.json["state"]["pid"]);
    // One instance only.
    let second = bg(&env, &script, &["daemon", "run"]);
    assert_eq!(second.code, 7, "{}", second.stdout);
    assert_eq!(second.json["error"]["code"], "CLAIMED");

    // It runs passes over the registered repo.
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        let s = bg(&env, &script, &["daemon", "status"]);
        if s.json["repos"][0]["last_pass"].is_object() || Instant::now() > deadline {
            break s;
        }
        hallmark::daemon::nap(Duration::from_millis(100));
    };
    assert_eq!(status.json["running"], true, "{}", status.stdout);
    assert_eq!(status.json["at_login"], true);
    assert_eq!(status.json["repos"][0]["name"], "app");
    assert_eq!(
        status.json["repos"][0]["last_pass"]["result"], "idle",
        "{}",
        status.stdout
    );
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(!inbox.stdout.contains("daemon_stopped"), "{}", inbox.stdout);

    let r = bg(&env, &script, &["daemon", "stop", "--at-login"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["running"], false, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert_eq!(r.json["service"]["action"], "uninstall");
    assert_eq!(r.json["service"]["changed"], true);
    assert_eq!(r.json["state"]["wanted"], false);
    assert!(r.json["state"]["heartbeat"].is_null(), "{}", r.stdout);
    let again = bg(&env, &script, &["daemon", "stop", "--at-login"]);
    assert_eq!(again.json["changed"], false, "{}", again.stdout);

    let st = bg(&env, &script, &["daemon", "status"]);
    assert_json_snapshot!("daemon_status_stopped", scrub(&env, &st.json), {
        ".state.pid" => "[pid]",
        ".state.started_at" => "[time]",
        ".state.stopped_at" => "[time]",
        ".state.passes" => "[passes]",
        ".repos[].last_pass.at" => "[time]",
    });
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(!inbox.stdout.contains("daemon_stopped"));
    let log = std::fs::read_to_string(env.home.join("daemon").join("daemon.log")).unwrap();
    assert!(log.contains("daemon started"), "{log}");
    assert!(log.contains("daemon stopped"), "{log}");
    // The refused second `daemon run` never ran: it is not a stop.
    assert!(!log.contains("stopped on an error"), "{log}");
}

/// Replaces the `gates = []` line `hall init` wrote.
#[cfg(unix)]
fn set_gates(repo: &Path, gate: &str) {
    let cfg = repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let text: Vec<String> = text
        .lines()
        .map(|l| {
            if l.starts_with("gates") {
                format!("gates = [\"{gate}\"]")
            } else {
                l.to_string()
            }
        })
        .collect();
    std::fs::write(&cfg, text.join("\n")).unwrap();
    git(repo, &["commit", "-qam", "gates"]);
}

/// Creates the file a waiting gate looks for, also when the test fails.
#[cfg(unix)]
struct Release(PathBuf);

#[cfg(unix)]
impl Drop for Release {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.0, "");
    }
}

// Unix only: a real background daemon and a gate that waits.
#[cfg(unix)]
#[test]
fn a_slow_repo_does_not_hold_the_others() {
    let env = Env::initialized();
    let api = second_repo(&env, "api");
    // app's gate runs until the test lets it go.
    let release = env.repo.with_file_name("release");
    let wait = format!("until [ -f '{}' ]; do sleep 0.1; done", release.display());
    set_gates(&env.repo, &wait);
    set_gates(&api, "git --version");
    let item = |repo: &Path, title: &str| {
        let r = env.hall(repo, &["new", "--title", title]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
        commit_file(&wt, "work.txt", title);
        assert_eq!(env.hall(&wt, &["ready"]).code, 0);
        r.json["id"].as_str().unwrap().to_string()
    };
    let slow = item(&env.repo, "Slow gate");
    let fast = item(&api, "Fast gate");
    let verdict = json!({"summary": "Fine.", "findings": [], "prior": [], "learnings": []});
    let script = env.script(json!([{"role": "reviewer", "structured": verdict}]));
    let _guard = StopOnDrop(&env);
    // Declared after the guard, so dropped first: the daemon can then stop.
    let _release = Release(release);
    let r = bg(&env, &script, &["daemon", "start"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    // While app's gate waits, api's item goes through its checks and, in a
    // later pass of its own, its review. The old daemon held api's second
    // pass until app's pass ended.
    let state = |repo: &Path, id: &str| {
        env.hall(repo, &["status", id]).json["state"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    let reviewed = |repo: &Path, id: &str| {
        let journal = repo
            .join(".git/hallmark/items")
            .join(id)
            .join("events.jsonl");
        std::fs::read_to_string(journal)
            .unwrap_or_default()
            .contains("\"event\":\"verdict\"")
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(18);
    while !reviewed(&api, &fast) && std::time::Instant::now() < deadline {
        hallmark::daemon::nap(std::time::Duration::from_millis(100));
    }
    assert!(reviewed(&api, &fast), "api waited for app's slow gate");
    assert_eq!(
        state(&env.repo, &slow),
        "checks",
        "app's gate is still running"
    );
}

/// A registered repo that's gone gets no worker jobs: the log says so once,
/// not once per worker per round, and once more when it's back (ADR 0089).
#[cfg(unix)]
#[test]
fn a_missing_repo_is_logged_once_and_comes_back() {
    let env = Env::initialized();
    let reg = env.home.join("repos.json");
    let later = env.root.join("later");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&reg).unwrap()).unwrap();
    v["repos"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "later", "path": p(&later)}));
    std::fs::write(&reg, v.to_string()).unwrap();
    let script = env.script(json!([]));
    let _guard = StopOnDrop(&env);
    let r = bg(&env, &script, &["daemon", "start"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    let log =
        || std::fs::read_to_string(env.home.join("daemon").join("daemon.log")).unwrap_or_default();
    let lines = |needle: &str| log().lines().filter(|l| l.contains(needle)).count();
    let wait = |what: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while !what() && std::time::Instant::now() < deadline {
            hallmark::daemon::nap(std::time::Duration::from_millis(100));
        }
    };
    wait(&|| lines("later: skipped") > 0);
    // Many 200ms rounds later, still one line, and no per-worker skips.
    hallmark::daemon::nap(std::time::Duration::from_millis(1500));
    assert_eq!(lines("later: skipped until it's back"), 1, "{}", log());
    assert_eq!(lines("later: skipped"), 1, "{}", log());
    let entry = || {
        read_state(&env)["repos"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["name"] == "later").cloned())
            .unwrap_or(Value::Null)
    };
    assert_eq!(entry()["result"], "missing", "status says why");

    // It's set up now: one line says so, and its workers run again.
    second_repo(&env, "later");
    wait(&|| lines("later: back") > 0 && entry()["result"] != "missing");
    assert_eq!(lines("later: back"), 1, "{}", log());
    assert_ne!(entry()["result"], "missing", "{}", log());
}

#[test]
fn resume_lifts_a_pause_before_its_time() {
    let env = Env::initialized();
    let now = Timestamp::now();
    write_state(
        &env,
        json!({
            "pid": 0, "started_at": null, "heartbeat": null, "wanted": false,
            "paused": {
                "reason": "H-0007 review: Claude's plan limit",
                "until": (now + jiff::SignedDuration::from_mins(30)).display_with_offset(jiff::tz::Offset::UTC).to_string(),
                "since": now.display_with_offset(jiff::tz::Offset::UTC).to_string(),
                "repo": "app",
                "journals": [hall_root(&env.repo)],
            }
        }),
    );
    let r = env.hall(&env.repo, &["daemon", "resume"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert!(r.json["note"].as_str().unwrap().contains("plan limit"));
    assert!(read_state(&env)["paused"].is_null(), "the pause is gone");
    assert_eq!(events(&env.repo_journal()).last().unwrap(), "unpaused");
    // Nothing left to lift.
    let again = env.hall(&env.repo, &["daemon", "resume"]);
    assert_eq!(again.json["changed"], false);
    assert_eq!(again.json["note"], "not paused");
}

/// A pause (Claude's usage or session limit, the daily budget) is in the
/// inbox with the way to retry now, until it ends or `hall daemon resume`.
#[test]
fn a_pause_is_in_the_inbox_until_resumed() {
    let env = Env::initialized();
    let now = Timestamp::now();
    write_state(
        &env,
        json!({
            "pid": std::process::id(), "started_at": now.display_with_offset(jiff::tz::Offset::UTC).to_string(),
            "heartbeat": now.display_with_offset(jiff::tz::Offset::UTC).to_string(), "wanted": true,
            "paused": {
                "reason": "rate limited",
                "until": (now + jiff::SignedDuration::from_hours(1)).display_with_offset(jiff::tz::Offset::UTC).to_string(),
                "since": now.display_with_offset(jiff::tz::Offset::UTC).to_string(),
            },
        }),
    );
    let r = env.hall(&env.repo, &["inbox"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let entries = r.json["entries"].as_array().unwrap();
    let paused = entries
        .iter()
        .find(|e| e["kind"] == "paused")
        .unwrap_or_else(|| panic!("{}", r.stdout));
    assert!(
        paused["text"]
            .as_str()
            .unwrap()
            .starts_with("The loop is paused: rate limited, until "),
        "{paused}"
    );
    assert_eq!(paused["answer_with"][0], "hall daemon resume");
    let n = entries.iter().position(|e| e["kind"] == "paused").unwrap() + 1;
    let r = env.hall(&env.repo, &["inbox", &n.to_string()]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["actions"][0]["command"], "hall daemon resume");
    assert!(r.json["why"].as_str().unwrap().contains("session limit"));

    // A pause that ends on another day names the day.
    let mut s = read_state(&env);
    s["paused"]["until"] = json!(
        (now + jiff::SignedDuration::from_hours(2 * 24))
            .display_with_offset(jiff::tz::Offset::UTC)
            .to_string()
    );
    write_state(&env, s);
    let r = env.hall(&env.repo, &["inbox"]);
    let text = r.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "paused")
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    let day = (now + jiff::SignedDuration::from_hours(2 * 24))
        .to_zoned(jiff::tz::TimeZone::system())
        .strftime("until %a %b %-d ")
        .to_string();
    assert!(text.contains(&day), "{text} should contain {day}");

    // A spent daily budget offers the grant, not a resume that pauses again.
    let mut s = read_state(&env);
    s["paused"]["reason"] = json!(
        "the daily budget is spent (1M of 1M weighted tokens today); the loop waits until \
         00:00 UTC, or `hall budget --grant` lets it go on today"
    );
    write_state(&env, s);
    let r = env.hall(&env.repo, &["inbox"]);
    let e = r.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "paused")
        .unwrap()
        .clone();
    assert_eq!(e["answer_with"][0], "hall budget --grant");
    let n = r.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["kind"] == "paused")
        .unwrap()
        + 1;
    let r = env.hall(&env.repo, &["inbox", &n.to_string()]);
    assert_eq!(r.json["actions"][0]["command"], "hall budget --grant");
    let mut s = read_state(&env);
    s["paused"]["reason"] = json!("rate limited");
    write_state(&env, s);

    let r = env.hall(&env.repo, &["daemon", "resume"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let r = env.hall(&env.repo, &["inbox"]);
    assert!(
        !r.json["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "paused"),
        "{}",
        r.stdout
    );
}

/// A pause whose time has passed (the daemon stopped mid-pause) is no longer
/// in the inbox.
#[test]
fn an_expired_pause_is_not_in_the_inbox() {
    let env = Env::initialized();
    let now = Timestamp::now();
    write_state(
        &env,
        json!({
            "pid": 0, "started_at": null, "heartbeat": null, "wanted": false,
            "paused": {
                "reason": "rate limited",
                "until": (now - jiff::SignedDuration::from_mins(5)).display_with_offset(jiff::tz::Offset::UTC).to_string(),
                "since": (now - jiff::SignedDuration::from_hours(1)).display_with_offset(jiff::tz::Offset::UTC).to_string(),
            },
        }),
    );
    let r = env.hall(&env.repo, &["inbox"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        !r.json["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "paused"),
        "{}",
        r.stdout
    );
}

/// A running daemon rides out a state file it can't read for several
/// seconds: same process, same instance lock, a fresh heartbeat after, and
/// the log says why rounds were skipped (ADR 0073).
#[cfg(unix)]
#[test]
fn a_running_daemon_survives_an_unreadable_state_file() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let script = env.script(json!([]));
    let _guard = StopOnDrop(&env);
    let r = bg(&env, &script, &["daemon", "start"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let pid = r.json["state"]["pid"].as_u64().unwrap();
    let p = state_path(&env);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_to_string(&p).is_ok() {
        // Running as root: permissions don't stop a read.
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        return;
    }
    // Three checks a second apart: a missing file would stop it by then.
    hallmark::daemon::nap(Duration::from_secs(3));
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    let restored = Timestamp::now();
    let deadline = Instant::now() + Duration::from_secs(20);
    let st = loop {
        let st = read_state(&env);
        let beat = st["heartbeat"]
            .as_str()
            .and_then(|h| h.parse::<Timestamp>().ok());
        if beat.is_some_and(|b| b > restored) || Instant::now() > deadline {
            break st;
        }
        hallmark::daemon::nap(Duration::from_millis(100));
    };
    assert_eq!(st["wanted"], true, "{st}");
    assert_eq!(st["pid"], pid, "{st}");
    let beat: Timestamp = st["heartbeat"].as_str().unwrap().parse().unwrap();
    assert!(beat > restored, "no heartbeat after the outage: {st}");
    let s = bg(&env, &script, &["daemon", "status"]);
    assert_eq!(s.json["running"], true, "{}", s.stdout);
    let log = std::fs::read_to_string(env.home.join("daemon").join("daemon.log")).unwrap();
    assert!(log.contains("could not read the daemon state"), "{log}");
    // Said once when it starts, not every pass, and again when it clears.
    assert_eq!(
        log.matches("could not read the daemon state").count(),
        1,
        "{log}"
    );
    assert!(log.contains("readable again"), "{log}");
}

/// A `daemon run` whose first state update fails ends on an error, and the
/// reason is in daemon.log: a login service's output goes nowhere (ADR 0073).
#[cfg(unix)]
#[test]
fn a_loop_that_ends_on_an_error_logs_why() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    let script = env.script(json!([]));
    write_state(&env, json!({"wanted": false}));
    let p = state_path(&env);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_to_string(&p).is_ok() {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        return;
    }
    let r = bg(&env, &script, &["daemon", "run"]);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_ne!(r.code, 0, "{}", r.stdout);
    let log = std::fs::read_to_string(env.home.join("daemon").join("daemon.log")).unwrap();
    assert!(log.contains("daemon stopped on an error"), "{log}");
}

/// A state file that exists but can't be read (out of file handles, in the
/// field) is an error for a writer: it is never replaced by a default,
/// whose `wanted = false` would stop the loop (ADR 0073).
#[cfg(unix)]
#[test]
fn an_unreadable_state_file_is_not_reset() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::initialized();
    write_state(&env, json!({"wanted": true, "pid": 4242, "passes": 7}));
    let p = state_path(&env);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_to_string(&p).is_ok() {
        // Running as root: permissions don't stop a read.
        return;
    }
    let r = env.hall(&env.repo, &["daemon", "stop"]);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_ne!(r.code, 0, "{}", r.stdout);
    let st = read_state(&env);
    assert_eq!(st["wanted"], true, "{st}");
    assert_eq!(st["pid"], 4242, "{st}");
}

// Unix only, like the test above: a real background daemon.
#[cfg(unix)]
#[test]
fn ps_lists_the_daemon_and_kill_stops_it_like_daemon_stop() {
    let env = Env::initialized();
    let script = env.script(json!([]));
    let _guard = StopOnDrop(&env);
    let r = bg(&env, &script, &["daemon", "start"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let pid = r.json["state"]["pid"].clone();

    let ps = bg(&env, &script, &["ps", "--kind", "daemon"]);
    assert_eq!(ps.code, 0, "{}", ps.stdout);
    let list = ps.json["instances"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{}", ps.stdout);
    assert_eq!(list[0]["pid"], pid);
    assert_eq!(list[0]["kind"], "daemon");
    assert_eq!(list[0]["args"], json!(["daemon", "run"]));

    let k = bg(&env, &script, &["kill", "--kind", "daemon"]);
    assert_eq!(k.code, 0, "{}", k.stdout);
    assert_eq!(k.json["stopped"][0]["pid"], pid);
    assert_eq!(k.json["stopped"][0]["stopped"], true, "{}", k.stdout);
    let st = bg(&env, &script, &["daemon", "status"]);
    assert_eq!(st.json["running"], false, "{}", st.stdout);
    assert_eq!(st.json["state"]["wanted"], false, "stopped on purpose");
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(!inbox.stdout.contains("daemon_stopped"), "{}", inbox.stdout);
    let ps = bg(&env, &script, &["ps"]);
    assert_eq!(ps.json["instances"], json!([]), "{}", ps.stdout);
}
