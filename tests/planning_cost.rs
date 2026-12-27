//! An item's share of what planning it cost (ADR 0076). Every model run is
//! the fake runner.

mod common;

use common::Env;
use serde_json::{Value, json};

fn pm(cost: f64) -> Value {
    json!({"role": "pm", "cost_usd": cost, "structured": {"title": "Retry", "criteria": ["It retries"],
        "priority": "next", "duplicate_of": "", "reason": "normal"}})
}

fn lead(decision: &str, target: &str, cost: f64) -> Value {
    json!({"role": "intake", "cost_usd": cost, "structured": {"decision": decision, "target": target,
        "parallel": false, "parts": [], "paths": ["src/a.rs"], "estimate_lines": 30, "reason": "it fits"}})
}

fn planning(env: &Env, id: &str) -> Value {
    let r = env.hall(&env.repo, &["status", id]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json["planning_usd"].clone()
}

fn close(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|v| (v - want).abs() < 1e-9)
}

#[test]
fn a_new_item_and_added_scope_carry_what_planning_them_cost() {
    let env = Env::initialized();
    let script = env.script(json!([pm(0.01), lead("new", "", 0.03)]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Retry webhooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(close(&r.json["planning_usd"], 0.04), "{}", r.stdout);

    let script = env.script(json!([pm(0.02), lead("merge", "H-0001", 0.04)]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Cap them"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(close(&planning(&env, "H-0001"), 0.10));

    // It is in no row and no total of the item: the runs themselves are
    // booked to the repo, once.
    let u = env.hall(&env.repo, &["usage", "--item", "H-0001"]).json;
    assert!(close(&u["planning_usd"], 0.10), "{u}");
    assert_eq!(u["total"]["cost_usd"], 0.0);
    let all = env.hall(&env.repo, &["usage"]).json;
    assert!(all.get("planning_usd").is_none(), "{all}");
    assert!(close(&all["total"]["cost_usd"], 0.10), "{all}");
}

#[test]
fn a_plan_books_an_equal_share_to_each_decision() {
    let env = Env::initialized();
    let story = |t: &str| {
        json!({"title": t, "criteria": ["It works"], "priority": "next", "duplicate_of": "",
            "reason": "normal"})
    };
    let step = |n: u32| {
        json!({"stories": [n], "decision": "new", "target": "", "after": [], "paths": ["a.rs"],
            "estimate_lines": 30, "approach": "", "reason": "alone"})
    };
    let script = env.script(json!([
        {"role": "pm", "cost_usd": 0.02, "structured": {"stories": [story("A"), story("B")]}},
        {"role": "intake", "cost_usd": 0.06, "structured": {"decisions": [step(1), step(2)]}},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["plan", "Do A", "Do B"]);
    assert!(close(&r.json["plan"]["cost_usd"], 0.08), "{}", r.stdout);
    env.hall(&env.repo, &["plan", "apply", "P-1"]);
    env.hall(&env.repo, &["plan", "apply", "P-1"]);
    assert!(close(&planning(&env, "H-0001"), 0.04));
    assert!(close(&planning(&env, "H-0002"), 0.04));
}

#[test]
fn an_item_no_model_planned_shows_no_cost() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["new", "--title", "By hand"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(planning(&env, "H-0001"), Value::Null);
    assert!(!status_text(&env).contains("planning"));
    assert!(!usage_text(&env, None).contains("Planning"));
}

fn status_text(env: &Env) -> String {
    hallmark::commands::status::status(&env.repo, Some("H-0001"), false, false, false)
        .unwrap()
        .text
}

fn usage_text(env: &Env, since: Option<&str>) -> String {
    let args = hallmark::cli::UsageArgs {
        by: hallmark::index::UsageBy::Role,
        since: since.map(String::from),
        item: Some("H-0001".into()),
    };
    hallmark::commands::status::usage(&env.repo, args)
        .unwrap()
        .text
}

#[test]
fn the_text_replies_say_what_planning_cost() {
    let env = Env::initialized();
    let script = env.script(json!([pm(0.01), lead("new", "", 0.03)]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Retry webhooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let text = status_text(&env);
    assert!(text.contains("\n  planning  $0.04\n"), "{text}");
    let line = "\nPlanning it cost $0.04 more, booked to the Front Desk.\n";
    let text = usage_text(&env, None);
    assert!(text.contains(line), "{text}");
    let text = usage_text(&env, Some("1h"));
    assert!(text.contains(line), "{text}");

    // Booked before the window, it is left out.
    hallmark::daemon::nap(std::time::Duration::from_millis(1100));
    let text = usage_text(&env, Some("1s"));
    assert!(!text.contains("Planning"), "{text}");
}

#[test]
fn the_product_managers_cost_is_booked_when_the_lead_may_not_run() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["budget", "--set", "intake.daily=1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let script = env.script(json!([pm(0.01)]));
    let r = env.hall_fake(&env.repo, &script, &["new", "Retry webhooks"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), 1);
    assert!(close(&r.json["planning_usd"], 0.01), "{}", r.stdout);
}

/// D1 is clear; D2 and D3 wait for one answer each. $0.09 in all.
fn held_plan(env: &Env) {
    let story = |t: &str, question: &str| {
        json!({"title": t, "criteria": ["It works"], "priority": "next", "duplicate_of": "",
            "reason": "normal", "question": question, "options": [], "default": ""})
    };
    let step = |n: u32| {
        json!({"stories": [n], "decision": "new", "target": "", "after": [], "paths": ["a.rs"],
            "estimate_lines": 30, "approach": "", "reason": "alone"})
    };
    let script = env.script(json!([
        {"role": "pm", "cost_usd": 0.03, "structured": {"stories":
            [story("A", ""), story("B", "Which?"), story("C", "How?")]}},
        {"role": "intake", "cost_usd": 0.06, "structured":
            {"decisions": [step(1), step(2), step(3)]}},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["plan", "Do A", "Do B", "Do C"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let r = env.hall(&env.repo, &["plan", "apply", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    for q in ["Q-1", "Q-2"] {
        let r = env.hall(&env.repo, &["answer", q, "This"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
    }
}

/// Plans B and C again, as one decision.
fn grouped_again(cost: f64) -> Value {
    let story = |t: &str| {
        json!({"title": t, "criteria": ["It works"], "priority": "next", "duplicate_of": "",
            "reason": "normal", "question": "", "options": [], "default": ""})
    };
    json!([
        {"role": "pm", "cost_usd": cost / 2.0, "structured": {"stories": [story("B"), story("C")]}},
        {"role": "intake", "cost_usd": cost / 2.0, "structured": {"decisions": [
            {"stories": [1, 2], "decision": "new", "target": "", "after": [], "paths": ["b.rs"],
                "estimate_lines": 30, "approach": "", "reason": "together"}]}},
    ])
}

#[test]
fn shares_add_up_when_a_partly_applied_plan_is_planned_again() {
    let env = Env::initialized();
    held_plan(&env);
    assert!(close(&planning(&env, "H-0001"), 0.03));

    // A try that fails after the Product Manager ran costs too.
    let story = json!({"title": "B", "criteria": [], "priority": "next", "duplicate_of": "",
        "reason": "normal", "question": "", "options": [], "default": ""});
    let script = env.script(json!([
        {"role": "pm", "cost_usd": 0.04, "structured": {"stories": [story, story]}},
        {"role": "intake", "fail": "error"},
    ]));
    let r = env.hall_fake(&env.repo, &script, &["plan", "again", "P-1"]);
    assert_ne!(r.code, 0, "{}", r.stdout);
    let p = env.hall(&env.repo, &["plan", "P-1"]).json;
    let spent = p["plan"]["cost_usd"].as_f64().unwrap();
    assert!(spent >= 0.13 - 1e-9, "{p}");

    let script = env.script(grouped_again(0.02));
    let r = env.hall_fake(&env.repo, &script, &["plan", "again", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let total = r.json["plan"]["cost_usd"].as_f64().unwrap();
    assert!((total - spent - 0.02).abs() < 1e-9, "{}", r.stdout);
    let r = env.hall(&env.repo, &["plan", "apply", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(close(&planning(&env, "H-0001"), 0.03));
    assert!(close(&planning(&env, "H-0002"), total - 0.03));
}
