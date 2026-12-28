//! `hall project new --brief` plans the brief (ADR 0080): the foundation
//! first, then the stories the brief asks for.

use std::path::PathBuf;

use crate::common::{Env, Reply};
use serde_json::{Value, json};

const BRIEF: &str = "Family recipes in one place, in SvelteKit.\nShare a recipe by link.\n";

fn story(title: &str, question: &str) -> Value {
    json!({
        "request": format!("the brief on: {title}"), "title": title,
        "criteria": if question.is_empty() { vec![format!("{title} works")] } else { vec![] },
        "priority": "next", "duplicate_of": "", "reason": "", "question": question,
        "options": [], "default": ""
    })
}

fn pm(stories: &[Value]) -> Value {
    json!({"role": "pm", "structured": {"stories": stories}})
}

fn step(stories: &[u32], after: &[&str]) -> Value {
    json!({
        "stories": stories, "decision": "new", "target": "", "after": after,
        "paths": [], "estimate_lines": 40, "approach": "", "reason": "it fits"
    })
}

fn lead(decisions: Value) -> Value {
    json!({"role": "intake", "structured": {"decisions": decisions}})
}

/// `hall project new box`, with `steps` for the model runs.
fn new(env: &Env, brief: Option<&str>, steps: Value) -> Reply {
    let dir = env.root.join("box").to_string_lossy().into_owned();
    let mut args = vec!["project", "new", "box", "--path", &dir];
    args.extend(brief.iter().flat_map(|b| ["--brief", b]));
    let script = env.script(steps);
    let r = env.hall_fake(&env.root, &script, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r
}

fn ok(env: &Env, args: &[&str]) -> Value {
    let r = env.hall(&env.root.join("box"), args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r.json
}

fn next_of(r: &Reply) -> Vec<String> {
    let next = r.json["next"].as_array().unwrap();
    next.iter()
        .map(|n| n.as_str().unwrap().to_string())
        .collect()
}

/// Each decision's stories and what it comes after.
fn order(plan: &Value) -> Vec<(Value, Value)> {
    let steps = plan["decisions"].as_array().unwrap();
    steps
        .iter()
        .map(|d| (d["stories"].clone(), d["after"].clone()))
        .collect()
}

fn two() -> Value {
    json!([
        pm(&[story("Keep recipes", ""), story("Share by link", "")]),
        // The Lead, told to leave story 1 out, groups it anyway, last, and
        // has it wait for the others.
        lead(json!([
            step(&[2], &[]),
            step(&[3], &["D1"]),
            step(&[1], &["D2"])
        ])),
    ])
}

#[test]
fn a_brief_is_planned_foundation_first_and_only_once() {
    let env = Env::new();
    let r = new(&env, Some(BRIEF), two());
    let plan = &r.json["plan"];
    assert_eq!(r.json["changed"], true);
    assert!(r.json["planning_failed"].is_null());
    assert_eq!(plan["state"], "proposed");
    assert_eq!(
        order(plan),
        [
            (json!([1]), json!([])),
            (json!([2]), json!(["D1"])),
            (json!([3]), json!(["D2"])),
        ]
    );
    assert_eq!(plan["decisions"][0]["foundation"], true);
    assert!(plan["decisions"][1].get("foundation").is_none());
    // The brief's words, and so the stack it names.
    let request = |i: usize| plan["stories"][i]["request"].as_str().unwrap();
    assert!(request(0).contains(BRIEF.trim()), "{}", request(0));
    assert_eq!(request(1), "the brief on: Keep recipes");

    // What the roles are told.
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 2);
    let prompt = |i: usize| calls[i]["prompt"].as_str().unwrap();
    assert!(prompt(0).contains(BRIEF.trim()), "{}", prompt(0));
    assert!(prompt(0).contains("Hallmark plans the project's foundation"));
    assert!(prompt(1).contains("leave it out of your decisions"));

    // Nothing is created from it, and what to run comes in order.
    let next = r.json["next"].as_array().unwrap();
    assert!(next[0].as_str().unwrap().starts_with("cd "), "{next:?}");
    assert_eq!(next[1], "hall plan apply P-0001");
    assert_eq!(ok(&env, &["status"])["items"], json!([]));

    // Again: the same plan, and no model runs.
    let again = new(&env, Some("something else"), json!([]));
    assert_eq!(again.json["changed"], false);
    assert_eq!(&again.json["plan"], plan);
    assert_eq!(env.fake_calls().len(), 2);

    // Applied, every item waits for the foundation's.
    let done = ok(&env, &["plan", "apply", "P-1"]);
    let made = |i: usize| done["plan"]["applied"][i]["item"].clone();
    let items = ok(&env, &["status"])["items"].clone();
    let after = |id: Value| {
        let items = items.as_array().unwrap();
        items.iter().find(|i| i["id"] == id).unwrap()["after"].clone()
    };
    assert_eq!(after(made(1)), json!([made(0)]));
    assert_eq!(after(made(2)), json!([made(1)]));
}

/// The foundation is there whatever the Lead did with it: grouped with a
/// story, or left out with everything else.
#[test]
fn the_foundation_stands_alone_whatever_the_lead_did() {
    for decisions in [
        json!([step(&[1, 2], &[]), step(&[3], &[])]),
        json!([]),
        // Story 1 in two decisions: the foundation waits for none of them.
        json!([step(&[2], &[]), step(&[1, 3], &[]), step(&[1, 3], &["D2"])]),
    ] {
        let env = Env::new();
        let stories = [story("Keep recipes", ""), story("Share by link", "")];
        let r = new(&env, Some(BRIEF), json!([pm(&stories), lead(decisions)]));
        let plan = &r.json["plan"];
        let got = order(plan);
        assert_eq!(got.len(), 3, "{plan}");
        assert_eq!(got[0], (json!([1]), json!([])));
        assert!(got[1..].iter().all(|(_, a)| a == &json!(["D1"])), "{got:?}");
    }
}

/// The questions hold their stories, not the foundation, and planning those
/// again keeps them behind it.
#[test]
fn a_question_is_returned_and_its_answer_keeps_the_foundation_first() {
    let env = Env::new();
    let stories = [
        story("Keep recipes", "Who sees them?"),
        story("Share by link", "For how long?"),
    ];
    // Every story is held, so the Lead doesn't run.
    let r = new(&env, Some(BRIEF), json!([pm(&stories)]));
    let plan = &r.json["plan"];
    assert_eq!(env.fake_calls().len(), 1);
    assert_eq!(plan["decisions"][0]["foundation"], true);
    let held: Vec<&Value> = plan["held"].as_array().unwrap().iter().collect();
    assert_eq!(held.len(), 2, "{plan}");
    assert!(held.iter().all(|h| h["decision"] != 1), "{plan}");
    assert_eq!(r.json["next"][1], "hall answer Q-1 <answer>");

    ok(&env, &["answer", "Q-1", "The family"]);
    // The same command again: no model, and only the open question is named.
    let r = new(&env, None, json!([]));
    assert_eq!(env.fake_calls().len(), 1);
    let next = next_of(&r);
    let q2 = "hall answer Q-2 <answer>".to_string();
    assert!(next.contains(&q2), "{next:?}");
    assert!(!next.iter().any(|n| n.contains("Q-1")), "{next:?}");
    ok(&env, &["answer", "Q-2", "A week"]);
    let next = next_of(&new(&env, None, json!([])));
    assert_eq!(env.fake_calls().len(), 1);
    let again = "hall plan again P-0001".to_string();
    assert!(next.contains(&again), "{next:?}");
    // The later story is built first now.
    let script = env.script(json!([
        pm(&[story("Keep recipes", ""), story("Share by link", "")]),
        lead(json!([step(&[2], &[]), step(&[1], &["D1"])])),
    ]));
    let dir: PathBuf = env.root.join("box");
    let r = env.hall_fake(&dir, &script, &["plan", "again", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let got = order(&r.json["plan"]);
    assert_eq!(got[0], (json!([1]), json!([])));
    assert!(
        got[1].1.as_array().unwrap().contains(&json!("D1")),
        "{got:?}"
    );
    assert_eq!(got.len(), 3);
}

#[test]
fn a_failure_keeps_the_project_and_the_same_command_plans_it_again() {
    let env = Env::new();
    let failing = json!([{"role": "pm", "fail": "timeout"}]);
    let r = new(&env, Some(BRIEF), failing);
    assert!(r.json["plan"].is_null());
    assert_eq!(r.json["project"]["status"], "ok");
    let why = r.json["planning_failed"].as_str().unwrap();
    assert!(why.contains("the Product Manager's run failed"), "{why}");
    let next = r.json["next"].as_array().unwrap();
    let again = next.last().unwrap().as_str().unwrap();
    assert!(again.starts_with("hall project new box --path "), "{again}");

    // The brief was kept, so it needn't be given again.
    let r = new(&env, None, two());
    assert_eq!(r.json["changed"], true);
    assert_eq!(r.json["plan"]["decisions"][0]["foundation"], true);
    assert!(
        env.fake_calls()[1]["prompt"]
            .as_str()
            .unwrap()
            .contains(BRIEF.trim())
    );

    // No story in the brief is a failure too, not a plan with no product.
    let env = Env::new();
    let r = new(&env, Some("?"), json!([pm(&[])]));
    let why = r.json["planning_failed"].as_str().unwrap();
    assert!(why.contains("no story in the brief"), "{why}");
}

/// A busy planner, a limit and a cap each say what to do, and none of them
/// sends the person to `hall plan`, which has no brief.
#[test]
fn the_other_ways_planning_stops_say_how_to_go_on() {
    let env = Env::new();
    new(
        &env,
        Some(BRIEF),
        json!([{"role": "pm", "fail": "timeout"}]),
    );
    let calls = env.fake_calls().len();
    let lock_path = env.root.join("box/.git/hallmark/plans/brief");
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .open(&lock_path)
        .unwrap();
    lock.lock().unwrap();
    let r = new(&env, None, json!([]));
    assert_eq!(env.fake_calls().len(), calls);
    let why = r.json["planning_failed"].as_str().unwrap();
    assert!(why.contains("is planning it now"), "{why}");
    assert!(why.contains("another `hall project new`"), "{why}");
    let next = next_of(&r);
    let last = next.last().unwrap();
    assert!(last.starts_with("hall project new box --path "), "{last}");
    drop(lock);

    for (fail, wanted) in [
        ("rate_limit", "hall inbox"),
        ("budget", "hall budget --set"),
    ] {
        let env = Env::new();
        let r = new(&env, Some(BRIEF), json!([{"role": "pm", "fail": fail}]));
        let why = r.json["planning_failed"].as_str().unwrap();
        let next = next_of(&r);
        let has = |p: &str| next.iter().any(|n| n.starts_with(p));
        assert!(!why.contains("`hall plan`"), "{fail}: {why}");
        assert!(!has("hall plan"), "{next:?}");
        assert!(has(wanted), "{fail}: {next:?}");
        let last = next.last().unwrap();
        assert!(last.starts_with("hall project new box --path "), "{last}");
    }
}

#[test]
fn without_a_brief_no_model_runs() {
    for brief in [None, Some("  \n")] {
        let env = Env::new();
        let r = new(&env, brief, json!([]));
        assert!(env.fake_calls().is_empty());
        assert!(r.json["plan"].is_null());
        assert!(r.json["planning_failed"].is_null());
    }
}
