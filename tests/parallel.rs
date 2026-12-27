//! Each phase runs several items at once, per `[parallel]` (ADR 0026).

use std::path::{Path, PathBuf};

use crate::common::{Env, commit_file, git};
use serde_json::{Value, json};

/// Sets the gates (a top-level key) and appends a `[parallel]` table.
fn set_config(repo: &Path, gates: &str, parallel: &str) {
    let cfg = repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    let kept: Vec<&str> = text.lines().filter(|l| !l.starts_with("gates")).collect();
    std::fs::write(
        &cfg,
        format!("{gates}\n{}\n\n[parallel]\n{parallel}\n", kept.join("\n")),
    )
    .unwrap();
    git(repo, &["commit", "-qam", "config"]);
}

fn ready(env: &Env, title: &str) -> (String, PathBuf) {
    let (id, wt) = env.new_item(title);
    commit_file(&wt, "work.txt", title);
    assert_eq!(env.hall(&wt, &["ready"]).code, 0);
    (id, wt)
}

#[test]
fn each_phase_takes_up_to_its_parallel_count() {
    let env = Env::initialized();
    set_config(&env.repo, "gates = []", "checks = 2\nreview = 1");
    let ids: Vec<String> = (1..=3)
        .map(|n| ready(&env, &format!("Item {n}")).0)
        .collect();
    let claim = |holder: &str| {
        env.hall(
            &env.repo,
            &["next", "--role", "assayer", "--holder", holder],
        )
        .json["work"]["id"]
            .as_str()
            .map(String::from)
    };
    // Two checks at once, oldest first; the third waits for a slot.
    assert_eq!(claim("a").as_deref(), Some(ids[0].as_str()));
    assert_eq!(claim("b").as_deref(), Some(ids[1].as_str()));
    assert_eq!(claim("c"), None, "checks = 2");
    // A slot frees up: the oldest unclaimed item takes it.
    env.hall(
        &env.repo,
        &[
            "next",
            "--role",
            "assayer",
            "--holder",
            "a",
            "--item",
            &ids[0],
            "--release",
        ],
    );
    assert_eq!(claim("c").as_deref(), Some(ids[0].as_str()));
    assert_eq!(claim("d"), None, "still two at once");
}

// Unix only: each gate waits until both have started, which only happens when
// the checks overlap. One after the other, the first would wait until its
// limit and fail.
#[cfg(unix)]
#[test]
fn the_daemon_runs_checks_side_by_side() {
    let env = Env::initialized();
    let started = env.root.join("started");
    std::fs::create_dir(&started).unwrap();
    let gate = format!(
        "touch '{d}'/$$; until [ $(ls '{d}' | wc -l) -ge 2 ]; do sleep 0.1; done",
        d = started.display()
    );
    set_config(
        &env.repo,
        &format!("gates = [\"{gate}\"]\ngates_timeout = \"15s\""),
        "checks = 2",
    );
    let (a, _) = ready(&env, "First");
    let (b, _) = ready(&env, "Second");
    let script = env.script(json!([]));
    let out = env
        .cmd(&env.root)
        .env("HALL_RUNNER", format!("fake:{}", script.display()))
        .env("HALL_DAEMON_POLL", "200ms")
        .args(["daemon", "start"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let state = |id: &str| {
        env.hall(&env.repo, &["status", id]).json["state"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
    while (state(&a) == "checks" || state(&b) == "checks") && std::time::Instant::now() < deadline {
        hallmark::daemon::nap(std::time::Duration::from_millis(100));
    }
    let _ = env.cmd(&env.root).args(["daemon", "stop"]).output();
    assert_ne!(state(&a), "checks");
    assert_ne!(state(&b), "checks");
    for id in [&a, &b] {
        let journal = env
            .repo
            .join(".git/hallmark/items")
            .join(id)
            .join("events.jsonl");
        let checks = std::fs::read_to_string(journal)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|e| e["event"] == "checks")
            .unwrap();
        assert_eq!(checks["passed"], true, "{checks}");
    }
    // Each ran in its own slot of the assay pool.
    let parent = env.repo.parent().unwrap();
    assert!(parent.join("app-assay").is_dir());
    assert!(parent.join("app-assay-2").is_dir());
}

#[test]
fn every_check_slot_goes_in_assay_dir() {
    let env = Env::initialized();
    set_config(
        &env.repo,
        "gates = [\"git --version\"]\nassay_dir = \"../.worktrees/{repo}\"",
        "checks = 2",
    );
    let (_, wt) = ready(&env, "First");
    let sha = git(&wt, &["rev-parse", "HEAD"]);
    // Slot 1 is busy, so the checks take slot 2.
    let slots = env.repo.join(".git/hallmark/slots");
    std::fs::create_dir_all(&slots).unwrap();
    let lock = std::fs::File::create(slots.join("checks-1.lock")).unwrap();
    fs4::FileExt::try_lock(&lock).unwrap();
    let script = env.script(json!([]));
    let r = env.hall_fake(
        &env.repo,
        &script,
        &["daemon", "run", "--once", "--only", "assayer"],
    );
    assert!(r.json["steps"][0]["error"].is_null(), "{}", r.stdout);
    let dir = env.root.join(".worktrees").join("app");
    assert_eq!(git(&dir.join("app-assay-2"), &["rev-parse", "HEAD"]), sha);
    assert!(!dir.join("app-assay").exists(), "slot 1 was busy");
    assert!(!env.root.join("app-assay-2").exists());
}
