//! Slices (ADR 0068): a story too large for one review is planned as ordered
//! smaller items. Every model run is the fake runner.

mod common;

use common::{Env, Reply};
use serde_json::{Value, json};

fn planned(lines: u32) -> Vec<Value> {
    let story = |title: &str, criteria: Value| {
        json!({"title": title, "criteria": criteria, "priority": "now",
            "duplicate_of": "", "reason": "wanted"})
    };
    let step = |story: u32, after: Value, lines: u32| {
        json!({"stories": [story], "decision": "new", "target": "", "after": after,
            "paths": ["src/"], "estimate_lines": lines, "approach": "", "reason": "it fits"})
    };
    vec![
        json!({"role": "pm", "structured": {"stories": [
            story("Export orders", json!(["Orders export as CSV", "Orders export as PDF"])),
            story("Email the export", json!(["The export is emailed"])),
        ]}}),
        json!({"role": "intake", "structured": {"decisions": [
            step(1, json!([]), lines),
            step(2, json!(["D1"]), 80),
        ]}}),
    ]
}

fn slice(title: &str, covers: &[u32], lines: u32) -> Value {
    json!({"title": title, "criteria": [format!("{title} works")], "covers": covers,
        "paths": ["src/export.rs"], "estimate_lines": lines, "approach": "Reuse the table"})
}

fn sliced(slices: &[Value]) -> Value {
    json!({"role": "intake", "structured": {"decisions": [{"decision": 1, "slices": slices}]}})
}

fn plan(env: &Env, steps: &[Value]) -> Reply {
    let script = env.script(json!(steps));
    let r = env.hall_fake(&env.repo, &script, &["plan", "Export orders", "Email it"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r
}

#[test]
fn a_story_over_the_limit_becomes_ordered_items_under_it() {
    let env = Env::initialized();
    let mut steps = planned(700);
    steps.extend([sliced(&[
        slice("Export CSV", &[1], 380),
        slice("Export PDF", &[2], 320),
    ])]);
    let r = plan(&env, &steps);
    let p = &r.json["plan"];
    assert_eq!(p.get("changed"), None, "{}", r.stdout);
    let after: Vec<&Value> = p["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| &d["after"])
        .collect();
    // The email waits for the last slice.
    assert_eq!(json!(after), json!([[], ["D1"], ["D2"]]));
    assert_eq!(p["decisions"][1]["slice"]["of"], 2);

    // Only what is too large is in the prompt, with its criteria numbered.
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 3);
    let prompt = calls[2]["prompt"].as_str().unwrap();
    for want in [
        "<decision n=\"1\">",
        "criterion 2: Orders export as PDF",
        "at most 400",
    ] {
        assert!(prompt.contains(want), "{prompt}");
    }
    assert!(!prompt.contains("The export is emailed"), "{prompt}");

    let r = env.hall(&env.repo, &["plan", "apply", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let created = &env.journal("H-0002")[0];
    assert_eq!(created["title"], "Export PDF");
    assert_eq!(created["criteria"], json!(["Export PDF works"]));
    assert_eq!(created["backlog"]["after"], json!(["H-0001"]));
    assert_eq!(created["backlog"]["estimate_lines"], 320);
    assert_eq!(created["backlog"]["priority"], "now");
    let request = created["request"].as_str().unwrap();
    assert!(request.starts_with("Export orders\n"), "{request}");
    assert!(request.contains("slice 2 of 2"), "{request}");
    assert_eq!(
        env.journal("H-0003")[0]["backlog"]["after"],
        json!(["H-0002"])
    );
}

#[test]
fn a_story_that_fits_costs_no_slicing_run() {
    let env = Env::initialized();
    plan(&env, &planned(400));
    assert_eq!(env.fake_calls().len(), 2);
}

#[test]
fn a_story_that_cannot_be_sliced_stays_whole_and_says_why() {
    for (answer, why) in [
        // The PDF is in no slice.
        (
            sliced(&[slice("CSV", &[1], 300), slice("More CSV", &[1], 300)]),
            "no slice covers its criterion 2",
        ),
        (json!({"role": "intake", "fail": "error"}), "run failed"),
    ] {
        let env = Env::initialized();
        let mut steps = planned(700);
        steps.extend([answer]);
        let r = plan(&env, &steps);
        let p = &r.json["plan"];
        assert_eq!(p["decisions"].as_array().unwrap().len(), 2, "{}", r.stdout);
        let changed = p["changed"][0].as_str().unwrap();
        assert!(changed.starts_with("D1 stays one item"), "{changed}");
        assert!(changed.contains(why), "{changed}");
    }
}
