//! The Builder (ADR 0084): develops an item no session works on, with the
//! fake runner. No test spends model usage.

use crate::c_support::*;
use crate::common::{Env, assert_confined, git, p};
use hallmark::event::{Body, Usage};
use serde_json::{Value, json};
use std::path::Path;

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
    let step = pass(&env, &script);
    assert!(what(&step).contains("built"), "{step}");
    let prompt = env.fake_calls()[2]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("the registry is allowed now"), "{prompt}");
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
