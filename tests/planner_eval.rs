//! `hall eval --role pm` (ADR 0087): the planners scored on the labelled
//! requests, with the fake runner.

use crate::common::{Env, git};
use hallmark::output::Render;
use hallmark::planner_eval::{CaseOut, PlannerOut, PlannerTotals, Score, Tally};
use insta::assert_json_snapshot;
use serde_json::{Value, json};

fn pm(criteria: &[&str], priority: &str, duplicate_of: &str) -> Value {
    json!({
        "role": "eval",
        "structured": {
            "title": "A story", "criteria": criteria, "priority": priority,
            "duplicate_of": duplicate_of, "reason": "because"
        }
    })
}

fn lead(decision: &str, target: &str) -> Value {
    json!({
        "role": "eval",
        "structured": {
            "decision": decision, "target": target, "parallel": false, "parts": [],
            "paths": ["src/webhooks/retry.ts"], "estimate_lines": 30, "reason": "it fits"
        }
    })
}

/// Runs the named cases one at a time, so the script's steps are taken in
/// order.
fn eval(env: &Env, steps: Value, names: &[&str]) -> crate::common::Reply {
    let script = env.script(steps);
    let mut args = vec!["eval", "--role", "pm", "--jobs", "1"];
    args.extend_from_slice(names);
    env.hall_fake(&env.repo, &script, &args)
}

#[test]
fn a_dry_run_lists_the_cases_and_runs_nothing() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["eval", "--role", "pm", "--dry-run"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["role"], "pm");
    assert_eq!(r.json["dry_run"], true);
    let cases = r.json["cases"].as_array().unwrap();
    assert!(cases.len() >= 40);
    assert!(cases.iter().all(|c| c.get("score").is_none()));
    assert_eq!(r.json["totals"]["ran"], 0);
    assert!(env.fake_calls().is_empty());

    let r = env.hall(
        &env.repo,
        &["eval", "--role", "pm", "--dry-run", "--limit", "3"],
    );
    assert_eq!(r.json["cases"].as_array().unwrap().len(), 3);
    assert_eq!(r.json["next"], json!(["hall eval --role pm"]));

    let r = env.hall(&env.repo, &["eval", "--role", "pm", "--list", "--dry-run"]);
    assert_eq!(r.json["next"], json!(["hall eval --role pm --list"]));
}

#[test]
fn the_planners_are_scored_against_the_labels() {
    let env = Env::initialized();
    let r = eval(
        &env,
        json!([
            // Everything right.
            pm(&["A webhook that answers 410 is removed"], "next", ""),
            lead("merge", "H-0041"),
            // The same request with the item in review: the Lead still wants
            // to fold it in, and Hallmark's checks make it a new item.
            pm(&["A webhook that answers 410 is removed"], "later", ""),
            lead("merge", "H-0041"),
            // A duplicate nobody noticed.
            pm(&["Stop after 6 attempts"], "next", ""),
            lead("new", ""),
        ]),
        &[
            "bug-overlap-not-duplicate",
            "bug-overlap-frozen",
            "bug-duplicate-retries",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_json_snapshot!("planner_eval", r.json);

    // Two runs a case, booked as `eval`, in the made-up project and not in
    // the repository, which is gone afterwards.
    let calls = env.fake_calls();
    assert_eq!(calls.len(), 6);
    for c in &calls {
        assert_eq!(c["role"], "eval");
        let cwd = std::path::PathBuf::from(c["cwd"].as_str().unwrap());
        assert_ne!(cwd, env.repo);
        assert!(!cwd.exists(), "{}", cwd.display());
    }
    let prompt = calls[1]["prompt"].as_str().unwrap();
    assert!(prompt.contains("src/webhooks/retry.ts"), "{prompt}");
    assert!(prompt.contains("H-0041"), "{prompt}");
    // Nothing was created.
    let s = env.hall(&env.repo, &["status", "--all"]);
    assert_eq!(s.json["items"], json!([]));
}

#[test]
fn a_failed_run_is_said_in_its_case_and_the_rest_go_on() {
    let env = Env::initialized();
    let r = eval(
        &env,
        json!([
            { "role": "eval", "fail": "timeout" },
            lead("new", ""),
            pm(&["Sessions last 7 days"], "next", ""),
            lead("new", ""),
        ]),
        &["feature-page-size", "feature-short-complete"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let c = &r.json["cases"];
    assert!(c[0].get("score").is_none());
    assert!(
        c[0]["skipped"].as_str().unwrap().contains("run failed"),
        "{}",
        c[0]
    );
    assert_eq!(c[1]["score"]["decision"], true);
    assert_eq!(r.json["totals"]["ran"], 1);
}

#[test]
fn a_failed_lead_run_is_reported_and_not_scored() {
    let env = Env::initialized();
    let r = eval(
        &env,
        json!([
            pm(&["x"], "next", ""),
            { "role": "eval", "fail": "timeout" },
            pm(&["Sessions last 7 days"], "next", ""),
            lead("new", ""),
        ]),
        &["feature-page-size", "feature-short-complete"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.json["cases"][0].get("score").is_none());
    let why = skipped(&r, 0);
    assert!(why.contains("the Lead's run failed"), "{why}");
    assert_eq!(r.json["cases"][1]["score"]["decision"], true);
    assert_eq!(r.json["totals"]["ran"], 1);
}

#[test]
fn a_limit_stops_the_cases_that_have_not_started() {
    let env = Env::initialized();
    let r = eval(
        &env,
        json!([
            { "role": "eval", "fail": "rate_limit" },
            pm(&["x"], "next", ""),
            lead("new", ""),
        ]),
        &["feature-page-size", "feature-short-complete"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), 1);
    let why = r.json["cases"][0]["skipped"].as_str().unwrap();
    // Nothing was requested, so nothing "stays one item".
    assert!(!why.contains("hall new"), "{why}");
    assert_eq!(
        r.json["cases"][1]["skipped"],
        "not run: an earlier case was stopped"
    );
}

/// Sets the review room's daily cap, which the eval spends (role `eval`).
fn cap_review(env: &Env, daily: &str) {
    let path = env.repo.join(".hallmark.toml");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(&format!("\n[budget.review]\ndaily = \"{daily}\"\n"));
    std::fs::write(&path, text).unwrap();
    git(&env.repo, &["commit", "-q", "-am", "cap review"]);
}

/// A run that alone passes a `$0.10` cap.
fn dear(mut step: Value) -> Value {
    step["cost_usd"] = json!(0.2);
    step
}

const THREE: [&str; 3] = ["feature-page-size", "feature-short-complete", "bug-outage"];
const NOT_RUN: &str = "not run: an earlier case was stopped";

fn skipped(r: &crate::common::Reply, i: usize) -> &str {
    r.json["cases"][i]["skipped"].as_str().unwrap_or_default()
}

#[test]
fn a_spent_budget_runs_nothing_and_says_why() {
    let env = Env::initialized();
    cap_review(&env, "$0");
    let r = eval(&env, json!([]), &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(env.fake_calls().is_empty());
    let why = skipped(&r, 0);
    assert!(why.contains("the Product Manager did not run"), "{why}");
    assert!(why.contains("daily cap"), "{why}");
    assert_eq!(skipped(&r, 1), NOT_RUN);
    assert_eq!(skipped(&r, 2), NOT_RUN);
}

#[test]
fn a_cap_reached_by_the_product_manager_stops_before_the_lead() {
    let env = Env::initialized();
    cap_review(&env, "$0.10");
    let r = eval(&env, json!([dear(pm(&["x"], "next", ""))]), &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), 1);
    let why = skipped(&r, 0);
    assert!(why.contains("the Lead did not run"), "{why}");
    assert!(why.contains("daily cap"), "{why}");
    assert!(r.json["cases"][0].get("score").is_none());
    assert_eq!(skipped(&r, 1), NOT_RUN);
}

#[test]
fn a_run_is_booked_to_the_room_whose_cap_it_is_checked_against() {
    let env = Env::initialized();
    cap_review(&env, "$0.10");
    let steps = json!([pm(&["x"], "next", ""), dear(lead("new", ""))]);
    let r = eval(&env, steps, &THREE);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), 2);
    assert!(r.json["cases"][0].get("score").is_some());
    let why = skipped(&r, 1);
    assert!(why.contains("Assay Office reached its daily cap"), "{why}");
    assert_eq!(skipped(&r, 2), NOT_RUN);

    let u = env.hall(&env.repo, &["usage", "--by", "room"]);
    let rooms: Vec<&str> = u.json["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap())
        .collect();
    assert_eq!(rooms, ["assay"], "{}", u.stdout);
}

fn case_out(name: &str, score: Option<Score>, skipped: Option<&str>) -> CaseOut {
    CaseOut {
        name: name.into(),
        request: "Sessions last 7 days instead of 30.".into(),
        kind: "feature".into(),
        method: "direct".into(),
        score,
        answer: None,
        skipped: skipped.map(String::from),
        model: None,
        cost_usd: None,
    }
}

#[test]
fn the_text_report_is_pinned() {
    let right = Score {
        duplicate: Some(true),
        ..Default::default()
    };
    let wrong = Score {
        priority: Some(false),
        lost: vec!["410".into()],
        ..Default::default()
    };
    let tally = |right, of| Tally { right, of };
    let out = PlannerOut {
        role: "pm".into(),
        dry_run: false,
        cases: vec![
            case_out("one", Some(right), None),
            case_out("two", Some(wrong), None),
            case_out("three", None, Some("the Lead's run failed: it timed out")),
        ],
        totals: PlannerTotals {
            cases: 3,
            ran: 2,
            duplicate: tally(1, 2),
            priority: tally(0, 1),
            details: tally(3, 4),
            method: None,
            unclear: tally(2, 2),
            decision: tally(1, 3),
            not_answered: vec!["type".into(), "method".into()],
            cost_usd: 0.031,
        },
    };
    let expected = [
        "3 cases",
        "",
        "one  · feature · direct",
        "  all right",
        "two  · feature · direct",
        "  wrong: priority, lost 410",
        "three  · feature · direct",
        "  the Lead's run failed: it timed out",
        "",
        "duplicate     1 of 2",
        "priority      0 of 1",
        "details kept  3 of 4",
        "unclear       2 of 2",
        "decision      1 of 3",
        "not answered  type, method",
        "ran 2 of 3 · $0.03",
        "",
    ];
    assert_eq!(out.render(), expected.join("\n"));

    let dry = PlannerOut {
        role: "pm".into(),
        dry_run: true,
        cases: vec![case_out("one", None, None)],
        totals: PlannerTotals {
            cases: 1,
            ..Default::default()
        },
    };
    let expected = [
        "1 case (dry run)",
        "",
        "one  · feature · direct",
        "  Sessions last 7 days instead of 30.",
        "",
    ];
    assert_eq!(dry.render(), expected.join("\n"));
}

#[test]
fn unknown_cases_and_the_other_evals_flags_are_refused() {
    let env = Env::initialized();
    for args in [
        &["eval", "--role", "pm", "nope"][..],
        &["eval", "--role", "pm", "--since", "30d"],
        &["eval", "--jobs", "2"],
    ] {
        let r = env.hall(&env.repo, args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.stdout);
        assert_eq!(r.json["error"]["code"], "USAGE");
    }
}

#[test]
fn a_list_eval_scores_the_method_the_planners_used() {
    let env = Env::initialized();
    let asked = |question: &str| {
        json!({"role": "eval", "structured": {"stories": [{
            "title": "Search orders", "criteria": [], "priority": "next", "duplicate_of": "",
            "reason": "normal", "question": question, "options": ["By id", "By name"],
            "default": "By id"
        }]}})
    };
    let clear = json!({"role": "eval", "structured": {"stories": [{
        "title": "Sessions last 7 days", "criteria": ["A session lasts 7 days"],
        "priority": "next", "duplicate_of": "", "reason": "normal", "question": "",
        "options": [], "default": ""
    }]}});
    let plan = json!({"role": "eval", "structured": {"decisions": [{
        "stories": [1], "decision": "new", "target": "", "after": [], "paths": ["src/a.ts"],
        "estimate_lines": 20, "approach": "", "reason": "small"
    }]}});
    let script = env.script(json!([
        // Right to ask: no Lead, and no criteria to miss.
        asked("What do people search by?"),
        // Asked about a request that is clear.
        asked("How long?"),
        clear,
        plan,
        // `map` isn't built, so its method isn't scored.
        asked("Which roles?"),
    ]));
    let args = [
        "eval",
        "--role",
        "pm",
        "--list",
        "--jobs",
        "1",
        "feature-search",
        "feature-page-size",
        "feature-short-complete",
        "feature-roles",
    ];
    let r = env.hall_fake(&env.repo, &script, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let c = &r.json["cases"];
    assert_eq!(c[0]["answer"]["method"], "questions", "{}", r.stdout);
    assert_eq!(c[0]["score"]["method"], true);
    assert!(c[0]["score"].get("details").is_none(), "{}", c[0]);
    assert_eq!(c[1]["score"]["method"], false);
    assert_eq!(c[2]["score"]["method"], true);
    assert_eq!(c[2]["score"]["decision"], true);
    assert!(c[3]["score"].get("method").is_none(), "{}", c[3]);
    assert_eq!(r.json["totals"]["method"], json!({"right": 2, "of": 3}));
    assert_eq!(r.json["totals"]["not_answered"], json!(["type"]));
    assert_eq!(env.fake_calls().len(), 5);
    // Nothing was planned or asked for real.
    let inbox = env.hall(&env.repo, &["inbox"]);
    assert_eq!(inbox.json["entries"], json!([]));

    let r = env.hall(&env.repo, &["eval", "--list"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
}

/// The Product Manager's answer for one request of a list.
fn stories(criteria: &[&str]) -> Value {
    json!({"role": "eval", "structured": {"stories": [{
        "title": "A story", "criteria": criteria, "priority": "next", "duplicate_of": "",
        "reason": "normal", "question": "", "options": [], "default": ""
    }]}})
}

/// The Lead's decision on it, of `lines` changed lines.
fn decisions(lines: u32) -> Value {
    json!({"role": "eval", "structured": {"decisions": [{
        "stories": [1], "decision": "new", "target": "", "after": [], "paths": ["src/a.ts"],
        "estimate_lines": lines, "approach": "", "reason": "one story"
    }]}})
}

/// `hall eval --role pm --list` on the named cases, one at a time.
fn list_eval(env: &Env, steps: Value, names: &[&str]) -> crate::common::Reply {
    let mut args = vec!["--list"];
    args.extend_from_slice(names);
    let r = eval(env, steps, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    r
}

const LARGE: [&str; 2] = ["feature-large-slices", "feature-short-complete"];

#[test]
fn a_list_eval_scores_a_story_cut_into_slices() {
    let env = Env::initialized();
    let slice = |title: &str, covers: u32| {
        json!({"title": title, "criteria": [format!("{title} works")], "covers": [covers],
            "paths": ["src/a.ts"], "estimate_lines": 300, "approach": ""})
    };
    let sliced = json!({"role": "eval", "structured": {"decisions": [{
        "decision": 1, "slices": [slice("Orders", 1), slice("Invoices", 2)]
    }]}});
    let steps = json!([stories(&["Orders", "Invoices"]), decisions(800), sliced]);
    let r = list_eval(&env, steps, &LARGE[..1]);
    let c = &r.json["cases"][0];
    assert_eq!(c["answer"]["method"], "slices", "{}", r.stdout);
    assert_eq!(c["score"]["method"], true);
    assert_eq!(env.fake_calls().len(), 3);
}

#[test]
fn a_failed_slicing_run_is_reported_and_not_scored() {
    let env = Env::initialized();
    let steps = json!([
        stories(&["Orders"]),
        decisions(800),
        { "role": "eval", "fail": "timeout" },
        stories(&["Sessions last 7 days"]),
        decisions(20),
    ]);
    let r = list_eval(&env, steps, &LARGE);
    assert!(r.json["cases"][0].get("score").is_none(), "{}", r.stdout);
    let why = skipped(&r, 0);
    assert!(why.contains("the Lead's run failed"), "{why}");
    assert!(r.json["cases"][0]["cost_usd"].as_f64().unwrap() > 0.0);
    assert_eq!(r.json["cases"][1]["score"]["method"], true);
    assert_eq!(r.json["totals"]["ran"], 1);
}

#[test]
fn a_rate_limited_slicing_run_stops_the_cases_that_have_not_started() {
    let env = Env::initialized();
    let steps = json!([
        stories(&["Orders"]),
        decisions(800),
        { "role": "eval", "fail": "rate_limit" },
    ]);
    let r = list_eval(&env, steps, &LARGE);
    assert!(r.json["cases"][0].get("score").is_none(), "{}", r.stdout);
    let why = skipped(&r, 0);
    assert!(why.contains("the Lead's run failed"), "{why}");
    assert!(!why.contains("hall plan"), "{why}");
    assert_eq!(skipped(&r, 1), NOT_RUN);
    assert_eq!(env.fake_calls().len(), 3);
}

#[test]
fn a_failed_list_run_keeps_its_cost_and_the_rest_go_on() {
    let env = Env::initialized();
    let steps = json!([
        dear(stories(&["x"])),
        { "role": "eval", "fail": "timeout" },
        stories(&["Sessions last 7 days"]),
        decisions(20),
    ]);
    let r = list_eval(&env, steps, &THREE[..2]);
    assert!(r.json["cases"][0].get("score").is_none(), "{}", r.stdout);
    let why = skipped(&r, 0);
    assert!(why.contains("the Lead's run failed"), "{why}");
    assert!(r.json["cases"][0]["cost_usd"].as_f64().unwrap() >= 0.2);
    assert!(r.json["totals"]["cost_usd"].as_f64().unwrap() >= 0.2);
    assert_eq!(r.json["cases"][1]["score"]["method"], true);
    assert_eq!(r.json["totals"]["ran"], 1);
}

#[test]
fn a_limit_stops_a_list_eval() {
    let env = Env::initialized();
    let steps = json!([{ "role": "eval", "fail": "rate_limit" }]);
    let r = list_eval(&env, steps, &THREE);
    let why = skipped(&r, 0);
    assert!(why.contains("the Product Manager's run failed"), "{why}");
    // An eval made no plan to make again.
    assert!(!why.contains("hall plan"), "{why}");
    assert_eq!(skipped(&r, 1), NOT_RUN);
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn a_cap_reached_in_a_list_eval_stops_the_remaining_cases() {
    let env = Env::initialized();
    cap_review(&env, "$0.10");
    let r = list_eval(&env, json!([dear(stories(&["x"]))]), &THREE);
    let why = skipped(&r, 0);
    assert!(why.contains("Assay Office reached its daily cap"), "{why}");
    assert!(!why.contains("hall plan"), "{why}");
    assert_eq!(skipped(&r, 1), NOT_RUN);
    assert_eq!(skipped(&r, 2), NOT_RUN);
    assert_eq!(env.fake_calls().len(), 1);
}

#[test]
fn the_text_report_of_a_list_eval_shows_the_method() {
    let wrong = Score {
        method: Some(false),
        ..Default::default()
    };
    let out = PlannerOut {
        role: "pm".into(),
        dry_run: false,
        cases: vec![case_out("one", Some(wrong), None)],
        totals: PlannerTotals {
            cases: 1,
            ran: 1,
            method: Some(Tally { right: 0, of: 1 }),
            not_answered: vec!["type".into()],
            ..Default::default()
        },
    };
    let expected = [
        "1 case",
        "",
        "one  · feature · direct",
        "  wrong: method",
        "",
        "duplicate     0 of 0",
        "priority      0 of 0",
        "details kept  0 of 0",
        "unclear       0 of 0",
        "decision      0 of 0",
        "method        0 of 1",
        "not answered  type",
        "ran 1 of 1 · $0.00",
        "",
    ];
    assert_eq!(out.render(), expected.join("\n"));
}
