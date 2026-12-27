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
}
