//! The Product Manager's questions (ADR 0068, step 4): a story it can't write
//! criteria for is held until the person answers, then planned again, once.
//! Every model run is the fake runner.

use crate::common::{Env, Reply};
use serde_json::{Value, json};

fn clear(title: &str) -> Value {
    json!({
        "title": title, "criteria": [format!("{title} works")], "priority": "next",
        "duplicate_of": "", "reason": "normal work", "question": "", "options": [], "default": ""
    })
}

fn unclear(title: &str, question: &str) -> Value {
    json!({
        "title": title, "criteria": [], "priority": "next", "duplicate_of": "",
        "reason": "unclear", "question": question,
        "options": ["Per customer", "Per order"], "default": "Per order"
    })
}

fn pm(stories: &[Value]) -> Value {
    json!({"role": "pm", "structured": {"stories": stories}})
}

fn lead(decisions: Value) -> Value {
    json!({"role": "intake", "structured": {"decisions": decisions}})
}

fn step(stories: &[u32], after: &[&str]) -> Value {
    json!({
        "stories": stories, "decision": "new", "target": "", "after": after,
        "paths": ["src/a.rs"], "estimate_lines": 40, "approach": "", "reason": "it fits"
    })
}

fn run(env: &Env, steps: Value, args: &[&str]) -> Reply {
    let r = env.hall_fake(&env.repo, &env.script(steps), args);
    assert_eq!(r.code, 0, "{args:?}: {}", r.stdout);
    r
}

fn ok(env: &Env, args: &[&str]) -> Value {
    let r = env.hall(&env.repo, args);
    assert_eq!(r.code, 0, "{args:?}: {}", r.stdout);
    r.json
}

fn tick(env: &Env, steps: Value) -> Reply {
    run(
        env,
        steps,
        &["daemon", "run", "--once", "--only", "planner"],
    )
}

/// Retry is clear; Cap has a question; Show needs Cap.
fn three(env: &Env) -> Reply {
    run(
        env,
        json!([
            pm(&[
                clear("Retry"),
                unclear("Cap", "Is the cap per customer or per order?"),
                clear("Show")
            ]),
            lead(json!([
                step(&[1], &[]),
                step(&[2], &["D1"]),
                step(&[3], &["D2"])
            ])),
        ]),
        &["plan", "Retry", "Cap it", "Show it"],
    )
}

/// What the PM and the Lead answer when Cap is planned again.
fn again() -> Value {
    json!([
        pm(&[clear("Cap per order")]),
        lead(json!([step(&[1], &[])]))
    ])
}

fn applied(plan: &Value) -> Vec<(u64, String)> {
    plan["applied"]
        .as_array()
        .map(|v| {
            v.iter()
                .map(|a| {
                    (
                        a["decision"].as_u64().unwrap(),
                        a["item"].as_str().unwrap().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn plan(env: &Env) -> Value {
    ok(env, &["plan", "P-1"])["plan"].clone()
}

#[test]
fn a_question_goes_to_the_inbox_and_holds_its_story_and_what_waits_for_it() {
    let env = Env::initialized();
    let r = three(&env);
    let p = &r.json["plan"];
    let q = &p["stories"][1]["question"];
    assert_eq!(q["qid"], "Q-1");
    assert_eq!(q["options"], json!(["Per customer", "Per order"]));
    assert_eq!(q["default"], "Per order");
    assert!(p["stories"][0].get("question").is_none());
    assert_eq!(
        p["held"],
        json!([
            {"decision": 2, "questions": ["Q-1"]},
            {"decision": 3, "questions": ["Q-1"]},
        ])
    );
    assert_eq!(r.json["next"][0], "hall answer Q-1 <answer>");

    let inbox = ok(&env, &["inbox"]).to_string();
    assert!(
        inbox.contains("P-0001 \\\"Cap\\\": Is the cap per customer or per order?"),
        "{inbox}"
    );

    // The rest is made; the held ones never are, however often it runs.
    let a = ok(&env, &["plan", "apply", "P-1"]);
    assert_eq!(a["changed"], true);
    assert_eq!(applied(&a["plan"]), [(1, "H-0001".into())]);
    assert_eq!(a["next"][0], "hall answer Q-1 <answer>");
    let a = ok(&env, &["plan", "apply", "P-1"]);
    assert_eq!(a["changed"], false);
    assert_eq!(a["plan"]["state"], "proposed");
    let open = ok(&env, &["plan", "--open"]);
    assert_eq!(open["plans"][0]["id"], "P-0001");
}

#[test]
fn the_answer_plans_the_held_story_again_once() {
    let env = Env::initialized();
    three(&env);
    ok(&env, &["plan", "apply", "P-1"]);
    // Nobody answered: the daemon runs no model.
    let before = env.fake_calls().len();
    tick(&env, again());
    assert_eq!(env.fake_calls().len(), before);

    ok(&env, &["answer", "Q-1", "b"]);
    tick(&env, again());
    let calls = env.fake_calls();
    assert_eq!(calls.len(), before + 2);
    let prompt = calls[before]["prompt"].as_str().unwrap();
    assert!(
        prompt.contains(
            "Cap it\n\nAsked: Is the cap per customer or per order?\n\
             Options: a) Per customer, b) Per order\nAnswered: Per order"
        ),
        "{prompt}"
    );
    assert!(prompt.contains("ask nothing more"), "{prompt}");
    assert!(!prompt.contains("<request n=\"2\">"), "{prompt}");

    // The story has criteria now, and what waited for it waits for its new
    // decision.
    let p = plan(&env);
    assert!(p.get("held").is_none(), "{p}");
    assert_eq!(p["stories"][1]["n"], 2);
    assert_eq!(p["stories"][1]["criteria"], json!(["Cap per order works"]));
    let numbers: Vec<u64> = p["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["n"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, [1, 3, 4]);
    assert_eq!(p["decisions"][1]["after"], json!(["D4"]));
    // And it still waits for what it waited for.
    assert_eq!(p["decisions"][2]["after"], json!(["D1"]));

    // Once: the next tick has nothing to do.
    tick(&env, again());
    assert_eq!(env.fake_calls().len(), before + 2);

    let a = ok(&env, &["plan", "apply", "P-1"]);
    assert_eq!(a["plan"]["state"], "applied");
    assert_eq!(
        applied(&a["plan"]),
        [
            (1, "H-0001".into()),
            (4, "H-0002".into()),
            (3, "H-0003".into())
        ]
    );
    let cap = &env.journal("H-0002")[0];
    assert!(
        cap["request"]
            .as_str()
            .unwrap()
            .contains("Answered: Per order")
    );
    assert_eq!(cap["backlog"]["after"], json!(["H-0001"]));
    assert_eq!(
        env.journal("H-0003")[0]["backlog"]["after"],
        json!(["H-0002"])
    );
}

#[test]
fn it_waits_for_every_answer_and_can_be_planned_again_by_hand() {
    let env = Env::initialized();
    let before = run(
        &env,
        json!([pm(&[unclear("Cap", "Per what?"), unclear("Log", "Where?")])]),
        &["plan", "Cap it", "Log it"],
    );
    // Every story is held: the Lead has nothing to plan yet.
    assert_eq!(env.fake_calls().len(), 1);
    assert_eq!(before.json["plan"]["held"].as_array().unwrap().len(), 2);

    ok(&env, &["answer", "Q-1", "a"]);
    let r = env.hall(&env.repo, &["plan", "again", "P-1"]);
    assert_eq!(r.json["error"]["code"], "WRONG_STATE", "{}", r.stdout);
    assert_eq!(r.json["error"]["next"], json!(["hall answer Q-2 <answer>"]));
    tick(&env, json!([]));
    assert_eq!(env.fake_calls().len(), 1);

    // The options are suggestions; a letter that names none is a mistake.
    let r = env.hall(&env.repo, &["answer", "Q-2", "z"]);
    assert_eq!(r.json["error"]["code"], "USAGE", "{}", r.stdout);
    let r = ok(&env, &["answer", "Q-2", "Per warehouse"]);
    assert_eq!(r["answer"], "Per warehouse");
    let steps = json!([
        pm(&[clear("Cap"), clear("Log")]),
        lead(json!([step(&[1, 2], &[])])),
    ]);
    let r = run(&env, steps, &["plan", "again", "P-1"]);
    let p = &r.json["plan"];
    // Settled, they can be grouped.
    assert_eq!(p["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(p["decisions"][0]["stories"], json!([1, 2]));
    // Nothing is left to plan again, so it runs nothing.
    let calls = env.fake_calls().len();
    run(&env, json!([]), &["plan", "again", "P-1"]);
    assert_eq!(env.fake_calls().len(), calls);
}

#[test]
fn planning_again_that_fails_is_tried_twice_and_says_so() {
    let env = Env::initialized();
    three(&env);
    ok(&env, &["answer", "Q-1", "a"]);
    let fails = || json!([{"role": "pm", "fail": "error"}]);
    let before = env.fake_calls().len();
    for _ in 0..3 {
        tick(&env, fails());
    }
    assert_eq!(env.fake_calls().len(), before + 2, "it kept trying");
    let p = plan(&env);
    assert_eq!(p["replan_failed"].as_array().unwrap().len(), 2);
    assert_eq!(p["held"].as_array().unwrap().len(), 2);

    // Given up, the inbox says so, and so does applying.
    let inbox = ok(&env, &["inbox"]).to_string();
    assert!(inbox.contains("replan_failed"), "{inbox}");
    assert!(inbox.contains("hall plan again P-0001"), "{inbox}");
    let a = ok(&env, &["plan", "apply", "P-1"]);
    assert_eq!(a["plan"]["replan_failed"].as_array().unwrap().len(), 2);

    // By hand it still works, and the failure is history.
    let r = run(&env, again(), &["plan", "again", "P-1"]);
    assert!(r.json["plan"].get("replan_failed").is_none());
    assert!(r.json["plan"].get("held").is_none());
    let inbox = ok(&env, &["inbox"]).to_string();
    assert!(!inbox.contains("replan_failed"), "{inbox}");

    // A mark left by a run stopped midway goes with the same command.
    std::fs::write(plan_file(&env, "gave-up"), "it failed").unwrap();
    run(&env, json!([]), &["plan", "again", "P-1"]);
    assert!(!plan_file(&env, "gave-up").exists());
}

fn plan_file(env: &Env, name: &str) -> std::path::PathBuf {
    env.repo.join(".git/hallmark/plans/P-0001").join(name)
}

#[test]
fn the_inbox_never_says_a_plans_default_is_used() {
    let env = Env::initialized();
    three(&env);
    let detail = ok(&env, &["inbox", "1"]).to_string();
    assert!(detail.contains("P-0001's story"), "{detail}");
    assert!(
        detail.contains("recommended; nothing is used until you answer"),
        "{detail}"
    );
    assert!(!detail.contains("used if nobody"), "{detail}");
    assert!(!detail.contains("resumes"), "{detail}");

    // The suggested command takes the whole default as one argument.
    let inbox = ok(&env, &["inbox"]).to_string();
    assert!(inbox.contains("hall answer Q-1 "), "{inbox}");
    assert!(!inbox.contains("hall answer Q-1 Per order"), "{inbox}");
}

#[test]
fn an_answer_shows_at_once_and_reaches_the_pm_with_its_options() {
    let env = Env::initialized();
    three(&env);
    let words = "a, but only for new customers";
    ok(&env, &["answer", "Q-1", words]);

    let shown = ok(&env, &["plan", "P-1"]);
    assert_eq!(shown["plan"]["stories"][1]["question"]["answer"], words);
    assert_eq!(shown["next"][0], "hall plan again P-0001");
    let a = ok(&env, &["plan", "apply", "P-1"]);
    assert_eq!(a["next"][0], "hall plan again P-0001", "{a}");
    assert!(!a["next"].to_string().contains("hall answer"), "{a}");

    let before = env.fake_calls().len();
    tick(&env, again());
    let prompt = env.fake_calls()[before]["prompt"].clone();
    let want = "Asked: Is the cap per customer or per order?\n\
                Options: a) Per customer, b) Per order\n\
                Answered: a, but only for new customers";
    assert!(prompt.as_str().unwrap().contains(want), "{prompt}");

    // The daemon planned it, not you.
    let journal = std::fs::read_to_string(plan_file(&env, "events.jsonl")).unwrap();
    let replanned: Value = journal
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|e| e["event"] == "replanned")
        .unwrap();
    assert_eq!(replanned["actor"], "hall");

    // The same answer again is still fine.
    let r = ok(&env, &["answer", "Q-1", words]);
    assert_eq!(r["changed"], false);

    // A mark left behind costs no model run, and goes.
    std::fs::write(plan_file(&env, "waiting"), "").unwrap();
    let calls = env.fake_calls().len();
    tick(&env, again());
    assert_eq!(env.fake_calls().len(), calls);
    assert!(!plan_file(&env, "waiting").exists());
}

#[test]
fn a_cap_or_a_usage_limit_is_not_a_failed_try() {
    let env = Env::initialized();
    three(&env);
    ok(&env, &["answer", "Q-1", "a"]);
    let untouched = || {
        let p = plan(&env);
        assert!(p.get("replan_failed").is_none(), "{p}");
        assert_eq!(p["held"].as_array().unwrap().len(), 2, "{p}");
        assert!(plan_file(&env, "waiting").exists());
    };
    let again_fails = |fail: &str| {
        let script = env.script(json!([{"role": "pm", "fail": fail}]));
        let r = env.hall_fake(&env.repo, &script, &["plan", "again", "P-1"]);
        let e = r.json["error"].clone();
        assert!(!e.to_string().contains("no plan was made"), "{e}");
        assert!(!e["next"].to_string().contains("<request>"), "{e}");
        assert!(
            e["next"].to_string().contains("hall plan again P-0001"),
            "{e}"
        );
        e
    };

    ok(&env, &["budget", "--set", "intake.daily=1"]);
    let before = env.fake_calls().len();
    for _ in 0..3 {
        // A spent cap is said, not passed over as nothing to do.
        let said = tick(&env, again()).stdout.to_lowercase();
        assert!(said.contains("budget"), "{said}");
    }
    assert_eq!(again_fails("error")["code"], "BUDGET_EXCEEDED");
    assert_eq!(env.fake_calls().len(), before);
    untouched();
    ok(&env, &["budget", "--set", "intake.daily=100000000"]);

    // The error's own setting comes first.
    let e = again_fails("budget");
    let first = e["next"][0].as_str().unwrap();
    assert!(
        first.starts_with("hall budget --set intake.max_usd="),
        "{e}"
    );

    // The failed cap run above was a real try; a usage limit isn't one.
    let tries = plan(&env)["replan_failed"].as_array().unwrap().len();
    tick(&env, json!([{"role": "pm", "fail": "rate_limit"}]));
    // Only the daemon's waiting plans are planned after a reset, so a run by
    // hand promises nothing.
    let e = again_fails("rate_limit");
    let message = e["message"].as_str().unwrap();
    assert!(message.contains("run `hall plan again`"), "{message}");
    let p = plan(&env);
    assert_eq!(p["replan_failed"].as_array().unwrap().len(), tries, "{p}");
    assert!(plan_file(&env, "waiting").exists());
}

/// An engine that failed elsewhere rests; the answered plan waits for it.
#[test]
fn an_answered_plan_waits_for_an_engine_that_rests() {
    let env = Env::initialized();
    three(&env);
    ok(&env, &["answer", "Q-1", "a"]);
    let file = env.repo.join(".git/hallmark/engine-limits.json");
    let set = |limits: Value, resting: &str| {
        let until = "2099-01-01T00:00:00Z";
        let rest = json!({"failures": 1, "until": until, "reason": "could not run"});
        let state = json!({"limits": limits, "last": {}, "backoffs": {resting: rest}});
        std::fs::write(&file, state.to_string()).unwrap();
    };
    let waits = || {
        assert!(plan(&env).get("replan_failed").is_none());
        assert!(plan_file(&env, "waiting").exists());
    };
    let before = env.fake_calls().len();
    set(json!({}), "claude");
    for _ in 0..3 {
        let r = tick(&env, again());
        assert_eq!(r.json["steps"][0]["progress"], "idle", "{}", r.stdout);
    }
    assert_eq!(env.fake_calls().len(), before);
    waits();

    // Its fallback breaks while it is at a plan limit.
    let mut text = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    text.insert_str(0, "roles.intake.fallback = [\"codex:gpt-5\"]\n");
    std::fs::write(env.repo.join(".hallmark.toml"), text).unwrap();
    set(json!({"claude": "2099-01-01T00:00:00Z"}), "none");
    let r = tick(&env, json!([{"role": "pm", "fail": "permission_denied"}]));
    assert_eq!(r.json["steps"][0]["progress"], "idle", "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), before + 1);
    waits();

    std::fs::remove_file(&file).unwrap();
    tick(&env, again());
    assert!(plan(&env).get("held").is_none(), "{}", plan(&env));
}

#[test]
fn a_question_asked_again_is_said_and_holds_nothing() {
    let env = Env::initialized();
    three(&env);
    ok(&env, &["answer", "Q-1", "It depends on the tier"]);
    tick(
        &env,
        json!([
            pm(&[unclear("Cap", "Which tier?")]),
            lead(json!([step(&[1], &[])]))
        ]),
    );
    let p = plan(&env);
    assert!(p.get("held").is_none(), "{p}");
    assert!(p["stories"][1].get("question").is_none(), "{p}");
    let changed = p["changed"].to_string();
    assert!(changed.contains("was asked about again"), "{p}");
    assert!(changed.contains("Which tier?"), "{p}");
}

#[test]
fn only_one_run_plans_a_plan_at_a_time() {
    let env = Env::initialized();
    three(&env);
    ok(&env, &["answer", "Q-1", "a"]);
    let lock = std::fs::File::create(plan_file(&env, "planning")).unwrap();
    lock.lock().unwrap();
    let before = env.fake_calls().len();
    tick(&env, again());
    let r = env.hall(&env.repo, &["plan", "again", "P-1"]);
    assert_eq!(r.json["error"]["code"], "WRONG_STATE", "{}", r.stdout);
    assert_eq!(env.fake_calls().len(), before);
}

#[test]
fn a_held_story_is_never_grouped_and_questions_are_capped() {
    let env = Env::initialized();
    // The Lead groups a held story with a clear one: they are parted, and
    // what waited for the group waits for both.
    let r = run(
        &env,
        json!([
            pm(&[clear("Retry"), unclear("Cap", "Per what?"), clear("Show")]),
            lead(json!([step(&[1, 2], &[]), step(&[3], &["D1"])])),
        ]),
        &["plan", "Retry", "Cap it", "Show it"],
    );
    let d = &r.json["plan"]["decisions"];
    assert_eq!(d[0]["stories"], json!([1]));
    assert_eq!(d[1]["after"], json!(["D1", "D3"]));
    assert_eq!(d[2]["stories"], json!([2]));
    let held: Vec<u64> = r.json["plan"]["held"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["decision"].as_u64().unwrap())
        .collect();
    assert_eq!(held, [2, 3]);

    let many: Vec<Value> = (1..=6)
        .map(|n| unclear(&format!("Six {n}"), "Which?"))
        .collect();
    let steps: Vec<Value> = (1..=6).map(|n| step(&[n], &[])).collect();
    let r = run(
        &env,
        json!([pm(&many), lead(json!(steps))]),
        &["plan", "a", "b", "c", "d", "e", "f"],
    );
    let p = &r.json["plan"];
    assert_eq!(p["held"].as_array().unwrap().len(), 5);
    assert!(p["stories"][5].get("question").is_none());
    assert!(
        p["changed"][0]
            .as_str()
            .unwrap()
            .starts_with("story 6 was planned without its question"),
        "{p}"
    );
}

#[test]
fn the_text_shows_the_question_and_how_to_answer() {
    let env = Env::initialized();
    three(&env);
    let args = hallmark::cli::PlanArgs {
        action: None,
        requests: vec!["P-1".into()],
        file: None,
        open: false,
    };
    let text = hallmark::commands::plan::plan(&env.repo, args)
        .unwrap()
        .text;
    for want in [
        "D2 new · about 40 lines · after D1 · held for Q-1",
        "      Q-1? Is the cap per customer or per order?\n",
        "        a) Per customer\n        b) Per order (recommended)\n",
        "        hall answer Q-1 <answer>\n",
    ] {
        assert!(text.contains(want), "{want}\n---\n{text}");
    }
    let repo = hallmark::repo::Repo::discover(&env.repo).unwrap();
    let text = hallmark::commands::apply::apply(&repo, "P-1").unwrap().text;
    assert!(
        text.starts_with("Applied what it could of P-0001."),
        "{text}"
    );
    assert!(text.contains("D3 waits for Q-1"), "{text}");
}
