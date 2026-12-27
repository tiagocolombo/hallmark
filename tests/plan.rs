//! `hall plan` (ADR 0068): a list of requests planned together, recorded and
//! shown. Every model run is the fake runner.

mod common;

use common::{Env, Reply};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

fn story(title: &str, criteria: &[&str]) -> Value {
    json!({
        "title": title, "criteria": criteria, "priority": "next",
        "duplicate_of": "", "reason": "normal work"
    })
}

fn pm(stories: &[Value]) -> Value {
    json!({"role": "pm", "structured": {"stories": stories}})
}

fn lead(decisions: Value) -> Value {
    json!({"role": "intake", "structured": {"decisions": decisions}})
}

fn step(stories: &[u32], decision: &str, target: &str, after: &[&str]) -> Value {
    json!({
        "stories": stories, "decision": decision, "target": target, "after": after,
        "paths": ["src/retry.rs"], "estimate_lines": 40, "approach": "Reuse the queue", "reason": "it fits"
    })
}

fn three() -> Value {
    json!([
        pm(&[
            story("Retry webhooks", &["A failed delivery is retried"]),
            story("Show retries", &["The page lists the retries"]),
            story("Cap retries", &["A retry stops after 6 attempts"]),
        ]),
        lead(json!([
            step(&[1, 3], "new", "", &[]),
            step(&[2], "new", "", &["D1"]),
        ])),
    ])
}

const THREE: [&str; 4] = ["plan", "Retry webhooks", "Show the retries", "Stop at 6"];

fn made(env: &Env) -> Reply {
    let r = env.hall_fake(&env.repo, &env.script(three()), &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r
}

fn nothing_created(env: &Env) {
    let s = env.hall(&env.repo, &["status", "--all"]);
    assert_eq!(s.json["items"], json!([]));
}

#[test]
fn a_list_becomes_one_recorded_plan_and_no_items() {
    let env = Env::initialized();
    let r = made(&env);
    assert_json_snapshot!("plan_made", r.json, { ".plan.created_at" => "[time]" });
    nothing_created(&env);

    // One run each: the Product Manager over every request, then the Lead
    // over every story.
    let calls = env.fake_calls();
    let roles: Vec<&str> = calls.iter().map(|c| c["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["pm", "intake"]);
    let prompt = |i: usize| calls[i]["prompt"].as_str().unwrap();
    for want in ["<request n=\"3\">\nStop at 6", "You plan for the project"] {
        assert!(prompt(0).contains(want), "{}", prompt(0));
    }
    for want in [
        "<story n=\"2\">\nrequest: Show the retries\ntitle: Show retries",
        "criterion: A retry stops after 6 attempts",
        "You plan for the project",
        "under 400 lines",
    ] {
        assert!(prompt(1).contains(want), "{}", prompt(1));
    }

    // The journal has both events, and the runs are kept beside it.
    let dir = env.repo.join(".git/hallmark/plans/P-0001");
    let text = std::fs::read_to_string(dir.join("events.jsonl")).unwrap();
    let kinds: Vec<String> = text
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            v["event"].as_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(kinds, ["stories", "planned"]);
    assert_eq!(std::fs::read_dir(dir.join("runs")).unwrap().count(), 2);
}

#[test]
fn a_plan_is_shown_again_and_listed() {
    let env = Env::initialized();
    let none = env.hall(&env.repo, &["plan", "--open"]);
    assert_eq!(none.json["plans"], json!([]));
    let first = made(&env);
    let second = env.hall_fake(
        &env.repo,
        &env.script(json!([
            pm(&[story("Export", &["CSV"])]),
            lead(json!([step(&[1], "new", "", &[])])),
        ])),
        &["plan", "Export orders"],
    );
    assert_eq!(second.json["plan"]["id"], "P-0002", "{}", second.stdout);

    let shown = env.hall(&env.repo, &["plan", "P-1"]);
    assert_eq!(shown.code, 0, "{}", shown.stdout);
    assert_eq!(shown.json["created"], false);
    assert_eq!(shown.json["plan"], first.json["plan"]);

    let open = env.hall(&env.repo, &["plan", "--open"]);
    let ids: Vec<&str> = open.json["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["P-0001", "P-0002"]);

    let r = env.hall(&env.repo, &["plan", "P-9"]);
    assert_eq!(r.code, 3, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "PLAN_NOT_FOUND");
}

#[test]
fn a_file_has_one_request_per_paragraph() {
    let env = Env::initialized();
    let f = env.root.join("list.md");
    std::fs::write(
        &f,
        "Retry webhooks\nwith backoff\n\nShow the retries\n\n\nStop at 6\n",
    )
    .unwrap();
    let r = env.hall_fake(
        &env.repo,
        &env.script(three()),
        &["plan", "--file", f.to_str().unwrap()],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let requests: Vec<&str> = r.json["plan"]["stories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["request"].as_str().unwrap())
        .collect();
    assert_eq!(
        requests,
        [
            "Retry webhooks\nwith backoff",
            "Show the retries",
            "Stop at 6"
        ]
    );
}

#[test]
fn a_decision_that_breaks_a_rule_is_replaced_and_the_reply_says_why() {
    let env = Env::initialized();
    let r = env.hall_fake(
        &env.repo,
        &env.script(json!([
            pm(&[story("One", &["a"]), story("Two", &["b"])]),
            lead(json!([step(&[1, 2], "merge", "H-0042", &[])])),
        ])),
        &["plan", "One", "Two"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let d = r.json["plan"]["decisions"].as_array().unwrap();
    assert_eq!(d.len(), 2, "{}", r.stdout);
    assert!(d.iter().all(|d| d["decision"] == "new"));
    let changed = r.json["plan"]["changed"][0].as_str().unwrap();
    assert!(changed.contains("H-0042 is not open"), "{changed}");
}

#[test]
fn a_run_that_fails_or_is_blocked_records_nothing() {
    let env = Env::initialized();
    let ok = pm(&[story("One", &["a"])]);
    for (script, code, exit) in [
        // The Product Manager fails, then the Lead, then a story is missing.
        (json!([{"role": "pm", "fail": "timeout"}]), "RUN_FAILED", 1),
        (
            json!([ok, {"role": "intake", "fail": "timeout"}]),
            "RUN_FAILED",
            1,
        ),
        (json!([pm(&[])]), "RUN_FAILED", 1),
    ] {
        let r = env.hall_fake(&env.repo, &env.script(script), &["plan", "One"]);
        assert_eq!(r.code, exit, "{}", r.stdout);
        assert_eq!(r.json["error"]["code"], code);
        assert!(!r.json["error"]["next"].as_array().unwrap().is_empty());
    }
    // A cap that is already used up stops it before any run.
    let set = env.hall(&env.repo, &["budget", "--set", "intake.daily=1"]);
    assert_eq!(set.code, 0, "{}", set.stdout);
    let before = env.fake_calls().len();
    let r = env.hall_fake(&env.repo, &env.script(three()), &THREE);
    assert_eq!(r.code, 4, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "BUDGET_EXCEEDED");
    assert!(env.fake_calls().len() <= before);

    assert_eq!(
        env.hall(&env.repo, &["plan", "--open"]).json["plans"],
        json!([])
    );
    nothing_created(&env);
}

#[test]
fn a_plan_needs_requests_and_only_one_source() {
    let env = Env::initialized();
    let many: Vec<String> = (0..31).map(|i| format!("Request {i}")).collect();
    let mut long = vec!["plan"];
    long.extend(many.iter().map(String::as_str));
    for args in [
        &["plan"][..],
        &["plan", "  "],
        &["plan", "--file", "nope.md"],
        &["plan", "One", "--open"],
        &["plan", "One", "--file", "x"],
        &long,
    ] {
        let r = env.hall(&env.repo, args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.stdout);
        assert_eq!(r.json["error"]["code"], "USAGE");
    }
}
