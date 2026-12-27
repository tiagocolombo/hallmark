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

    // Each run keeps its transcript, though the Lead ran twice.
    let runs = env.repo.join(".git/hallmark/plans/P-0001/runs");
    assert_eq!(std::fs::read_dir(runs).unwrap().count(), 3);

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
fn a_planner_extension_reaches_the_slicing_run() {
    let env = Env::initialized();
    let r = env.hall(
        &env.repo,
        &["extensions", "enable", "mattpocock", "--role", "planner"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let mut steps = planned(700);
    steps.push(sliced(&[
        slice("Export CSV", &[1], 380),
        slice("Export PDF", &[2], 320),
    ]));
    plan(&env, &steps);
    let prompt = env.fake_calls()[2]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("name=\"to-tickets\""), "{prompt}");
    assert!(prompt.contains("Use its vertical slices"), "{prompt}");
    assert!(!prompt.contains("means one item"), "{prompt}");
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
        (
            json!({"role": "intake", "fail": "timeout"}),
            "hall budget --set intake.timeout=",
        ),
        (
            json!({"role": "intake", "fail": "budget"}),
            "hall budget --set intake.max_usd=",
        ),
        (
            json!({"role": "intake", "fail": "rate_limit"}),
            "run failed",
        ),
    ] {
        let env = Env::initialized();
        let mut steps = planned(700);
        steps.extend([answer]);
        let r = plan(&env, &steps);
        let p = &r.json["plan"];
        assert_eq!(p["decisions"].as_array().unwrap().len(), 2, "{}", r.stdout);
        let changed = p["changed"][0].as_str().unwrap();
        assert!(
            changed.starts_with("\"Export orders\" stays one item"),
            "{changed}"
        );
        assert!(changed.contains(why), "{changed}");
        // The plan was made: nothing tells the person to make it again.
        for wrong in ["no plan was made", "run `hall plan"] {
            assert!(!r.stdout.contains(wrong), "{}", r.stdout);
        }
    }
}

#[test]
fn a_refused_merge_keeps_its_estimate_and_is_sliced() {
    let env = Env::initialized();
    let mut steps = planned(700);
    let merge = &mut steps[1]["structured"]["decisions"][0];
    merge["decision"] = json!("merge");
    merge["target"] = json!("H-0042");
    steps.push(sliced(&[
        slice("Export CSV", &[1], 380),
        slice("Export PDF", &[2], 320),
    ]));
    let r = plan(&env, &steps);
    let p = &r.json["plan"];
    assert!(p["changed"][0].as_str().unwrap().contains("H-0042"));
    assert_eq!(p["decisions"][1]["slice"]["of"], 2, "{}", r.stdout);
    for d in &p["decisions"].as_array().unwrap()[..2] {
        let reason = d["reason"].as_str().unwrap();
        assert!(reason.contains("H-0042"), "{reason}");
        assert!(!reason.contains("one new item"), "{reason}");
    }
}

#[test]
fn a_wildcard_security_glob_refuses_only_a_slice_that_mixes() {
    let env = Env::initialized();
    let config = env.repo.join(".hallmark.toml");
    let was = std::fs::read_to_string(&config).unwrap();
    let set = format!("security_review = [\"**/auth/**\"]\n{was}");
    std::fs::write(&config, set).unwrap();
    let on = |title: &str, covers: &[u32], paths: Value| {
        let mut s = slice(title, covers, 300);
        s["paths"] = paths;
        s
    };

    let mut steps = planned(700);
    steps.push(sliced(&[
        on("Export CSV", &[1], json!(["src/export.rs"])),
        on("Export PDF", &[2], json!(["web/export.js"])),
    ]));
    let r = plan(&env, &steps);
    assert_eq!(r.json["plan"].get("changed"), None, "{}", r.stdout);
    assert_eq!(r.json["plan"]["decisions"][1]["slice"]["of"], 2);

    let mut steps = planned(700);
    steps.push(sliced(&[
        on(
            "Export CSV",
            &[1],
            json!(["src/auth/login.rs", "web/form.js"]),
        ),
        on("Export PDF", &[2], json!(["web/export.js"])),
    ]));
    let r = plan(&env, &steps);
    let changed = r.json["plan"]["changed"][0].as_str().unwrap();
    assert!(changed.contains("slice 1 would mix"), "{}", r.stdout);
}

#[test]
fn an_answered_story_over_the_limit_is_sliced_when_planned_again() {
    let env = Env::initialized();
    let mut steps = planned(700);
    let held = &mut steps[0]["structured"]["stories"][0];
    held["question"] = json!("Which formats?");
    held["options"] = json!(["CSV", "Both"]);
    held["default"] = json!("Both");
    // Not sliced while it waits.
    let r = plan(&env, &steps);
    assert_eq!(env.fake_calls().len(), 2, "{}", r.stdout);
    let r = env.hall(&env.repo, &["answer", "Q-1", "Both"]);
    assert_eq!(r.code, 0, "{}", r.stdout);

    let mut again = planned(900);
    let stories = again[0]["structured"]["stories"].as_array_mut().unwrap();
    stories.truncate(1);
    let decisions = again[1]["structured"]["decisions"].as_array_mut().unwrap();
    decisions.truncate(1);
    again.push(sliced(&[
        slice("Export CSV", &[1], 380),
        slice("Export PDF", &[2], 320),
    ]));
    let script = env.script(json!(again));
    let r = env.hall_fake(&env.repo, &script, &["plan", "again", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let got: Vec<Value> = r.json["plan"]["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| json!([d["n"], d["slice"]["title"], d["after"]]))
        .collect();
    // The email, kept from before, waits for both slices.
    assert_eq!(
        json!(got),
        json!([
            [2, null, ["D3", "D4"]],
            [3, "Export CSV", []],
            [4, "Export PDF", ["D3"]],
        ]),
        "{}",
        r.stdout
    );
}
