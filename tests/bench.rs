//! `hall bench`: a scenario of the embedded set, run in a throwaway project
//! on the fake runner and scored by code (ADR 0087).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::common::{Env, Reply};
use assert_cmd::Command;
use serde_json::{Value, json};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bench/idea-to-story.json")
}

/// The script of a run that passes, to change one thing in.
fn script() -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture()).unwrap()).unwrap()
}

/// `hall bench` in the person's repository, with a temp dir of its own.
fn command(env: &Env, runner: Option<&str>) -> Command {
    let tmp = env.root.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let mut c = env.cmd(&env.repo);
    c.arg("bench");
    for k in ["TMPDIR", "TMP", "TEMP"] {
        c.env(k, &tmp);
    }
    if let Some(r) = runner {
        c.env("HALL_RUNNER", r);
    }
    c
}

fn reply(c: &mut Command) -> Reply {
    let out = c.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    Reply {
        json: serde_json::from_str(&stdout).unwrap_or(Value::Null),
        code: out.status.code().unwrap_or(-1),
        stdout,
    }
}

fn run(env: &Env, script: &Value) -> Reply {
    let path = env.script(script["steps"].clone());
    reply(&mut command(env, Some(&format!("fake:{}", path.display()))))
}

/// The last story and its decision, taken out of the script.
fn drop_last(script: &mut Value, step: usize, list: &str) {
    let list = &mut script["steps"][step]["structured"][list];
    list.as_array_mut().unwrap().pop();
}

/// The names of the checks that failed.
fn failed(r: &Reply) -> Vec<&str> {
    let checks = r.json["checks"].as_array().unwrap();
    checks
        .iter()
        .filter(|c| c["passed"] == false)
        .map(|c| c["name"].as_str().unwrap())
        .collect()
}

/// Every file and directory under `dir`, with what it holds.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(d) = left.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                left.push(p.clone());
                out.insert(p, None);
            } else {
                let text = std::fs::read(&p).unwrap();
                out.insert(p, Some(text));
            }
        }
    }
    out
}

/// What was made, removed or changed since `before`.
fn changed(before: &BTreeMap<PathBuf, Option<Vec<u8>>>, dir: &Path) -> Vec<PathBuf> {
    let after = tree(dir);
    let mut paths: Vec<PathBuf> = before.keys().chain(after.keys()).cloned().collect();
    paths.sort();
    paths.dedup();
    paths.retain(|p| before.get(p) != after.get(p));
    paths
}

#[test]
fn an_idea_becomes_an_applied_plan_and_the_report_is_scored() {
    let env = Env::initialized();
    let r = run(&env, &script());
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["scenario"], "idea-to-story");
    assert_eq!(r.json["passed"], true);
    assert!(r.json.get("stopped").is_none(), "{}", r.stdout);
    assert_eq!(r.json["checks"].as_array().unwrap().len(), 6);
    assert_eq!(failed(&r), Vec::<&str>::new(), "{}", r.stdout);
    // The script's two runs, from the journal.
    let cost = r.json["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.05).abs() < 1e-9, "{cost}");
    assert_eq!(r.json["stepped_in"], 0);
    let wall = r.json["wall_ms"].as_u64().unwrap();
    assert!(wall > 0 && wall < 60_000, "{wall}");
    assert!(!r.json["next"].as_array().unwrap().is_empty());
    assert_eq!(
        r.json,
        json!({
            "scenario": "idea-to-story", "passed": true,
            "checks": [
                {"name": "every story waits for the foundation", "passed": true},
                {"name": "the backlog has the foundation and at least two stories", "passed": true},
                {"name": "every item has acceptance criteria", "passed": true},
                {"name": "a story lets the family add a recipe", "passed": true},
                {"name": "a story shares a recipe by link", "passed": true},
                {"name": "the link needs no account", "passed": true}
            ],
            "cost_usd": 0.05, "wall_ms": wall, "stepped_in": 0,
            "next": ["hall bench --scenario idea-to-story", "hall help --json"]
        })
    );
}

/// Everything else relies on this: whatever the person's environment names,
/// their projects, registry, settings and repositories stay as they were.
#[test]
fn a_run_leaves_nothing_of_the_person_changed() {
    let env = Env::initialized();
    // Their projects root already has a project by the scenario's name.
    let projects = env.root.join("projects");
    std::fs::create_dir_all(projects.join("recipe-box")).unwrap();
    std::fs::write(projects.join("recipe-box/mine.txt"), "mine").unwrap();
    // In quotes that keep a Windows path as it is.
    let config = format!("[projects]\nroot = '{}'\n", projects.display());
    std::fs::write(env.home.join("config.toml"), config).unwrap();
    // The script is in their repository, and named by a relative path.
    std::fs::copy(fixture(), env.repo.join("script.json")).unwrap();
    let xdg = env.root.join("xdg");
    std::fs::create_dir_all(xdg.join("git")).unwrap();
    std::fs::write(xdg.join("git/ignore"), "*\n").unwrap();
    std::fs::create_dir_all(env.root.join("tmp")).unwrap();
    let before = tree(&env.root);

    let git = env.repo.join(".git");
    // Twice: the script starts from its first step each time.
    for _ in 0..2 {
        // As in an agent's run, in a git hook of their repository.
        let r = reply(
            command(&env, Some("fake:script.json"))
                .env("XDG_CONFIG_HOME", &xdg)
                .env("GIT_DIR", &git)
                .env("GIT_WORK_TREE", &env.repo)
                .env("GIT_COMMON_DIR", &git)
                .env("GIT_INDEX_FILE", git.join("index"))
                .env("GIT_OBJECT_DIRECTORY", git.join("objects"))
                .env("HALL_ACTOR", "fixer")
                .env("HALL_HEADLESS", "1"),
        );
        assert_eq!(r.code, 0, "{}", r.stdout);
        assert_eq!(changed(&before, &env.root), Vec::<PathBuf>::new());
    }
}

#[test]
fn a_failed_check_is_named_and_the_command_fails() {
    let env = Env::initialized();
    // The planners lose the second half of the idea.
    let mut s = script();
    drop_last(&mut s, 0, "stories");
    drop_last(&mut s, 1, "decisions");
    let r = run(&env, &s);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["passed"], false);
    assert!(r.json.get("stopped").is_none(), "{}", r.stdout);
    assert_eq!(
        failed(&r),
        [
            "the backlog has the foundation and at least two stories",
            "a story shares a recipe by link",
            "the link needs no account",
        ]
    );
    let why = r.json["checks"][1]["why"].as_str().unwrap();
    assert!(why.contains('2') && why.contains('3'), "{why}");
    assert_eq!(
        r.json,
        json!({
            "scenario": "idea-to-story", "passed": false,
            "checks": [
                {"name": "every story waits for the foundation", "passed": true},
                {"name": "the backlog has the foundation and at least two stories",
                 "passed": false, "why": "it has 2, not 3 or more"},
                {"name": "every item has acceptance criteria", "passed": true},
                {"name": "a story lets the family add a recipe", "passed": true},
                {"name": "a story shares a recipe by link", "passed": false,
                 "why": "no item says any of: by link | a link | share link | shared link | the link"},
                {"name": "the link needs no account", "passed": false,
                 "why": "no item says any of: no account | without an account | without signing in | without logging in | not signed in | signed out"}
            ],
            "cost_usd": 0.05, "wall_ms": r.json["wall_ms"].as_u64().unwrap(), "stepped_in": 0,
            "next": ["hall bench --scenario idea-to-story", "hall help --json"]
        })
    );
}

#[test]
fn a_run_that_stops_early_names_the_step() {
    let env = Env::initialized();
    let mut s = script();
    // The Product Manager's run is paid for, and the Lead's has no answer.
    s["steps"].as_array_mut().unwrap().pop();
    let r = run(&env, &s);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["passed"], false);
    assert_eq!(r.json["stopped"]["step"], "plan");
    assert!(!r.json["stopped"]["why"].as_str().unwrap().is_empty());
    // Nothing was made, so no check passes, and the report is still whole.
    assert_eq!(failed(&r).len(), 6, "{}", r.stdout);
    assert!(r.json["wall_ms"].as_u64().unwrap() > 0);
    let cost = r.json["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.02).abs() < 1e-9, "{cost}");
}

#[test]
fn a_failed_lead_run_still_counts_towards_cost() {
    let env = Env::initialized();
    let mut s = script();
    s["steps"][1]["fail"] = json!("error");
    s["steps"][1]["cost_usd"] = json!(0.07);
    let r = run(&env, &s);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["stopped"]["step"], "plan");
    let cost = r.json["cost_usd"].as_f64().unwrap();
    assert!((cost - (0.02 + 0.07)).abs() < 1e-9, "{cost}");
}

/// A question is where a person has to step in. Nobody answers it here, so
/// its story isn't made and the scenario stops while applying.
#[test]
fn a_question_counts_as_stepping_in() {
    let env = Env::initialized();
    let mut s = script();
    let story = &mut s["steps"][0]["structured"]["stories"][1];
    story["question"] = json!("How long does a link last?");
    story["criteria"] = json!([]);
    drop_last(&mut s, 1, "decisions");
    let r = run(&env, &s);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["stepped_in"], 1);
    assert_eq!(r.json["stopped"]["step"], "apply");
    let why = r.json["stopped"]["why"].as_str().unwrap();
    assert!(why.contains("How long does a link last?"), "{why}");
}

#[test]
fn an_unanswered_question_fails_even_when_every_check_passes() {
    let env = Env::initialized();
    let mut s = script();
    let stories = s["steps"][0]["structured"]["stories"]
        .as_array_mut()
        .unwrap();
    let mut held = stories[1].clone();
    held["request"] = json!("Let me print a recipe");
    held["title"] = json!("Print a recipe");
    held["criteria"] = json!([]);
    held["question"] = json!("Which paper size?");
    stories.push(held);
    let r = run(&env, &s);
    assert_eq!(r.json["checks"].as_array().unwrap().len(), 6);
    for check in r.json["checks"].as_array().unwrap() {
        assert_eq!(check["passed"], true, "{}", r.stdout);
    }
    assert_eq!(r.json["stopped"]["step"], "apply");
    assert_eq!(r.json["passed"], false);
    assert_eq!(r.code, 6, "{}", r.stdout);
}

#[test]
fn each_question_counts_as_a_separate_intervention() {
    let env = Env::initialized();
    let mut s = script();
    let questions = ["Who can add recipes?", "How long does a link last?"];
    for (i, question) in questions.iter().enumerate() {
        let story = &mut s["steps"][0]["structured"]["stories"][i];
        story["question"] = json!(question);
        story["criteria"] = json!([]);
    }
    s["steps"][1]["structured"]["decisions"] = json!([]);
    let r = run(&env, &s);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["stepped_in"], 2, "{}", r.stdout);
    assert_eq!(r.json["stopped"]["step"], "apply");
    let why = r.json["stopped"]["why"].as_str().unwrap();
    for question in questions {
        assert!(why.contains(question), "{why}");
    }
}

#[test]
fn refuses_file_writes_outside_the_benchmark() {
    let env = Env::initialized();
    let sentinel = env.repo.join("mine.txt");
    std::fs::write(&sentinel, "mine").unwrap();
    let mut s = script();
    s["steps"][0]["files"] = json!({(sentinel.to_str().unwrap()): "changed"});
    let r = run(&env, &s);
    assert_eq!(std::fs::read_to_string(sentinel).unwrap(), "mine");
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
}

#[test]
fn refuses_shell_commands_in_the_fake_script() {
    let env = Env::initialized();
    let sentinel = env.repo.join("mine.txt");
    std::fs::write(&sentinel, "mine").unwrap();
    let mut s = script();
    s["steps"][1]["run"] = json!([format!("echo changed > \"{}\"", sentinel.display())]);
    let r = run(&env, &s);
    assert_eq!(std::fs::read_to_string(sentinel).unwrap(), "mine");
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
}

#[cfg(unix)]
#[test]
fn refuses_a_non_unicode_temp_root_before_starting_claude() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    let env = Env::initialized();
    let tmp = env.root.join(std::ffi::OsStr::from_bytes(b"tmp-\xff"));
    // macOS filesystems can reject the name at mkdir time.
    #[cfg(not(target_os = "macos"))]
    let tmp = {
        std::fs::create_dir(&tmp).unwrap();
        // Only the normalized path exposes the invalid byte.
        let link = env.root.join("linked-tmp");
        std::os::unix::fs::symlink(&tmp, &link).unwrap();
        link
    };
    let bin = env.root.join("claude");
    std::fs::write(&bin, "#!/bin/sh\ntouch \"$0.ran\"\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let dirs = std::iter::once(env.root.clone()).chain(std::env::split_paths(&path));
    let runner = format!("fake:{}", fixture().display());
    let mut cmd = command(&env, Some(&runner));
    cmd.env("TMPDIR", tmp)
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .env_remove("HALL_CLAUDE");
    let before = tree(&env.root);
    let r = reply(&mut cmd);
    assert_eq!(changed(&before, &env.root), Vec::<PathBuf>::new());
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
}

#[test]
fn without_a_fake_runner_it_refuses_and_starts_nothing() {
    let env = Env::initialized();
    std::fs::create_dir_all(env.root.join("tmp")).unwrap();
    std::fs::write(env.root.join("bad.json"), "{}").unwrap();
    // A run of Claude would leave a file behind.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let bin = env.root.join("no-claude-here");
        std::fs::write(&bin, "#!/bin/sh\ntouch \"$0.ran\"\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let before = tree(&env.root);
    let at = |name: &str| format!("fake:{}", env.root.join(name).display());
    let (missing, bad) = (at("nothing.json"), at("bad.json"));
    for runner in [
        None,
        Some("claude"),
        Some("fake:"),
        Some(&missing),
        Some(&bad),
    ] {
        let r = reply(&mut command(&env, runner));
        assert_eq!(r.code, 2, "{runner:?}: {}", r.stdout);
        assert_eq!(r.json["error"]["code"], "USAGE", "{runner:?}");
        let next = r.json["error"]["next"][0].as_str().unwrap();
        assert!(next.contains("HALL_RUNNER=fake:"), "{runner:?}: {next}");
        assert_eq!(changed(&before, &env.root), Vec::<PathBuf>::new());
    }
}

/// The bench runs a copy of the script, and still finds what is beside the
/// original.
#[test]
fn a_fixture_is_read_from_beside_the_script() {
    let env = Env::initialized();
    let mut s = script();
    let answer = json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "done",
        "session_id": "s", "structured_output": s["steps"][0]["structured"],
    });
    std::fs::write(env.root.join("pm.json"), answer.to_string()).unwrap();
    s["steps"][0] = json!({"role": "pm", "fixture": "pm.json"});
    let r = run(&env, &s);
    assert_eq!(r.code, 0, "{}", r.stdout);
}

#[test]
fn a_scenario_is_chosen_by_name() {
    let env = Env::initialized();
    let runner = format!("fake:{}", fixture().display());
    let r = reply(command(&env, Some(&runner)).args(["--scenario", "idea-to-story"]));
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["scenario"], "idea-to-story");
    assert_eq!(r.json["passed"], true);

    let r = reply(command(&env, Some(&runner)).args(["--scenario", "nope"]));
    assert_eq!(r.code, 2, "{}", r.stdout);
    let message = r.json["error"]["message"].as_str().unwrap();
    assert!(message.contains("idea-to-story"), "{message}");
}
