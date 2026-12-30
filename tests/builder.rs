//! The Builder (ADR 0084): develops an item no session works on, with the
//! fake runner. No test spends model usage.

use crate::c_support::*;
use crate::common::{Env, assert_confined, git, p};
use hallmark::event::{Body, Event, Usage};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// A repo with the Builder on.
fn on() -> Env {
    let env = Env::initialized();
    set_config(&env, "builder", "true");
    env
}

fn pass_at(env: &Env, script: &Path, minutes: i64) -> Value {
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(minutes);
    let args = ["daemon", "run", "--once", "--only", "builder"];
    let r = env.hall_fake_at(&env.repo, script, now, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["steps"][0].clone()
}

/// One pass, long after the item started.
fn pass(env: &Env, script: &Path) -> Value {
    pass_at(env, script, 5)
}

fn what(step: &Value) -> &str {
    step["what"].as_str().unwrap_or_default()
}

fn idle(env: &Env, step: &Value) {
    assert_eq!(step["progress"], "idle", "{step}");
    assert!(step["error"].is_null(), "{step}");
    assert!(env.fake_calls().is_empty(), "no model run");
}

/// Builds the file, commits and proposes, as the agent is told to.
fn builds() -> Value {
    json!({
        "role": "builder",
        "files": {"retry.rs": "fn retry() {}\n"},
        "run": [
            "git add -A",
            "git commit -qm \"feat: retry\"",
            "{hall} ready",
            "{hall} propose-ready --summary Retries. --tested \"retry.rs covers it\"",
        ],
    })
}

#[test]
fn an_unattended_item_is_built_and_proposed() {
    let env = on();
    set_config(&env, "gates", "[\"cargo test\"]");
    let (id, wt) = env.new_item("Retry webhooks");
    append(
        &env,
        &id,
        "agent",
        Body::ScopeAdded {
            request:
                "Retry a failed webhook.\n\nThe Lead's advice (not a requirement): reuse send()."
                    .into(),
            criteria: vec!["A failed delivery is sent again.".into()],
            reason: None,
            plan: None,
        },
    );
    let before = git(&wt, &["rev-parse", "HEAD"]);
    let script = env.script(json!([builds()]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("built and sent to review"), "{step}");
    assert_eq!(state(&env, &id), "checks");

    // Its commit is on the item's branch, proposed by the Builder.
    assert_eq!(
        git(&wt, &["log", "--format=%s", &format!("{before}..HEAD")]),
        "feat: retry"
    );
    let proposed = events(&env, &id, "proposed_ready");
    assert_eq!(proposed.len(), 1);
    assert_eq!(proposed[0]["actor"], "builder");
    // `hall ready` is refused in its run: the only ready is the proposal's.
    assert_eq!(events(&env, &id, "ready").len(), 1);

    let calls = env.fake_calls();
    assert_eq!(calls.len(), 1);
    let c = &calls[0];
    assert_eq!(c["agent"], "hallmark:builder");
    assert_eq!(c["model"], "sonnet");
    assert_eq!(c["max_budget_usd"], 5.0);
    assert_eq!(c["cwd"], p(&wt));
    assert_confined(c);
    let tools = c["allowed_tools"].to_string();
    for t in ["Bash(cargo test:*)", "Bash(hall propose-ready:*)"] {
        assert!(tools.contains(t), "{t} in {tools}");
    }
    assert!(!tools.contains("push") && !tools.contains("hall fixed"));
    let prompt = c["prompt"].as_str().unwrap();
    for part in [
        "Retry a failed webhook.",
        "- A failed delivery is sent again.",
        "reuse send()",
        "--tested",
    ] {
        assert!(prompt.contains(part), "{part} in {prompt}");
    }
    // Booked to the Builder, under its own budget.
    assert_eq!(events(&env, &id, "usage")[0]["room"], "build");

    // Nothing left to build: no second run.
    let step = pass(&env, &script);
    assert_eq!(step["progress"], "idle", "{step}");
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn the_builder_is_off_by_default() {
    let env = Env::initialized();
    env.new_item("Retry webhooks");
    let script = env.script(json!([builds()]));
    idle(&env, &pass(&env, &script));
}

#[test]
fn an_item_someone_works_on_is_left_alone() {
    let env = on();
    let script = env.script(json!([builds()]));
    let (id, wt) = env.new_item("Retry webhooks");
    // Just started: a session may be about to join it.
    idle(&env, &pass_at(&env, &script, 0));

    // A headless run's edit there doesn't count as a session...
    let edit = json!({
        "session_id": "s1", "cwd": p(&wt), "tool_name": "Write",
        "tool_input": {"file_path": p(&wt.join("a.rs")), "content": ""},
    });
    env.cmd(&env.repo)
        .env("HALL_HEADLESS", "1")
        .env("HALL_ACTOR", "fixer")
        .args(["hook", "pre-tool-use"])
        .write_stdin(edit.to_string())
        .assert()
        .success();
    assert!(events(&env, &id, "session_bound").is_empty());
    // ...and a person's does.
    env.hook("pre-tool-use", &edit);
    assert_eq!(events(&env, &id, "session_bound").len(), 1);
    idle(&env, &pass(&env, &script));
}

#[test]
fn changes_the_builder_did_not_make_hold_the_item() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    std::fs::write(wt.join("mine.rs"), "// by hand\n").unwrap();
    let script = env.script(json!([builds()]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("mine.rs"), "{step}");
    assert_eq!(events(&env, &id, "held").len(), 1);
    assert!(env.fake_calls().is_empty());
}

/// Sets when `file` was last written, `secs` from now.
fn written_at(file: &Path, secs: i64) {
    let by = Duration::from_secs(secs.unsigned_abs());
    let now = SystemTime::now();
    let t = if secs < 0 { now - by } else { now + by };
    let f = std::fs::File::options().write(true).open(file).unwrap();
    f.set_modified(t).unwrap();
}

#[test]
fn a_run_from_before_the_item_moved_explains_no_changes() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    let script = env.script(json!([builds(), builds()]));
    pass(&env, &script);
    assert_eq!(state(&env, &id), "checks");
    // The run was an hour ago, and your file is older still.
    let runs = hall(&env).item_runs(id.parse().unwrap());
    for f in std::fs::read_dir(runs).unwrap() {
        let f = f.unwrap().path();
        if f.to_string_lossy().ends_with("-builder.jsonl") {
            written_at(&f, -3600);
        }
    }
    let r = env.hall(&wt, &["pull-back", "--reason", "rename it"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    std::fs::write(wt.join("mine.rs"), "// by hand\n").unwrap();
    written_at(&wt.join("mine.rs"), -7200);
    let step = pass(&env, &script);
    assert!(what(&step).contains("mine.rs"), "{step}");
    assert_eq!(events(&env, &id, "held").len(), 1);
    assert_eq!(env.fake_calls().len(), 1);
}

fn codex_build() -> Value {
    json!({"role":"builder","files":{"built":"ok\n"},"structured":{
        "complete":true,"summary":"feat: build", "tested":"Verified built", "files":["built"], "ask":false
    }})
}

#[test]
fn builder_retries_on_codex_in_the_same_pass_after_a_claude_limit() {
    let env = on();
    set_config(&env, "roles.build.fallback", r#"["codex:gpt-6.3-astra"]"#);
    let (id, _) = env.new_item("Retry webhooks");
    let script = env.script(json!([
        {"role": "builder", "fail": "rate_limit"},
        codex_build(),
    ]));
    let step = pass(&env, &script);
    assert_eq!(state(&env, &id), "checks", "{step}");
    assert!(events(&env, &id, "held").is_empty());
    assert!(events(&env, &id, "run_failed").is_empty());
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert!(
        inbox.json["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] != "paused"),
        "{}",
        inbox.stdout
    );
    let status = env.hall(&env.repo, &["daemon", "status"]);
    assert!(
        status.json["state"]["paused"].is_null(),
        "{}",
        status.stdout
    );
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[0]["engine"].is_null());
    assert_eq!(calls[1]["engine"], "codex");
    assert_eq!(calls[1]["model"], "gpt-6.3-astra");
    assert_eq!(calls[0]["cwd"], calls[1]["cwd"]);
    let log = std::fs::read_to_string(env.root.join("notify.log")).unwrap();
    let notice: Value = serde_json::from_str(&log).unwrap();
    let body = notice["body"].as_str().unwrap();
    assert!(body.starts_with(&format!("Engine changed: {id} builder switched from claude:sonnet to codex:gpt-6.3-astra (rate-limited until ")), "{body}");
    let hud = env.hall(&env.repo, &["hud", "--lines", "150"]);
    assert!(
        hud.json["live"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().ends_with(body))
    );
}

#[test]
fn edits_made_after_the_last_run_hold_the_item() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    let script = env.script(json!([
        {"role": "builder", "files": {"half.rs": "// half\n"}, "fail": "rate_limit"},
        builds(),
    ]));
    pass(&env, &script);
    std::fs::write(wt.join("mine.rs"), "// by hand\n").unwrap();
    written_at(&wt.join("mine.rs"), 60);
    let step = pass_at(&env, &script, 600);
    assert!(
        what(&step).contains("mine.rs") && !what(&step).contains("half.rs"),
        "{step}"
    );
    assert_eq!(events(&env, &id, "held").len(), 1);
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn two_failed_runs_hold_the_item() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    let script = env.script(json!([
        {"role": "builder", "files": {"half.rs": "// half\n"}, "fail": "timeout"},
        {"role": "builder", "result": "The registry is blocked."},
        builds(),
    ]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("failed"), "{step}");
    assert!(events(&env, &id, "held").is_empty(), "one retry first");

    // The next run goes on from what the first left, and ends unproposed.
    let step = pass(&env, &script);
    assert!(what(&step).contains("held"), "{step}");
    let prompt = env.fake_calls()[1]["prompt"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("## Your previous run failed") && prompt.contains("half.rs"),
        "{prompt}"
    );
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["kind"], "run_failed");
    let reason = held[0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("propose-ready") && reason.contains("The registry is blocked."),
        "{reason}"
    );

    // No third run by itself; `hall retry` starts one, leftovers and all.
    let step = pass(&env, &script);
    assert_eq!(step["progress"], "idle", "{step}");
    assert_eq!(env.fake_calls().len(), 2);
    let r = env.hall(&wt, &["retry", "--reason", "the registry is allowed now"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.stdout.contains("picks it up again"), "{}", r.stdout);
    let step = pass(&env, &script);
    assert!(what(&step).contains("built"), "{step}");
    let prompt = env.fake_calls()[2]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("the registry is allowed now"), "{prompt}");
    assert_words_given(&env, &id);
}

/// The Builder had the person's words; no later run gets them again.
fn assert_words_given(env: &Env, id: &str) {
    let given = events(env, id, "reasons_delivered");
    assert_eq!(given.len(), 1, "{given:?}");
    assert_eq!(given[0]["to"], "builder");
    let journal: Vec<Event> = env
        .journal(id)
        .into_iter()
        .map(|e| serde_json::from_value(e).unwrap())
        .collect();
    assert!(hallmark::words::pending(&journal, "reviewer").is_none());
}

#[test]
fn the_words_stay_until_a_run_proposes() {
    let env = on();
    let (id, _) = env.new_item("Retry webhooks");
    append(
        &env,
        &id,
        "you",
        Body::PulledBack {
            reason: Some("rename the flag to --cap".into()),
        },
    );
    let mut then_fails = builds();
    then_fails["fail"] = json!("timeout");
    let script = env.script(json!([
        {"role": "builder", "result": "Not yet."},
        then_fails,
    ]));
    pass(&env, &script);
    assert!(events(&env, &id, "reasons_delivered").is_empty());
    pass(&env, &script);
    let prompt = env.fake_calls()[1]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("rename the flag to --cap"), "{prompt}");
    // It proposed and then failed: it still had the words.
    assert_eq!(state(&env, &id), "checks");
    assert_words_given(&env, &id);
}

#[test]
fn a_run_cut_off_by_the_plan_limit_is_gone_on_with() {
    let env = on();
    let (id, _) = env.new_item("Retry webhooks");
    let script = env.script(json!([
        {"role": "builder", "files": {"half.rs": "// half\n"}, "fail": "rate_limit"},
        builds(),
    ]));
    let step = pass(&env, &script);
    assert_eq!(step["progress"], "pause", "{step}");
    let step = pass_at(&env, &script, 600);
    assert!(what(&step).contains("built"), "{step}");
    assert!(events(&env, &id, "held").is_empty());
    let prompt = env.fake_calls()[1]["prompt"].as_str().unwrap().to_string();
    assert!(
        prompt.contains("uncommitted changes") && prompt.contains("half.rs"),
        "{prompt}"
    );
}

#[test]
fn retry_leaves_delivery_office_work_to_the_loop() {
    let env = on();
    let requests = [
        Body::RebaseRequested {
            onto: "main".into(),
            reason: "moved".into(),
            files: Vec::new(),
        },
        Body::FeedbackRequested {
            pr_url: "u".into(),
            comments: Vec::new(),
            until: jiff::Timestamp::now(),
        },
        Body::CiFixRequested {
            pr_url: "u".into(),
            failing: Vec::new(),
        },
    ];
    for request in requests {
        let (id, wt) = env.new_item("Retry webhooks");
        append(&env, &id, "agent", Body::SessionBound {});
        append(&env, &id, "shipper", request);
        append(
            &env,
            &id,
            "shipper",
            Body::Held {
                kind: hallmark::item::HoldKind::Other,
                reason: "stuck".into(),
            },
        );
        let r = env.hall(&wt, &["retry", "--reason", "go on"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        assert!(r.stdout.contains("picks it up again"), "{}", r.stdout);
        assert_eq!(env.hall(&wt, &["drop", "--reason", "done"]).code, 0);
    }
}

#[test]
fn an_item_pulled_out_of_review_is_left_alone() {
    let env = on();
    let script = env.script(json!([builds(), builds()]));
    let (id, wt) = env.new_item("Retry webhooks");
    pass(&env, &script);
    assert_eq!(state(&env, &id), "checks");
    // `p` in the terminal app, on the only item.
    let registry = env.root.join("repos.json");
    let mut app = hallmark::tui::app::App::load(&env.repo, &registry);
    app.pull_back();
    assert_eq!(state(&env, &id), "development");
    let step = pass(&env, &script);
    assert_eq!(step["progress"], "idle", "{step}");
    assert_eq!(env.fake_calls().len(), 1);
    assert_eq!(env.hall(&wt, &["drop", "--reason", "done"]).code, 0);

    // A Claude session in the main checkout does it for you.
    let (id, _) = env.new_item("Cap the retries");
    append(&env, &id, "agent", Body::PulledBack { reason: None });
    let step = pass(&env, &script);
    assert_eq!(step["progress"], "idle", "{step}");
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn an_item_you_take_back_or_reopen_is_left_alone() {
    let env = on();
    let script = env.script(json!([builds()]));
    let (pulled, wt) = env.new_item("Retry webhooks");
    append(&env, &pulled, "you", Body::PulledBack { reason: None });
    idle(&env, &pass(&env, &script));
    assert_eq!(env.hall(&wt, &["drop", "--reason", "done"]).code, 0);

    let (reopened, _) = env.new_item("Cap the retries");
    append(
        &env,
        &reopened,
        "you",
        Body::Reopened {
            pr_url: "https://example.test/pr/1".into(),
            base: "main".into(),
            pr_head: "0".repeat(40),
            worktree: "w".into(),
        },
    );
    idle(&env, &pass(&env, &script));
}

#[test]
fn retry_says_when_the_item_is_no_longer_the_builders() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    let script = env.script(json!([{"role": "builder", "result": "Stuck."}]));
    pass(&env, &script);
    pass(&env, &script);
    assert_eq!(events(&env, &id, "held").len(), 1);
    // Opening the failed run is a session joining the item.
    env.hook(
        "session-start",
        &json!({"session_id": "s1", "cwd": p(&wt), "source": "resume"}),
    );
    assert_eq!(events(&env, &id, "session_bound").len(), 1);
    let r = env.hall(&wt, &["retry", "--reason", "go on"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.stdout.contains("Builder won't build it"), "{}", r.stdout);
}

/// A session that opens the item while the Builder works on it stops the
/// run. `env -u`: it must not look like the run's own session.
#[cfg(unix)]
#[test]
fn a_session_takes_the_item_over_from_a_running_builder() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    let before = git(&wt, &["rev-parse", "HEAD"]);
    let input = env.repo.join(".git/joins.json");
    let session = json!({"session_id": "s1", "cwd": p(&wt), "source": "startup"});
    std::fs::write(&input, session.to_string()).unwrap();
    let joins = format!(
        "env -u HALL_HEADLESS -u HALL_ACTOR {{hall}} hook session-start < \"{}\"",
        input.display()
    );
    let run = json!({
        "role": "builder",
        "files": {"retry.rs": "fn retry() {}\n"},
        "run": ["git add -A", "git commit -qm \"feat: retry\"", joins],
    });
    let script = env.script(json!([run]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("a session took it over"), "{step}");

    // Its commit stays, it is no failure, and the lease is gone.
    let log = git(&wt, &["log", "--format=%s", &format!("{before}..HEAD")]);
    assert_eq!(log, "feat: retry");
    assert_eq!(state(&env, &id), "development");
    assert!(events(&env, &id, "run_failed").is_empty());
    assert!(events(&env, &id, "held").is_empty());
    assert!(
        !env.repo
            .join(format!(".git/hallmark/leases/{id}.json"))
            .exists()
    );

    // The item is the session's: no other run starts.
    assert_eq!(pass(&env, &script)["progress"], "idle");
    assert_eq!(env.fake_calls().len(), 1);
}

#[cfg(unix)]
#[test]
fn no_fallback_runs_once_a_session_took_the_item_over() {
    let env = on();
    set_config(&env, "engines.fallback", "[\"codex:gpt-5\"]");
    let (id, wt) = env.new_item("Retry webhooks");
    let input = env.repo.join(".git/joins.json");
    let session = json!({"session_id": "s1", "cwd": p(&wt), "source": "startup"});
    std::fs::write(&input, session.to_string()).unwrap();
    let joins = format!(
        "env -u HALL_HEADLESS -u HALL_ACTOR {{hall}} hook session-start < \"{}\"",
        input.display()
    );
    // The session joins, and then the run reaches the plan limit.
    let script = env.script(json!([
        {"role": "builder", "run": [joins], "fail": "rate_limit"},
        builds(),
    ]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("a session took it over"), "{step}");
    let calls = env.fake_calls();
    assert_eq!(calls[0]["fallbacks"], json!(["codex:gpt-5"]));
    assert_eq!(calls.len(), 1, "no run starts in the session's worktree");
    assert!(!wt.join("retry.rs").exists());
    assert!(events(&env, &id, "run_failed").is_empty());
}

/// The real adapters, each with a launcher for its CLI: it starts a tool in
/// its group and one that leaves it, and a session joins while they run.
#[cfg(unix)]
#[test]
fn a_session_takes_the_item_over_from_codex_and_antigravity() {
    use std::os::unix::fs::PermissionsExt;
    for (engine, var) in [("codex", "HALL_CODEX"), ("antigravity", "HALL_ANTIGRAVITY")] {
        let env = on();
        set_config(&env, "roles.build.engine", &format!("\"{engine}\""));
        let (id, wt) = env.new_item("Retry webhooks");
        let input = env.root.join("joins.json");
        let session = json!({"session_id": "s1", "cwd": p(&wt), "source": "startup"});
        std::fs::write(&input, session.to_string()).unwrap();
        let ran = env.root.join("ran");
        let (tool, stray) = (env.root.join("tool"), env.root.join("stray"));
        let cli = env.root.join("fake-cli");
        let body = format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\necho ran >> \"{}\"\n\
             sleep 50 &\necho $! > \"{}\"\n\
             perl -e 'setpgrp(0, 0); exec @ARGV' sleep 50 &\necho $! > \"{}\"\n\
             env -u HALL_HEADLESS -u HALL_ACTOR \"{}\" hook session-start < \"{}\"\nwait\n",
            ran.display(),
            tool.display(),
            stray.display(),
            env!("CARGO_BIN_EXE_hall"),
            input.display()
        );
        std::fs::write(&cli, body).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
        let out = env
            .cmd(&env.repo)
            .env(var, &cli)
            .env("HALL_AGY_SANDBOX", "works")
            .env("HALL_PLUGIN_DIR", env.root.join("plugin"))
            .env("HALL_WORKER_NOW", now.to_string())
            .args(["daemon", "run", "--once", "--only", "builder"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let signal = |sig: &str, pid: &Path| {
            let pid = std::fs::read_to_string(pid).unwrap();
            let mut kill = std::process::Command::new("kill");
            kill.args([sig, pid.trim()])
                .stderr(std::process::Stdio::null());
            kill.status().unwrap().success()
        };
        // Stopped here, whatever the test finds.
        let strayed = signal("-KILL", &stray);
        let start = std::time::Instant::now();
        while signal("-0", &tool) && start.elapsed() < Duration::from_secs(10) {
            hallmark::daemon::nap(Duration::from_millis(20));
        }
        assert!(!signal("-0", &tool), "{engine}: its tool goes on working");
        assert!(strayed, "{engine}: it was meant to outlive the stop");
        let live = std::fs::read_to_string(env.repo.join(".git/hallmark/live.log")).unwrap();
        let line = format!("{id} builder run was stopped, but something {engine} (pid ");
        assert!(live.contains(&line), "{engine}: {live}");
        assert_eq!(
            std::fs::read_to_string(&ran).unwrap_or_default(),
            "ran\n",
            "{engine}: {said}"
        );
        assert!(said.contains("a session took it over"), "{engine}: {said}");
        assert_eq!(events(&env, &id, "session_bound").len(), 1, "{engine}");
        assert!(events(&env, &id, "run_failed").is_empty(), "{engine}");
    }
}

#[cfg(unix)]
#[test]
fn a_run_that_proposed_before_a_session_took_over_still_counts_as_built() {
    let env = on();
    let (id, wt) = env.new_item("Retry webhooks");
    append(
        &env,
        &id,
        "you",
        Body::PulledBack {
            reason: Some("rename the flag to --cap".into()),
        },
    );
    let input = env.repo.join(".git/joins.json");
    let session = json!({"session_id": "s1", "cwd": p(&wt), "source": "startup"});
    std::fs::write(&input, session.to_string()).unwrap();
    let joins = format!(
        "env -u HALL_HEADLESS -u HALL_ACTOR {{hall}} hook session-start < \"{}\"",
        input.display()
    );
    let mut run = builds();
    run["run"].as_array_mut().unwrap().push(json!(joins));
    let script = env.script(json!([run]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("built"), "{step}");
    assert!(!what(&step).contains("took it over"), "{step}");
    assert_eq!(events(&env, &id, "session_bound").len(), 1);
    assert_eq!(state(&env, &id), "checks");
    assert_words_given(&env, &id);
}

#[test]
fn never_two_runs_on_one_item() {
    let env = on();
    let (id, _) = env.new_item("Retry webhooks");
    let lease = env.repo.join(format!(".git/hallmark/leases/{id}.json"));
    let seen = env.repo.join(".git/seen-status");
    let mut run = builds();
    run["run"].as_array_mut().unwrap().insert(
        0,
        json!(format!("{{hall}} status {id} > \"{}\"", seen.display())),
    );
    let script = env.script(json!([run]));

    // Someone else holds the item.
    let ttl = jiff::SignedDuration::from_hours(1);
    let item = id.parse().unwrap();
    hallmark::lease::claim(&hall(&env), item, "builder", "other", ttl).unwrap();
    idle(&env, &pass(&env, &script));
    hallmark::lease::release(&hall(&env), item, "other").unwrap();

    // Its own run works under a lease, and gives it back.
    pass(&env, &script);
    let held = std::fs::read_to_string(&seen).unwrap();
    assert!(held.contains("Building"), "{held}");
    assert!(!lease.exists());
}

#[test]
fn the_run_gets_the_repos_skill_and_its_own_note_and_status() {
    let env = on();
    let skill = env.repo.join(".hallmark/skills/hallmark/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(
        &skill,
        "---\nname: hallmark\ndescription: rules\n---\nRun the code generator.\n",
    )
    .unwrap();
    let verify_skill = env.repo.join(".hallmark/skills/verify/SKILL.md");
    std::fs::create_dir_all(verify_skill.parent().unwrap()).unwrap();
    std::fs::write(
        &verify_skill,
        "---\nname: verify\ndescription: live\n---\nCurl /healthz before proposing.\n",
    )
    .unwrap();
    git(&env.repo, &["add", ".hallmark/skills"]);
    git(&env.repo, &["commit", "-qm", "skill"]);
    let (id, wt) = env.new_item("Retry webhooks");

    let out = env
        .cmd(&env.repo)
        .env("HALL_HEADLESS", "1")
        .env("HALL_ACTOR", "builder")
        .args(["hook", "session-start"])
        .write_stdin(json!({"session_id": "s1", "cwd": p(&wt)}).to_string())
        .output()
        .unwrap();
    let note = String::from_utf8(out.stdout).unwrap();
    assert!(note.contains("you are the Builder for"), "{note}");

    let item = id.parse().unwrap();
    let ttl = jiff::SignedDuration::from_hours(1);
    hallmark::lease::claim(&hall(&env), item, "builder", "other", ttl).unwrap();
    let status = env.hall(&env.repo, &["status", &id]).stdout;
    assert!(status.contains("Building"), "{status}");
    hallmark::lease::release(&hall(&env), item, "other").unwrap();

    pass(&env, &env.script(json!([builds()])));
    let call = &env.fake_calls()[0];
    let prompt = call["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("Run the code generator."), "{prompt}");
    assert!(
        prompt.contains("Curl /healthz before proposing."),
        "{prompt}"
    );
    let tools = call["allowed_tools"].to_string();
    assert!(tools.contains("Bash(hall spec:*)"), "{tools}");
    assert!(tools.contains("Bash(hall verify:*)"), "{tools}");
}

#[test]
fn no_run_starts_past_a_cap_or_a_pause() {
    assert!(hallmark::daemon::pause::is_model_worker("builder"));
    let env = on();
    let (id, _) = env.new_item("Retry webhooks");
    append(
        &env,
        &id,
        "builder",
        Body::Usage(Usage {
            source: "headless".into(),
            room: "build".into(),
            role: "builder".into(),
            model: "claude-sonnet-5".into(),
            input_tokens: 800_000,
            ..Default::default()
        }),
    );
    let script = env.script(json!([builds()]));
    let step = pass(&env, &script);
    assert!(what(&step).contains("budget"), "{step}");
    assert!(env.fake_calls().is_empty());
    assert_eq!(events(&env, &id, "held")[0]["kind"], "budget");
}

#[test]
fn fallback_chain_skips_limited_engines_then_restores_the_primary() {
    let env = on();
    set_config(
        &env,
        "engines.fallback",
        r#"["codex:first", "claude:other", "codex:second", "gemini:last"]"#,
    );
    let script = env.script(json!([
        {"role":"builder", "fail":"rate_limit"},
        {"role":"builder", "fail":"rate_limit"},
        builds(), builds(), builds(),
    ]));
    for n in 1..=3 {
        let (id, _) = env.new_item(&format!("Retry case {n}"));
        let step = pass(&env, &script);
        assert_eq!(state(&env, &id), "checks", "{step}");
        if n == 2 {
            // Simulate the reset without sleeping or changing the system clock.
            let file = hall(&env).root.join("engine-limits.json");
            let mut cache: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            cache["limits"]["claude"] = json!("2020-01-01T00:00:00Z");
            std::fs::write(file, cache.to_string()).unwrap();
        }
    }
    let calls = env.fake_calls();
    let models: Vec<_> = calls.iter().map(|c| c["model"].as_str().unwrap()).collect();
    assert_eq!(models, ["sonnet", "first", "last", "last", "sonnet"]);
    let log = std::fs::read_to_string(env.root.join("notify.log")).unwrap();
    assert!(log.contains("from codex:first to gemini:last"), "{log}");
    assert_eq!(log.lines().count(), 3, "{log}");
    assert!(log.contains("Primary restored:"), "{log}");
    assert!(log.contains("from gemini:last to claude:sonnet"), "{log}");
}

/// Codex's sandbox can't write the run's own caches, so each attempt gets
/// them, or not, by its own engine (ADR 0109).
#[test]
fn a_fallback_gets_the_caches_its_own_engine_can_use() {
    for (first, second, cached) in [
        ("antigravity", "codex", [true, false]),
        ("codex", "antigravity", [false, true]),
    ] {
        let env = on();
        set_config(&env, "sandbox.private_caches", "true");
        set_config(&env, "roles.build.engine", &format!("{first:?}"));
        set_config(&env, "roles.build.model", "\"primary\"");
        let fallback = format!("[\"{second}:other\"]");
        set_config(&env, "roles.build.fallback", &fallback);
        env.new_item("Retry webhooks");
        let script = env.script(json!([
            {"role": "builder", "fail": "rate_limit"},
            {"role": "builder", "fail": "rate_limit"},
        ]));
        pass(&env, &script);
        let calls = env.fake_calls();
        let engines: Vec<_> = calls.iter().map(|c| c["engine"].clone()).collect();
        assert_eq!(engines, [first, second]);
        for (call, cached) in calls.iter().zip(cached) {
            let vars = call["env"].as_array().unwrap();
            for name in ["npm_config_cache", "CARGO_HOME", "GOFLAGS"] {
                let has = vars.iter().any(|v| v[0] == name);
                assert_eq!(has, cached, "{first} then {second}: {name}");
            }
        }
    }
}

#[test]
fn exhausting_the_chain_pauses_until_the_earliest_reset() {
    let env = on();
    set_config(
        &env,
        "engines.fallback",
        r#"["codex:first", "gemini:last"]"#,
    );
    let (id, _) = env.new_item("Every provider limited");
    let script = env.script(json!([
        {"role":"builder","fail":"rate_limit"},
        {"role":"builder","fail":"rate_limit_short"},
        {"role":"builder","fail":"rate_limit_unknown"},
    ]));
    let step = pass(&env, &script);
    assert_eq!(step["progress"], "pause", "{step}");
    let file = hall(&env).root.join("engine-limits.json");
    let cache: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(step["until"], cache["limits"]["codex"], "{step}");
    assert_eq!(env.fake_calls().len(), 3);
    assert!(events(&env, &id, "held").is_empty());
    let log = std::fs::read_to_string(env.root.join("notify.log")).unwrap();
    assert!(log.contains("Engines exhausted:"), "{log}");
    assert!(log.contains(cache["limits"]["codex"].as_str().unwrap()));
    let unknown: jiff::Timestamp = cache["limits"]["gemini"].as_str().unwrap().parse().unwrap();
    let worker_now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
    assert!((1700..=1800).contains(&unknown.duration_since(worker_now).as_secs()));
    assert_eq!(pass(&env, &script)["progress"], "pause");
    assert_eq!(env.fake_calls().len(), 3);
    let resume = env.hall(&env.repo, &["daemon", "resume"]);
    assert_eq!(resume.code, 0, "{}", resume.stdout);
    let script = env.script(json!([{"role":"builder","fail":"rate_limit"},codex_build()]));
    let step = pass(&env, &script);
    assert_eq!(state(&env, &id), "checks", "{step}");
    assert_eq!(env.fake_calls().last().unwrap()["engine"], "codex");
    let log = std::fs::read_to_string(env.root.join("notify.log")).unwrap();
    assert!(log.contains("Engine available:"), "{log}");
}

#[cfg(unix)]
#[test]
fn codex_builder_proposes_without_access_to_shared_git_metadata() {
    use std::os::unix::fs::PermissionsExt;
    let env = on();
    set_config(&env, "roles.build.engine", r#""codex""#);
    let (id, _) = env.new_item("Linked Codex builder");
    let cli = env.root.join("codex-stub");
    let response = json!({"type":"item.completed","item":{"type":"agent_message","text":json!({"files":["built"], "complete":true,"tested":"Checked","summary":"feat: build","ask":false}).to_string()}});
    let body = format!(
        r#"#!/bin/sh
set -eu
[ "$1" = --version ] && exit 0
case " $* " in *" --sandbox workspace-write "*) ;; *) exit 1;; esac
case " $* " in *" --add-dir "*) exit 1;; esac
echo ok > built
printf '%s\n' '{}'
"#,
        response
    );
    std::fs::write(&cli, body).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
    let out = env
        .cmd(&env.repo)
        .env("HALL_CODEX", cli)
        .env("TEST_HALL", env!("CARGO_BIN_EXE_hall"))
        .env("HALL_WORKER_NOW", now.to_string())
        .env("HALL_PLUGIN_DIR", env.root.join("plugin"))
        .args(["daemon", "run", "--once", "--only", "builder"])
        .output()
        .unwrap();
    assert_eq!(
        state(&env, &id),
        "checks",
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn unavailable_model_notice_is_informational_even_when_desktop_fails() {
    for broken in [false, true] {
        let env = on();
        set_config(&env, "roles.build.fallback", r#"["claude:alternative"]"#);
        let (id, _) = env.new_item("Alternate model");
        let log = env.root.join("notify.log");
        if broken {
            std::fs::create_dir(&log).unwrap();
        }
        let script = env.script(json!([
            {"role":"builder","print":{"type":"result","is_error":true,"subtype":"error_during_execution","terminal_reason":"api_error","modelUsage":{},"result":"[claude-code:unrecognized_model] sonnet"}},
            builds(),
        ]));
        let step = pass(&env, &script);
        assert_eq!(state(&env, &id), "checks", "{step}");
        let notice = format!(
            "Model changed: {id} builder switched from claude:sonnet to claude:alternative (unavailable)"
        );
        let hud = env.hall(&env.repo, &["hud", "--lines", "150"]);
        assert!(hud.stdout.contains(&notice), "{}", hud.stdout);
        if broken {
            assert!(hud.stdout.contains("fallback notification failed"));
        } else {
            assert!(std::fs::read_to_string(log).unwrap().contains(&notice));
        }
    }
}

#[test]
fn primary_recovery_is_announced_once_after_all_engines_were_limited() {
    let env = on();
    set_config(&env, "engines.fallback", r#"["codex:first"]"#);
    let (id, _) = env.new_item("Primary recovery");
    let script = env.script(json!([
        {"role":"builder","fail":"rate_limit"},
        {"role":"builder","fail":"rate_limit"},builds(),builds()
    ]));
    assert_eq!(pass(&env, &script)["progress"], "pause");
    pass_at(&env, &script, 600);
    assert_eq!(state(&env, &id), "checks");
    env.new_item("Already recovered");
    pass_at(&env, &script, 601);
    let log = std::fs::read_to_string(env.root.join("notify.log")).unwrap();
    assert_eq!(log.matches("Engine available:").count(), 1, "{log}");
    assert!(log.contains("resumed on claude:sonnet"), "{log}");
}

#[test]
fn unknown_rate_limit_cooldown_uses_worker_clock() {
    let env = on();
    set_config(&env, "engines.fallback", r#"["codex:first"]"#);
    let (_id, _) = env.new_item("Shifted worker clock");
    let script = env.script(json!([
        {"role":"builder","fail":"rate_limit_unknown"},
        {"role":"builder","fail":"rate_limit_unknown"},
    ]));
    let step = pass_at(&env, &script, 600);
    assert_eq!(step["progress"], "pause", "{step}");
    assert_eq!(env.fake_calls().len(), 2);
    let file = hall(&env).root.join("engine-limits.json");
    let cache: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let until: jiff::Timestamp = cache["limits"]["claude"].as_str().unwrap().parse().unwrap();
    let shifted = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(600);
    assert!((1700..=1800).contains(&until.duration_since(shifted).as_secs()));
    // One minute later on the worker clock, cached limits must still hold.
    assert_eq!(pass_at(&env, &script, 601)["progress"], "pause");
    assert_eq!(env.fake_calls().len(), 2);
}

#[test]
fn mediated_builder_honors_confirmation_and_rejects_changed_inputs() {
    for case in [
        "ask",
        "incomplete",
        "staged",
        "head",
        "branch",
        "lease",
        "attended",
        "gitdir",
    ] {
        let env = on();
        set_config(&env, "roles.build.engine", r#""codex""#);
        let (id, wt) = env.new_item("Guard submission");
        let before = git(&wt, &["rev-parse", "HEAD"]);
        let mut build = codex_build();
        match case {
            "ask" => build["structured"]["ask"] = json!(true),
            "incomplete" => {
                build["structured"]["complete"] = json!(false);
                build["structured"]["summary"] = json!(format!("Blocked\n  {}", "é".repeat(300)));
            }
            "staged" => build["run"] = json!(["git add built"]),
            "head" => build["run"] = json!(["git commit --allow-empty -qm other"]),
            "branch" => build["run"] = json!(["git switch -c unrelated"]),
            "lease" => {
                // A lease that can no longer be verified must stop submission.
                let file = hall(&env).leases_dir().join(format!("{id}.json"));
                build["run"] = json!([format!("git --version > \"{}\"", file.display())]);
            }
            "attended" => {
                // A session binding mid-run must stop unattended Builder submission.
                let events_path = hall(&env).item_events(id.parse().unwrap());
                let mut text = std::fs::read_to_string(&events_path).unwrap();
                let ev = hallmark::event::Event::new(
                    "agent",
                    Some(id.parse().unwrap()),
                    Body::SessionBound {},
                );
                text.push_str(&serde_json::to_string(&ev).unwrap());
                text.push('\n');
                build["files"][events_path.to_string_lossy().as_ref()] = json!(text);
            }
            "gitdir" => {
                // Redirecting the linked worktree's `.git` file to a fake gitdir
                // inside the worktree must be rejected even if commondir matches.
                let branch = git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]);
                let common = env.repo.join(".git");
                build["files"][".evil-git/commondir"] = json!(format!("{}\n", common.display()));
                build["files"][".evil-git/HEAD"] = json!(format!("ref: refs/heads/{branch}\n"));
                build["files"][".git"] = json!("gitdir: .evil-git\n");
            }
            _ => unreachable!(),
        }
        let step = pass(&env, &env.script(json!([build])));
        if case == "incomplete" {
            let failed = events(&env, &id, "run_failed");
            let reason = failed[0]["reason"].as_str().unwrap();
            let summary = reason.split_once("did not finish the change: ").unwrap().1;
            assert_eq!(summary, format!("Blocked {}…", "é".repeat(231)));
        }
        if case == "ask" {
            assert_eq!(state(&env, &id), "awaiting_you", "{step}");
            assert_eq!(events(&env, &id, "proposed_ready").len(), 1);
            continue;
        }
        assert!(
            events(&env, &id, "proposed_ready").is_empty(),
            "{case}: {step}"
        );
        assert!(events(&env, &id, "commit").is_empty(), "{case}: {step}");
        if case == "head" {
            assert_eq!(git(&wt, &["log", "-1", "--format=%s"]), "other");
        } else {
            assert_eq!(git(&wt, &["rev-parse", "HEAD"]), before, "{case}: {step}");
        }
        if case == "staged" {
            assert_eq!(git(&wt, &["diff", "--cached", "--name-only"]), "built");
        }
    }
}

#[cfg(unix)]
#[test]
fn mediated_commit_ignores_worktree_hooks_and_rolls_back_staging_on_failure() {
    use std::os::unix::fs::PermissionsExt;
    let env = on();
    set_config(&env, "roles.build.engine", r#""codex""#);
    let (id, wt) = env.new_item("Safe commit");
    git(&wt, &["config", "core.hooksPath", ".husky"]);
    git(&wt, &["config", "commit.gpgSign", "true"]);
    git(
        &wt,
        &[
            "config",
            "gpg.program",
            "does-not-exist-test-signing-program",
        ],
    );
    std::fs::create_dir(wt.join(".husky")).unwrap();
    let hook = wt.join(".husky/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\ntouch hook-ran\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &wt,
        &["-c", "core.hooksPath=/dev/null", "add", ".husky/pre-commit"],
    );
    git(
        &wt,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    let build = codex_build();
    let script = env.script(json!([build, build]));
    pass(&env, &script);
    assert!(wt.join("built").exists());
    assert_eq!(git(&wt, &["diff", "--cached", "--name-only"]), "");
    assert!(!wt.join("hook-ran").exists());
    git(&wt, &["config", "commit.gpgSign", "false"]);
    let step = pass(&env, &script);
    assert_eq!(state(&env, &id), "checks", "{step}");
    assert!(!wt.join("hook-ran").exists());
    let commits = events(&env, &id, "commit");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["actor"], "builder");
}

#[cfg(unix)]
#[test]
fn antigravity_builder_proposes_without_access_to_shared_git_metadata() {
    use std::os::unix::fs::PermissionsExt;
    let env = on();
    set_config(&env, "roles.build.engine", r#""antigravity""#);
    let (id, _) = env.new_item("Linked Antigravity builder");
    let cli = env.root.join("agy-stub");
    let settings_file = env.root.join("agy-settings.json");
    let report = json!({
        "files": ["built"],
        "complete": true,
        "tested": "Checked",
        "summary": "feat: build",
        "ask": false
    });
    let response = json!({
        "event": "result",
        "result": {
            "conversation_id": "conv-build",
            "status": "SUCCESS",
            "response": report.to_string(),
            "structured_output": report,
            "num_turns": 1,
            "usage": {"input_tokens": 100, "output_tokens": 20, "thinking_tokens": 0, "cache_read_tokens": 0}
        }
    });
    let body = format!(
        r#"#!/bin/sh
set -eu
[ "${{1:-}}" = --version ] && exit 0
case " $* " in *" --sandbox "*) ;; *) exit 1;; esac
case " $* " in *" --mode auto "*) ;; *) exit 1;; esac
case " $* " in *" --json-schema "*) ;; *) exit 1;; esac
case " $* " in *" --add-dir "*) exit 1;; esac
while [ "$#" -gt 0 ]; do
  if [ "$1" = --settings ]; then printf '%s' "$2" > '{}'; break; fi
  shift
done
echo ok > built
printf '%s\n' '{}'
"#,
        settings_file.display(),
        response
    );
    std::fs::write(&cli, body).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
    let out = env
        .cmd(&env.repo)
        .env("HALL_ANTIGRAVITY", cli)
        .env("HALL_AGY_SANDBOX", "works")
        .env("TEST_HALL", env!("CARGO_BIN_EXE_hall"))
        .env("HALL_WORKER_NOW", now.to_string())
        .env("HALL_PLUGIN_DIR", env.root.join("plugin"))
        .args(["daemon", "run", "--once", "--only", "builder"])
        .output()
        .unwrap();
    assert_eq!(
        state(&env, &id),
        "checks",
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let commits = events(&env, &id, "commit");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["actor"], "builder");
    let raw_settings = std::fs::read_to_string(&settings_file).unwrap();
    let settings: Value = serde_json::from_str(&raw_settings).unwrap();
    let allow: Vec<&str> = settings["permissions"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(allow.contains(&"command(git status)"), "{allow:?}");
    assert!(allow.contains(&"command(git diff *)"), "{allow:?}");
    let deny = settings["permissions"]["deny"].as_array().unwrap();
    assert!(
        deny.iter()
            .any(|rule| rule.as_str().unwrap().ends_with("/.ssh/*)")),
        "{deny:?}"
    );
    for forbidden in [
        "command(git add",
        "command(git commit",
        "command(hall fixed",
        "command(hall propose-ready",
    ] {
        assert!(deny.contains(&json!(format!("{forbidden} *)"))), "{deny:?}");
        assert!(
            !allow.iter().any(|rule| rule.starts_with(forbidden)),
            "{forbidden} unexpectedly allowed in {allow:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_builder_agy_refuses_without_a_sandbox_is_built_by_codex() {
    use std::os::unix::fs::PermissionsExt;
    let env = on();
    set_config(&env, "roles.build.engine", r#""antigravity""#);
    set_config(&env, "roles.build.fallback", r#"["codex:gpt-5"]"#);
    let (id, _) = env.new_item("No agy sandbox");
    let stub = |name: &str, body: String| {
        let path = env.root.join(name);
        let mut script = String::from("#!/bin/sh\n[ \"$1\" = --version ] && exit 0\n");
        script.push_str(&body);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let started = env.root.join("agy-started");
    let agy = stub(
        "agy-stub",
        format!("echo ran > '{}'\nexit 1\n", started.display()),
    );
    let report = json!({"files":["built"], "complete":true,"tested":"Checked","summary":"feat: build","ask":false});
    let response =
        json!({"type":"item.completed","item":{"type":"agent_message","text":report.to_string()}});
    let codex = stub(
        "codex-stub",
        format!("echo ok > built\nprintf '%s\\n' '{response}'\n"),
    );
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
    let out = env
        .cmd(&env.repo)
        .env("HALL_ANTIGRAVITY", agy)
        .env("HALL_CODEX", codex)
        .env("HALL_AGY_SANDBOX", "broken")
        .env("HALL_WORKER_NOW", now.to_string())
        .env("HALL_PLUGIN_DIR", env.root.join("plugin"))
        .args(["daemon", "run", "--once", "--only", "builder"])
        .output()
        .unwrap();
    assert_eq!(
        state(&env, &id),
        "checks",
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(!started.exists(), "agy ran without a sandbox");
}
