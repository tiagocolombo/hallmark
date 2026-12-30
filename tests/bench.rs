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
fn an_idea_becomes_an_accepted_story_and_the_report_is_scored() {
    let env = Env::initialized();
    let r = run(&env, &script());
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["scenario"], "idea-to-story");
    assert_eq!(r.json["passed"], true);
    assert!(r.json.get("stopped").is_none(), "{}", r.stdout);
    assert_eq!(r.json["checks"].as_array().unwrap().len(), 8);
    assert_eq!(failed(&r), Vec::<&str>::new(), "{}", r.stdout);
    // Every one of the script's runs, from the journal.
    let cost = r.json["cost_usd"].as_f64().unwrap();
    assert!((cost - 0.61).abs() < 1e-9, "{cost}");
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
                {"name": "the link needs no account", "passed": true},
                {"name": "the foundation is merged", "passed": true},
                {"name": "a story is accepted", "passed": true}
            ],
            "cost_usd": cost, "wall_ms": wall, "stepped_in": 0,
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
                 "why": "no item says any of: no account | without an account | without signing in | without logging in | not signed in | signed out"},
                {"name": "the foundation is merged", "passed": true},
                {"name": "a story is accepted", "passed": true}
            ],
            "cost_usd": r.json["cost_usd"].as_f64().unwrap(), "wall_ms": r.json["wall_ms"].as_u64().unwrap(), "stepped_in": 0,
            "next": ["hall bench --scenario idea-to-story", "hall help --json"]
        })
    );
}

#[test]
fn a_run_that_stops_early_names_the_step() {
    let env = Env::initialized();
    let mut s = script();
    // The Product Manager's run is paid for, and the Lead's has no answer.
    s["steps"].as_array_mut().unwrap().truncate(1);
    let r = run(&env, &s);
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["passed"], false);
    assert_eq!(r.json["stopped"]["step"], "plan");
    assert!(!r.json["stopped"]["why"].as_str().unwrap().is_empty());
    // Nothing was made, so no check passes, and the report is still whole.
    assert_eq!(failed(&r).len(), 8, "{}", r.stdout);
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
fn an_unanswered_question_fails_even_when_every_check_on_the_plan_passes() {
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
    // The plan's six pass; what comes after the plan never started.
    assert_eq!(r.json["checks"].as_array().unwrap().len(), 8);
    assert_eq!(
        failed(&r),
        ["the foundation is merged", "a story is accepted"]
    );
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

/// Takes the last `n` steps of `role` out of the script.
fn without(script: &mut Value, role: &str, n: usize) {
    let steps = script["steps"].as_array_mut().unwrap();
    for _ in 0..n {
        let i = steps.iter().rposition(|s| s["role"] == role).unwrap();
        steps.remove(i);
    }
}

/// A run that fails twice holds its item for a person, who isn't there.
#[test]
fn a_stop_after_the_plan_names_the_item_and_the_step() {
    for (role, n, step) in [
        ("architect", 1, "foundation build"),
        ("reviewer", 2, "foundation review"),
        ("builder", 1, "story build"),
        ("reviewer", 1, "story review"),
    ] {
        let env = Env::initialized();
        let mut s = script();
        without(&mut s, role, n);
        let r = run(&env, &s);
        assert_eq!(r.code, 6, "{}", r.stdout);
        assert_eq!(r.json["stopped"]["step"], step, "{}", r.stdout);
        let why = r.json["stopped"]["why"].as_str().unwrap();
        assert!(why.contains("no step left for role"), "{why}");
        assert_eq!(r.json["stepped_in"], 1, "{}", r.stdout);
        let failed = failed(&r);
        assert!(failed.contains(&"a story is accepted"), "{failed:?}");
        assert_eq!(
            failed.contains(&"the foundation is merged"),
            step.starts_with("foundation")
        );
    }
}

#[test]
fn a_failed_build_is_tried_again_and_counts_towards_cost() {
    let env = Env::initialized();
    let mut s = script();
    let broken = json!({"role": "builder", "fail": "error", "cost_usd": 0.07});
    s["steps"].as_array_mut().unwrap().insert(3, broken);
    let r = run(&env, &s);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["stepped_in"], 0);
    let cost = r.json["cost_usd"].as_f64().unwrap();
    assert!((cost - (0.61 + 0.07)).abs() < 1e-9, "{cost}");
}

/// A `claude` that leaves a file behind and answers with a paid run that
/// has no plan in it.
#[cfg(unix)]
fn paid_claude(env: &Env) -> PathBuf {
    claude_answering(env, Value::Null)
}

/// [`paid_claude`], whose every run gives `structured` as its answer.
#[cfg(unix)]
fn claude_answering(env: &Env, structured: Value) -> PathBuf {
    let mut answer = json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "no plan",
        "session_id": "s", "num_turns": 1, "duration_ms": 5, "total_cost_usd": 0.4,
        "modelUsage": {"claude-haiku-5-5": {
            "inputTokens": 10, "outputTokens": 10, "cacheReadInputTokens": 0,
            "cacheCreationInputTokens": 0, "costUSD": 0.4, "costBasis": "list"
        }}
    });
    if !structured.is_null() {
        answer["structured_output"] = structured;
    }
    std::fs::write(env.root.join("paid-claude.json"), answer.to_string()).unwrap();
    let bin = env.root.join("paid-claude");
    executable(
        &bin,
        "#!/bin/sh\ncat > /dev/null\necho ran >> \"$0.ran\"\ncat \"$0.json\"\n",
    );
    bin
}

#[cfg(unix)]
fn executable(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// `hall bench --engine claude` as a person runs it, on that `claude`.
#[cfg(unix)]
fn on_claude(env: &Env, bin: &Path) -> Command {
    let mut c = command(env, None);
    c.args(["--engine", "claude"])
        .env("HALL_CLAUDE", bin)
        .env_remove("CI");
    c
}

#[cfg(unix)]
#[test]
fn real_claude_runs_only_when_asked_and_under_the_review_budget() {
    let env = Env::initialized();
    let bin = paid_claude(&env);
    let ran = || std::fs::read_to_string(env.root.join("paid-claude.ran")).unwrap_or_default();
    let config = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let capped = format!("{text}\n[budget.review]\ndaily = \"$0.3\"\n");
    std::fs::write(&config, capped).unwrap();

    // Without the option, nothing real starts.
    let r = reply(command(&env, None).env("HALL_CLAUDE", &bin));
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(ran(), "");

    let r = reply(&mut on_claude(&env, &bin));
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["stopped"]["step"], "plan", "{}", r.stdout);
    let runs = ran().lines().count();
    assert!(runs > 0);
    let spent = runs as f64 * 0.4;
    let cost = r.json["cost_usd"].as_f64().unwrap();
    assert!((cost - spent).abs() < 1e-9, "{cost}");

    // It is in the person's own journal, in the reviewer's room.
    let journal = env.repo_journal();
    let usage: Vec<&Value> = journal.iter().filter(|e| e["event"] == "usage").collect();
    let booked: f64 = usage.iter().map(|u| u["cost_usd"].as_f64().unwrap()).sum();
    assert!((booked - spent).abs() < 1e-9, "{booked}");
    for u in usage {
        assert_eq!(u["role"], "bench");
        assert_eq!(u["room"], "assay");
    }

    // That spent the review budget, so the next one starts no run.
    let r = reply(&mut on_claude(&env, &bin));
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["stopped"]["step"], "create", "{}", r.stdout);
    let why = r.json["stopped"]["why"].as_str().unwrap();
    assert!(why.contains("daily cap"), "{why}");
    assert_eq!(ran().lines().count(), runs);
    assert_eq!(r.json["cost_usd"], 0.0);
}

/// Making the project runs the Product Manager and then the Lead, in one
/// command: the cap that the first one reaches stops the second.
#[cfg(unix)]
#[test]
fn a_cap_reached_within_a_command_stops_its_next_run() {
    let env = Env::initialized();
    let bin = claude_answering(&env, script()["steps"][0]["structured"].clone());
    let ran = || {
        let ran = std::fs::read_to_string(env.root.join("paid-claude.ran")).unwrap();
        ran.lines().count()
    };
    let config = env.repo.join(".hallmark.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    let capped = |usd: &str| {
        let text = format!("{text}\n[budget.review]\ndaily = \"${usd}\"\n");
        std::fs::write(&config, text).unwrap();
    };
    capped("0.3");
    let r = reply(&mut on_claude(&env, &bin));
    assert_eq!(r.code, 6, "{}", r.stdout);
    assert_eq!(r.json["stopped"]["step"], "plan", "{}", r.stdout);
    let why = r.json["stopped"]["why"].as_str().unwrap();
    assert!(why.contains("$0.40 of $0.30"), "{why}");
    assert_eq!(ran(), 1);
    let journal = env.repo_journal();
    let usage: Vec<&Value> = journal.iter().filter(|e| e["event"] == "usage").collect();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0]["cost_usd"], 0.4);

    // With room for it, the Lead does run after that answer.
    capped("5");
    reply(&mut on_claude(&env, &bin));
    assert!(ran() > 2);
}

/// `[tools] claude` is in the person's settings, which the bench's own home
/// doesn't have.
#[cfg(unix)]
#[test]
fn the_configured_claude_is_the_one_that_runs() {
    let env = Env::initialized();
    let bin = paid_claude(&env);
    let config = format!("[tools]\nclaude = '{}'\n", bin.display());
    std::fs::write(env.home.join("config.toml"), config).unwrap();
    // Another one is first on PATH, so that no real one can ever answer.
    let dir = env.root.join("bin");
    std::fs::create_dir(&dir).unwrap();
    executable(&dir.join("claude"), "#!/bin/sh\ntouch \"$0.ran\"\n");
    let path = std::env::var_os("PATH").unwrap();
    let dirs = std::iter::once(dir.clone()).chain(std::env::split_paths(&path));
    let r = reply(
        on_claude(&env, &bin)
            .env_remove("HALL_CLAUDE")
            .env("PATH", std::env::join_paths(dirs).unwrap()),
    );
    assert_eq!(r.json["stopped"]["step"], "plan", "{}", r.stdout);
    assert!(env.root.join("paid-claude.ran").exists(), "{}", r.stdout);
    assert!(!dir.join("claude.ran").exists());
}

#[cfg(unix)]
#[test]
fn ci_and_the_loops_own_runs_never_start_real_claude() {
    let env = Env::initialized();
    let bin = paid_claude(&env);
    let fake = format!("fake:{}", fixture().display());
    for (k, v, code) in [
        ("CI", "true", 5),
        ("HALL_HEADLESS", "1", 5),
        ("HALL_RUNNER", fake.as_str(), 2),
    ] {
        let r = reply(on_claude(&env, &bin).env(k, v));
        assert_eq!(r.code, code, "{k}: {}", r.stdout);
        assert!(!env.root.join("paid-claude.ran").exists(), "{k}");
    }
}
