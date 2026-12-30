//! Welcome in `hall web` (ADR 0100): the first project, made from a name and
//! what you want to build, and planned in the background.

use std::path::PathBuf;
use std::time::Duration;

use crate::common::{Env, p};
use crate::web::{Web, http, start_in};
use serde_json::{Value, json};

const BRIEF: &str = "--Family recipes in one place.\nShare a recipe by link.\n";

/// No project, and a projects root inside the temp dir.
fn env() -> Env {
    let env = Env::new();
    std::fs::create_dir_all(&env.home).unwrap();
    std::fs::write(
        env.home.join("config.toml"),
        format!("[projects]\nroot = \"{}\"\n", p(&root(&env))),
    )
    .unwrap();
    env
}

fn root(env: &Env) -> PathBuf {
    env.root.join("projects")
}

fn story(title: &str) -> Value {
    json!({
        "request": title, "title": title, "criteria": [format!("{title} works")],
        "priority": "next", "duplicate_of": "", "reason": "", "question": "",
        "options": [], "default": ""
    })
}

/// The Product Manager, after running `first`, and the Lead.
fn steps(first: &[&str]) -> Value {
    json!([
        {"role": "pm", "run": first,
         "structured": {"stories": [story("Keep recipes"), story("Share by link")]}},
        {"role": "intake", "structured": {"decisions": [
            {"stories": [2, 3], "decision": "new", "target": "", "after": [], "paths": [],
             "estimate_lines": 40, "approach": "", "reason": "it fits"}
        ]}},
    ])
}

/// Initial planning with one held question, followed by replanning steps
/// (whose PM runs `replan_first` first).
fn questioned(replan_first: &[&str]) -> Value {
    let mut held = story("Share by link");
    held["criteria"] = json!([]);
    held["question"] = json!("By link or by email?");
    held["options"] = json!(["Link", "Email"]);
    held["default"] = json!("Link");
    json!([
        {"role": "pm", "structured": {"stories": [story("Keep recipes"), held]}},
        {"role": "intake", "structured": {"decisions": [
            {"stories": [2], "decision": "new", "target": "", "after": [], "paths": [],
             "estimate_lines": 40, "approach": "", "reason": "it fits"},
            {"stories": [3], "decision": "new", "target": "", "after": [], "paths": [],
             "estimate_lines": 40, "approach": "", "reason": "waits"}
        ]}},
        {"role": "pm", "run": replan_first,
         "structured": {"stories": [story("Share by email")]}},
        {"role": "intake", "structured": {"decisions": [
            {"stories": [1], "decision": "new", "target": "", "after": [], "paths": [],
             "estimate_lines": 30, "approach": "", "reason": "it fits"}
        ]}},
    ])
}

fn serve(env: &Env, steps: Value) -> Web {
    let script = env.script(steps);
    let runner = format!("fake:{}", script.display());
    start_in(env, &env.root, &[("HALL_RUNNER", &runner)])
}

fn post(web: &Web, body: Value) -> (u16, Value) {
    let headers = [("X-Hall-Token", web.token.as_str())];
    let (code, out) = http(
        web.port,
        "POST",
        "/api/welcome",
        &headers,
        &body.to_string(),
    );
    (code, serde_json::from_str(&out).unwrap_or(Value::Null))
}

fn ask(web: &Web) -> Value {
    let (code, v) = web.get("/api/welcome");
    assert_eq!(code, 200, "{v}");
    v
}

fn wait_for(web: &Web, state: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..600 {
        last = ask(web);
        if last["state"] == state {
            return last;
        }
        hallmark::daemon::nap(Duration::from_millis(50));
    }
    panic!("never {state}: {last}");
}

fn titles(v: &Value) -> Vec<&str> {
    let stories = v["plan"]["stories"].as_array().unwrap();
    stories
        .iter()
        .map(|s| s["title"].as_str().unwrap())
        .collect()
}

fn projects(env: &Env) -> usize {
    std::fs::read_dir(root(env)).map_or(0, |d| d.count())
}

fn opens_on_welcome(web: &Web) -> bool {
    web.get("/api/repos").1["welcome"].as_bool().unwrap()
}

#[test]
fn a_name_and_a_brief_become_a_planned_project_once() {
    let env = env();
    let web = serve(&env, steps(&[]));
    assert!(opens_on_welcome(&web));
    assert_eq!(web.get("/api/repos").1["repos"], json!([]));
    assert_eq!(ask(&web)["state"], "new");

    let form = json!({ "name": " recipe-box ", "brief": BRIEF });
    let (code, v) = post(&web, form.clone());
    assert_eq!(code, 200, "{v}");
    let v = wait_for(&web, "planned");
    let dir = root(&env).join("recipe-box");
    assert_eq!(v["name"], "recipe-box");
    assert_eq!(v["path"], p(&dir));
    assert_eq!(titles(&v)[1..], ["Keep recipes", "Share by link"], "{v}");
    assert_eq!(v["plan"]["stories"][1]["criteria"][0], "Keep recipes works");
    // The brief is the text, as it was typed.
    let kept = dir.join(".git/hallmark/memory/product/vision.md");
    assert_eq!(std::fs::read_to_string(kept).unwrap(), BRIEF);
    assert_eq!(env.fake_calls().len(), 2);

    // Reloaded, submitted again, or opened by another hall web: the same.
    assert_eq!(ask(&web), v);
    assert_eq!(post(&web, form).1, v);
    assert_eq!(post(&web, json!({ "name": "other", "brief": "x" })).1, v);
    assert_eq!(post(&web, json!({ "retry": true })).1, v);
    let again = start_in(&env, &env.root, &[]);
    assert_eq!(ask(&again), v);
    assert!(opens_on_welcome(&again), "nothing is built from it yet");
    assert_eq!(env.fake_calls().len(), 2, "a model ran again");
    assert_eq!(projects(&env), 1);

    // Once the plan is applied, hall web opens as before.
    let r = env.hall(&dir, &["plan", "apply", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(!opens_on_welcome(&again));
}

#[test]
fn a_refused_form_says_why_and_creates_nothing() {
    let env = env();
    let web = serve(&env, json!([]));
    std::fs::create_dir_all(root(&env).join("taken")).unwrap();
    std::fs::write(root(&env).join("taken/notes.txt"), "mine").unwrap();
    for (name, brief, says) in [
        ("  ", BRIEF, "a name"),
        ("box", " \n ", "what you want to build"),
        ("a/b", BRIEF, "isn't a project name"),
        ("..", BRIEF, "isn't a project name"),
        ("taken", BRIEF, "is taken"),
    ] {
        let (code, v) = post(&web, json!({ "name": name, "brief": brief }));
        assert_eq!(code, 400, "{name}: {v}");
        let message = v["error"]["message"].as_str().unwrap();
        assert!(message.contains(says), "{name}: {message}");
        assert_eq!(ask(&web)["state"], "new");
    }
    assert_eq!(projects(&env), 1, "only the folder that was there");
    assert!(!env.home.join("repos.json").exists());
    assert!(env.fake_calls().is_empty());

    // A name another project has is taken too, wherever its folder is.
    let away = env.root.join("away");
    let r = env.hall(&env.root, &["project", "new", "box", "--path", &p(&away)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let (code, v) = post(&web, json!({ "name": "box", "brief": BRIEF }));
    assert_eq!(code, 400, "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("is taken"));
    assert_eq!(projects(&env), 1);
}

#[test]
fn a_failed_plan_says_why_and_can_be_tried_again() {
    let env = env();
    let mut all = steps(&[]);
    all.as_array_mut()
        .unwrap()
        .insert(0, json!({"role": "pm", "fail": "timeout"}));
    let web = serve(&env, all);
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    let v = wait_for(&web, "failed");
    let why = v["error"].as_str().unwrap();
    assert!(why.contains("timed out"), "{why}");
    assert_eq!(v["registered"], true);
    assert_eq!(v["brief"], BRIEF);
    assert!(opens_on_welcome(&web));

    // Looking again starts nothing; trying again plans the same project.
    let calls = env.fake_calls().len();
    assert_eq!(ask(&web), v);
    assert_eq!(env.fake_calls().len(), calls);
    let (code, _) = post(&web, json!({ "retry": true }));
    assert_eq!(code, 200);
    let v = wait_for(&web, "planned");
    assert_eq!(v["error"], Value::Null);
    assert_eq!(projects(&env), 1);
}

#[test]
fn a_project_that_cannot_be_made_says_why() {
    let env = env();
    // The projects root is a file, so no folder can be made in it.
    std::fs::write(root(&env), "").unwrap();
    let web = serve(&env, steps(&[]));
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    let v = wait_for(&web, "failed");
    assert!(!v["error"].as_str().unwrap().is_empty());
    assert_eq!(v["registered"], false);
    // What was typed is still there, to try again.
    assert_eq!((&v["name"], &v["brief"]), (&json!("box"), &json!(BRIEF)));
    std::fs::remove_file(root(&env)).unwrap();
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    wait_for(&web, "planned");
}

/// A story with a question shows the answer once given, and a plan applied
/// in part is being built: hall web opens as before.
#[test]
fn an_answered_and_partly_applied_plan_reads_as_it_is() {
    let env = env();
    let mut all = steps(&[]);
    let held = &mut all[0]["structured"]["stories"][1];
    held["question"] = json!("By link or by email?");
    held["options"] = json!(["Link", "Email"]);
    held["default"] = json!("Link");
    let web = serve(&env, all);
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    let v = wait_for(&web, "planned");
    let question = &v["plan"]["stories"][2]["question"];
    assert!(question["qid"].is_string(), "{v}");
    assert_eq!(question["answer"], Value::Null, "{v}");
    let qid = question["qid"].as_str().unwrap().to_string();
    let dir = root(&env).join("box");

    let r = env.hall(&dir, &["answer", &qid, "Email"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let v = ask(&web);
    assert_eq!(
        v["plan"]["stories"][2]["question"]["answer"], "Email",
        "{v}"
    );
    assert!(opens_on_welcome(&web), "nothing is built from it yet");

    let r = env.hall(&dir, &["plan", "apply", "P-1"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let v = ask(&web);
    assert_eq!(v["plan"]["state"], "proposed", "{v}");
    assert!(!v["plan"]["applied"].as_array().unwrap().is_empty(), "{v}");
    assert!(!opens_on_welcome(&web));
}

/// The registry has the last word on a planned project's name, and on whether
/// there is one.
#[test]
fn a_renamed_or_removed_project_is_read_from_the_registry() {
    let env = env();
    let web = serve(&env, steps(&[]));
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    wait_for(&web, "planned");

    let r = env.hall(&env.root, &["project", "rename", "box", "crate"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let v = ask(&web);
    assert_eq!(
        (&v["state"], &v["name"]),
        (&json!("planned"), &json!("crate"))
    );

    let r = env.hall(&env.root, &["project", "remove", "crate"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let v = ask(&web);
    assert_eq!(v["state"], "new", "{v}");
    assert_eq!((&v["name"], &v["error"]), (&Value::Null, &Value::Null));
}

/// The run outlives the server that started it, and one opened meanwhile
/// waits for it instead of starting another.
#[cfg(unix)]
#[test]
fn a_run_goes_on_without_the_server_that_started_it() {
    let env = env();
    let go = env.root.join("go");
    let wait = format!("while [ ! -f '{}' ]; do sleep 0.05; done", p(&go));
    let web = serve(&env, steps(&[&wait]));
    let form = json!({ "name": "box", "brief": BRIEF });
    let state = post(&web, form.clone()).1["state"].clone();
    assert!(state == "creating" || state == "planning", "{state}");
    wait_for(&web, "planning");
    assert!(opens_on_welcome(&web));
    drop(web);

    let web = start_in(&env, &env.root, &[]);
    assert_eq!(ask(&web)["state"], "planning");
    assert!(opens_on_welcome(&web));
    assert_eq!(post(&web, form).1["state"], "planning");
    assert_eq!(post(&web, json!({ "retry": true })).1["state"], "planning");
    std::fs::write(&go, "").unwrap();
    let v = wait_for(&web, "planned");
    assert_eq!(titles(&v).len(), 3);
    assert_eq!(env.fake_calls().len(), 2);
    assert_eq!(projects(&env), 1);
}

/// A run nobody finished (the machine went off) is a failure to try again,
/// not a page that waits for ever.
#[test]
fn a_run_that_was_cut_off_can_be_tried_again() {
    let env = env();
    let dir = env.home.join("welcome");
    std::fs::create_dir_all(&dir).unwrap();
    let path = p(&root(&env).join("box"));
    let record = json!({ "name": "box", "path": path, "brief": BRIEF, "done": false });
    std::fs::write(dir.join("state.json"), record.to_string()).unwrap();
    let web = serve(&env, steps(&[]));
    let v = ask(&web);
    assert_eq!(v["state"], "failed");
    assert!(v["error"].as_str().unwrap().contains("stopped before"));
    post(&web, json!({ "retry": true }));
    wait_for(&web, "planned");
}

#[test]
fn with_a_project_registered_hall_web_opens_as_before() {
    let env = Env::initialized();
    let web = start_in(&env, &env.repo, &[]);
    assert!(!opens_on_welcome(&web));
    // It needs the token, like every other call.
    assert_eq!(http(web.port, "GET", "/api/welcome", &[], "").0, 401);
}

/// What `hall web` hands the opener leads to Welcome. That a bare `hall`
/// picks hall web is tested in `cli.rs`: a test here has no terminal.
#[cfg(unix)]
#[test]
fn the_browser_gets_the_address_of_welcome() {
    use std::os::unix::fs::PermissionsExt;

    let env = env();
    let bin = env.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let opened = env.root.join("opened");
    let to = p(&opened);
    for name in ["open", "xdg-open"] {
        let f = bin.join(name);
        let script = format!("#!/bin/sh\ncat \"$1\" > '{to}.new' && mv '{to}.new' '{to}'\n");
        std::fs::write(&f, script).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(bin).chain(std::env::split_paths(&path));
    let mut child = env
        .std_cmd(&env.root)
        .args(["web", "--port", "0"])
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .env("HOME", &env.root)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut page = String::new();
    for _ in 0..400 {
        if let Ok(text) = std::fs::read_to_string(&opened) {
            page = text;
            break;
        }
        hallmark::daemon::nap(Duration::from_millis(50));
    }
    let after = |s: &str| page.split(s).nth(1).unwrap_or_default().to_string();
    let port = after("http://127.0.0.1:");
    let port = port.split('/').next().unwrap().parse().unwrap_or(0);
    let token = after("#token=");
    let token = token.split('"').next().unwrap();
    let headers = [("X-Hall-Token", token)];
    let (code, repos) = match port {
        0 => (0, page.clone()),
        port => http(port, "GET", "/api/repos", &headers, ""),
    };
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(code, 200, "{repos}");
    assert!(repos.contains("\"welcome\":true"), "{repos}");
}

/// No JS harness: pin what makes the page do its part.
#[test]
fn the_page_asks_shows_progress_and_the_stories() {
    let js = include_str!("../src/web/assets/app.js");
    for needle in [
        // Opened with no project, or with the first one not built yet.
        "if (!S.repo || (S.opened && r.welcome)) history.replaceState(null, '', '#/welcome');",
        "name=\"name\"",
        "name=\"brief\"",
        "await api('/api/welcome', { name: f.get('name'), brief: f.get('brief') })",
        "await api('/api/welcome', { retry: true })",
        // Only this state is read again, slowly, and only while it works.
        "const WELCOME_EVERY = 3000;",
        "if (WORKING.has((S.welcome || {}).state) && Date.now() - S.lastTick >= WELCOME_EVERY) draw(true);",
        "role=\"status\"",
        "role=\"alert\"",
        "w.plan.stories.map(",
        // A reload after Welcome is over leads to the board.
        "else if (r.welcome === false && route()[0] === 'welcome') history.replaceState(null, '', '#/floor');",
        // What is said about building follows what was applied.
        "w.plan.state === 'applied' ?",
        "(w.plan.applied || []).length ?",
        "s.question.answer",
        // Questions, replanning and applying on Welcome.
        "answerForm(s.question, { note: 'recommended', rows: 2 })",
        "data-welcome-replan=",
        "data-welcome-apply=",
        "location.hash = '#/floor';",
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
}

#[test]
fn questions_can_be_answered_reloaded_and_update_the_plan() {
    let env = env();
    let web = serve(&env, questioned(&[]));
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    let v = wait_for(&web, "planned");
    let q = &v["plan"]["stories"][2]["question"];
    assert_eq!(q["text"], "By link or by email?", "{v}");
    assert_eq!(q["options"], json!(["Link", "Email"]), "{v}");
    assert_eq!(q["default"], "Link", "{v}");
    assert_eq!(q["answer"], Value::Null, "{v}");
    assert!(!v["plan"]["held"].as_array().unwrap().is_empty(), "{v}");
    let qid = q["qid"].as_str().unwrap().to_string();
    let repo = p(&root(&env).join("box"));

    // Reloading while questions are open shows the same and runs nothing.
    let calls = env.fake_calls().len();
    assert_eq!(ask(&web), v);
    let again = start_in(&env, &env.root, &[]);
    assert_eq!(ask(&again), v);
    assert_eq!(env.fake_calls().len(), calls);

    // Answer through /api/run, reload, then update the plan through /api/run.
    let (code, r) = web.run(&repo, &["answer", &qid, "--", "Email"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    assert_eq!(r["reply"]["answer"], "Email", "{r}");
    let answered = ask(&web);
    assert_eq!(answered["state"], "planned", "{answered}");
    let q = &answered["plan"]["stories"][2]["question"];
    assert_eq!(q["answer"], "Email", "{answered}");
    assert_eq!(env.fake_calls().len(), calls);

    let (code, r) = web.run(&repo, &["plan", "again", "P-0001"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    let updated = ask(&web);
    assert_eq!(updated["state"], "planned", "{updated}");
    assert!(updated["plan"].get("held").is_none(), "{updated}");
    let story = &updated["plan"]["stories"][2];
    assert_eq!(story["title"], "Share by email");
    assert_eq!(story["criteria"], json!(["Share by email works"]));
    assert!(story.get("question").is_none(), "{updated}");
    let after = env.fake_calls().len();
    assert_eq!(after, calls + 2);

    // Repeating plan again starts no second run.
    let (code, r) = web.run(&repo, &["plan", "again", "P-0001"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    assert_eq!(env.fake_calls().len(), after);
}

#[cfg(unix)]
#[test]
fn reloading_while_the_plan_is_updating_shows_it_and_starts_no_second_run() {
    let env = env();
    let go = env.root.join("go");
    let wait = format!("while [ ! -f '{}' ]; do sleep 0.05; done", p(&go));
    let web = serve(&env, questioned(&[&wait]));
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    let v = wait_for(&web, "planned");
    let question = &v["plan"]["stories"][2]["question"];
    let qid = question["qid"].as_str().unwrap().to_string();
    let repo = p(&root(&env).join("box"));
    let (code, r) = web.run(&repo, &["answer", &qid, "--", "Email"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");

    std::thread::scope(|s| {
        let replan = s.spawn(|| web.run(&repo, &["plan", "again", "P-0001"]));
        let updating = wait_for(&web, "replanning");
        let q = &updating["plan"]["stories"][2]["question"];
        assert_eq!(q["answer"], "Email", "{updating}");
        let stories = updating["plan"]["stories"].as_array().unwrap();
        assert_eq!(stories.len(), 3);
        assert!(opens_on_welcome(&web));

        // Another hall web sees the same updating plan and starts no second run.
        let again = start_in(&env, &env.root, &[]);
        assert_eq!(ask(&again), updating);
        let (code, dup) = web.run(&repo, &["plan", "again", "P-0001"]);
        assert_eq!(code, 200, "{dup}");
        assert_ne!(dup["exit"], 0, "{dup}");
        assert_eq!(dup["reply"]["error"]["code"], "WRONG_STATE", "{dup}");
        let retry = post(&web, json!({ "retry": true })).1;
        assert_eq!(retry["state"], "replanning");

        std::fs::write(&go, "").unwrap();
        let (code, r) = replan.join().unwrap();
        assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    });

    let updated = wait_for(&web, "planned");
    assert!(updated["plan"].get("held").is_none(), "{updated}");
    let story = &updated["plan"]["stories"][2];
    assert_eq!(story["title"], "Share by email");
    assert_eq!(env.fake_calls().len(), 4, "no second replan run");
}

#[test]
fn applying_a_plan_through_the_web_runs_once_even_concurrently() {
    let env = env();
    let web = serve(&env, steps(&[]));
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    wait_for(&web, "planned");
    let repo = p(&root(&env).join("box"));

    let (a, b) = std::thread::scope(|s| {
        let first = s.spawn(|| web.run(&repo, &["plan", "apply", "P-0001"]));
        let second = s.spawn(|| web.run(&repo, &["plan", "apply", "P-0001"]));
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_eq!((a.0, a.1["exit"].as_i64()), (200, Some(0)), "{a:?}");
    assert_eq!((b.0, b.1["exit"].as_i64()), (200, Some(0)), "{b:?}");
    let c1 = a.1["reply"]["changed"].as_bool();
    let c2 = b.1["reply"]["changed"].as_bool();
    assert_ne!(c1, c2, "{a:?} {b:?}");
    assert!(c1 == Some(true) || c2 == Some(true), "{a:?} {b:?}");

    let (code, third) = web.run(&repo, &["plan", "apply", "P-0001"]);
    assert_eq!((code, third["exit"].as_i64()), (200, Some(0)), "{third}");
    assert_eq!(third["reply"]["changed"], false, "{third}");

    let (code, list) = web.run(&repo, &["status", "--open"]);
    assert_eq!((code, list["exit"].as_i64()), (200, Some(0)), "{list}");
    let items = list["reply"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{list}");
    assert!(!opens_on_welcome(&web));
}

#[test]
fn welcome_to_an_accepted_story_uses_only_the_web_api() {
    let env = env();
    let smoke = if cfg!(windows) {
        "tests\\smoke.test.cmd"
    } else {
        "sh tests/smoke.test.sh"
    };
    let config = format!(
        "base = \"main\"\nbuilder = true\ngates = [{}]\n\n[sandbox]\ndomains = []\n",
        json!(smoke)
    );
    let mut steps = questioned(&[]);
    steps.as_array_mut().unwrap().extend([
        json!({"role": "architect", "structured": {
            "stack": "HTML", "note": "A static recipe site.", "registries": []
        }}),
        json!({
            "role": "builder",
            "files": {
                "app.txt": "hello\n",
                "tests/smoke.test.sh": "git grep -q hello -- app.txt && echo ok 1 - app\n",
                "tests/smoke.test.cmd": "@git grep -q hello -- app.txt && echo ok 1 - app\n",
                ".hallmark.toml": config,
            },
            "run": [
                "git add -A",
                "git commit -qm \"feat: start the app\"",
                "{hall} propose-ready --allow-foundation-gates --summary Built. --tested \"It starts.\""
            ]
        }),
        json!({"role": "reviewer", "structured": {
            "summary": "Looks good.", "findings": [], "prior": [], "learnings": []
        }}),
    ]);
    let runner = format!("fake:{}", env.script(steps).display());
    // Advance only the workers' clock past the Builder's one-minute grace period.
    let now = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5);
    let web = start_in(
        &env,
        &env.root,
        &[
            ("HALL_RUNNER", &runner),
            ("HALL_WORKER_NOW", &now.to_string()),
            ("HALL_DAEMON_POLL", "200ms"),
            ("HALL_DAEMON_SERVICE_DRY", "1"),
        ],
    );
    post(&web, json!({ "name": "box", "brief": BRIEF }));
    let v = wait_for(&web, "planned");
    let dir = root(&env).join("box");
    let repo = p(&dir);
    let question = &v["plan"]["stories"][2]["question"];
    let qid = question["qid"].as_str().unwrap().to_string();

    // Every human step goes through hall web, including starting the daemon.
    let (code, r) = web.run(&repo, &["answer", &qid, "--", "Email"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    let (code, r) = web.run(&repo, &["plan", "again", "P-0001"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    let (code, r) = web.run(&repo, &["plan", "apply", "P-0001"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    assert_eq!(r["reply"]["changed"], true, "{r}");
    assert!(!opens_on_welcome(&web));

    let (code, r) = web.run(&repo, &["status", "--open"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    let id = r["reply"]["items"][0]["id"].as_str().unwrap().to_string();

    let (code, r) = web.run(&repo, &["start", &id]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    let (code, r) = web.run(&repo, &["daemon", "start"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    let mut consented = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        let (_, history) = web.run(&repo, &["history"]);
        if history["reply"]["items"][0]["delivered"] == "merged" {
            break;
        }
        // Native Windows has no command sandbox, so the foundation Builder is
        // held for a person to allow its gates before review (ADR 0080).
        if cfg!(windows) && !consented {
            let (_, status) = web.run(&repo, &["status", &id]);
            if let Some(cmd) = status["reply"]["hold"]["reason"]
                .as_str()
                .and_then(hallmark::architect::consent_command)
            {
                let args: Vec<&str> = cmd
                    .strip_prefix("hall ")
                    .unwrap()
                    .split_whitespace()
                    .collect();
                let r = env.hall(&dir, &args);
                assert_eq!(r.code, 0, "{}", r.stdout);
                consented = true;
            }
        }
        hallmark::daemon::nap(Duration::from_millis(200));
    }
    let (code, stopped) = web.run(&repo, &["daemon", "stop"]);
    assert_eq!(
        (code, stopped["exit"].as_i64()),
        (200, Some(0)),
        "{stopped}"
    );
    assert_eq!(r["reply"]["running"], true, "{r}");
    let calls = env.fake_calls();
    assert!(calls.iter().any(|c| c["role"] == "builder"), "{calls:?}");
    assert!(calls.iter().any(|c| c["role"] == "reviewer"), "{calls:?}");
    // Git for Windows checks the merged file out with CRLF line endings.
    let app = std::fs::read_to_string(dir.join("app.txt")).unwrap();
    assert_eq!(app.lines().collect::<Vec<_>>(), ["hello"]);

    let (code, r) = web.run(&repo, &["history"]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    assert_eq!(r["reply"]["items"][0]["id"], id, "{r}");
    assert_eq!(r["reply"]["items"][0]["delivered"], "merged", "{r}");

    let (code, r) = web.run(&repo, &["accept", &id]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    assert_eq!(r["reply"]["changed"], true, "{r}");
    let (code, r) = web.run(&repo, &["status", &id]);
    assert_eq!((code, r["exit"].as_i64()), (200, Some(0)), "{r}");
    assert!(r["reply"]["accepted"]["at"].is_string(), "{r}");
}

fn run_node(args: &[&str]) {
    let result = std::process::Command::new("node").args(args).output();
    if let Err(e) = &result
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return;
    }
    let output = result.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn welcome_page_actions() {
    run_node(&["tests/welcome.js"]);
}

#[test]
fn the_welcome_page_renders_questions_updates_and_applies() {
    let js = include_str!("../src/web/assets/app.js");
    let section = |a: &str, b: &str| js.split_once(a).unwrap().1.split_once(b).unwrap().0;
    let script = format!(
        "const esc = (s) => String(s ?? '').replace(/[&<>\"']/g, (c) => ({{'&':'&amp;','<':'&lt;','>':'&gt;','\"':'&quot;',\"'\":'&#39;'}}[c]));\n\
         const WEB{}\n\
         function split{}\n\
         function said{}\n\
         function answerForm{}\n\
         const WORKING{}\n{}",
        section("const WEB", "// Readers:"),
        section("function split", "function toast"),
        section("function said", "// Runs an offered"),
        section("function answerForm", "async function explain"),
        section("const WORKING", "async function sendWelcome"),
        r#"
const assert = require('node:assert/strict');
const S = { welcome: null, replanning: null, applying: false };
const location = { hash: '#/welcome' };
const calls = [];
let pendingApply = null;
const errorOf = (r) => (r && r.reply && r.reply.error) || null;
const toast = () => {};
const route = () => (location.hash.replace(/^#\/?/, '') || 'floor').split('/');
const draws = [];
const draw = async (auto) => { draws.push(auto); };
const sidebar = () => {};
const hall = async (args) => {
  calls.push(args);
  if (args[0] === 'plan' && args[1] === 'apply') {
    return new Promise((res) => { pendingApply = () => res({ exit: 0, reply: { changed: true, plan: { id: args[2] } } }); });
  }
  return { exit: 0, reply: { ok: true } };
};
const run = async (_cmd, opts) => hall(opts.args);

assert.equal(runnable('hall plan apply P-0001'), true);
assert.equal(runnable('hall plan again P-0001'), true);
assert.equal(runnable('hall plan prioritize H-0001 now'), true);
assert.equal(runnable('hall plan P-0001'), false);
assert.equal(runnable('hall plan --open'), false);
assert.equal(said({ changed: true, plan: { id: 'P-0001' } }), 'Applied P-0001');
assert.equal(said({ changed: false, plan: { id: 'P-0001' } }), 'P-0001 was already applied');

const openPlan = {
  state: 'planned',
  plan: {
    id: 'P-0001',
    state: 'proposed',
    held: [{ decision: 2, questions: ['Q-1'] }],
    stories: [
      { n: 1, title: 'Foundation', criteria: ['Boots'] },
      { n: 2, title: 'Share', criteria: [], question: { qid: 'Q-1', text: 'By link or by email?', options: ['Link', 'Email'], default: 'Link', answer: null } },
    ],
  },
};
const htmlOpen = welcomePlan(openPlan);
assert(htmlOpen.includes('By link or by email?'));
assert(htmlOpen.includes('data-answer="Link"'));
assert(htmlOpen.includes('data-answer="Email"'));
assert(htmlOpen.includes('>recommended<'));
assert(htmlOpen.includes('data-form="answer" data-key="answer-Q-1"'));
assert(!htmlOpen.includes('data-welcome-apply'));

// A recommended answer to a question without options is still shown.
const [foundation, share] = openPlan.plan.stories;
const freeText = { ...share, question: { qid: 'Q-1', text: 'What name?', default: 'Recipe box', answer: null } };
const htmlFree = welcomePlan({ ...openPlan, plan: { ...openPlan.plan, stories: [foundation, freeText] } });
assert(htmlFree.includes('Recommended: Recipe box'));
assert(htmlFree.includes('data-form="answer" data-key="answer-Q-1"'));
assert(!htmlFree.includes('data-answer='));

const updatingPlan = {
  state: 'replanning',
  plan: {
    id: 'P-0001',
    state: 'proposed',
    held: [{ decision: 2, questions: ['Q-1'] }],
    stories: [
      { n: 1, title: 'Foundation', criteria: ['Boots'] },
      { n: 2, title: 'Share', criteria: [], question: { qid: 'Q-1', text: 'By link or by email?', options: ['Link', 'Email'], default: 'Link', answer: 'Email' } },
    ],
  },
};
const htmlUpdating = welcomePlan(updatingPlan);
assert(htmlUpdating.includes('role="status"'));
assert(htmlUpdating.includes('Updating the plan with your answers'));
assert(htmlUpdating.includes('By link or by email?'));
assert(htmlUpdating.includes('Email'));
assert(!htmlUpdating.includes('data-welcome-apply'));
assert(WORKING.has('replanning'));

const readyPlan = {
  state: 'planned',
  plan: {
    id: 'P-0001',
    state: 'proposed',
    held: [],
    stories: [
      { n: 1, title: 'Foundation', criteria: ['Boots'] },
      { n: 2, title: 'Share by email', criteria: ['Sends email'] },
    ],
  },
};
const htmlReady = welcomePlan(readyPlan);
assert(htmlReady.includes('data-welcome-apply="P-0001"'));

(async () => {
  S.repo = '/a';

  // Redrawing after an answer keeps what is typed for the other questions.
  S.welcome = { ...openPlan, path: S.repo };
  await submitAnswer('Q-1', 'Email', null, true);
  await submitAnswer('Q-1', 'Email', null, false);
  assert.deepEqual(draws, [true, true]);
  calls.length = 0;

  S.welcome = { ...readyPlan, path: S.repo };
  const first = applyWelcome('P-0001', null);
  const second = applyWelcome('P-0001', null);
  assert.equal(calls.length, 1);
  pendingApply();
  await Promise.all([first, second]);
  assert.equal(location.hash, '#/floor');
})().catch((e) => { console.error(e); process.exitCode = 1; });
"#
    );
    run_node(&["-e", &script]);
}
