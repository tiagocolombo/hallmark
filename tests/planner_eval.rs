//! `hall eval --role pm` (ADR 0087): the planners scored on the labelled
//! requests, with the fake runner.

mod common;

use common::Env;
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
fn eval(env: &Env, steps: Value, names: &[&str]) -> common::Reply {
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
