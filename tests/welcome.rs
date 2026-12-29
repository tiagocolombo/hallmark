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
    ] {
        assert!(js.contains(needle), "app.js lost `{needle}`");
    }
}
