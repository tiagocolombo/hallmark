//! `hall config` and `hall setup --interactive`'s terminal check
//! (docs/decisions/0033).

use crate::common::Env;
use insta::assert_json_snapshot;
use serde_json::Value;

fn entry(r: &crate::common::Reply) -> &Value {
    &r.json["entries"][0]
}

#[test]
fn set_get_unset_keep_the_file_and_are_idempotent() {
    let env = Env::initialized();
    let file = env.repo.join(".hallmark.toml");

    let r = env.hall(&env.repo, &["config", "set", "budget.daily", "4M"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert_eq!(entry(&r)["value"], "4M");
    assert_eq!(entry(&r)["source"], "repo");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("daily = \"4M\""), "{text}");
    assert!(text.contains("# Hallmark settings for this repository."));

    let again = env.hall(&env.repo, &["config", "set", "budget.daily", "4M"]);
    assert_eq!(again.json["changed"], false);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

    let r = env.hall(
        &env.repo,
        &["config", "set", "gates", "make test", "make lint"],
    );
    assert_eq!(
        entry(&r)["value"],
        serde_json::json!(["make test", "make lint"])
    );
    // A gate with its own time limit is an inline table among the strings.
    let r = env.hall(
        &env.repo,
        &[
            "config",
            "set",
            "gates",
            r#"[{ cmd = "make test", timeout = "40m" }, "make lint"]"#,
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(
        entry(&r)["value"],
        serde_json::json!([{ "cmd": "make test", "timeout": "40m" }, "make lint"])
    );
    let r = env.hall(&env.repo, &["config", "set", "gates_timeout", "30m"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], "30m");
    let r = env.hall(
        &env.repo,
        &["config", "set", "claude_args", "--", "--verbose"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], serde_json::json!(["--verbose"]));

    let r = env.hall(&env.repo, &["config", "get", "budget.daily"]);
    assert_eq!(entry(&r)["value"], "4M");
    let r = env.hall(&env.repo, &["config", "unset", "budget.daily"]);
    assert_eq!(r.json["changed"], true);
    assert_eq!(entry(&r)["source"], "default");
    // Unset is the default cap, not no cap.
    assert_eq!(entry(&r)["value"], "4M");
}

#[test]
fn sweep_branches_is_off_until_you_turn_it_on() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["config", "get", "sweep_branches"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], false);
    assert_eq!(entry(&r)["source"], "default");

    let r = env.hall(&env.repo, &["config", "set", "sweep_branches", "true"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], true);
    let text = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert!(text.contains("sweep_branches = true"), "{text}");
}

#[test]
fn budgets_cap_by_default_and_none_turns_a_cap_off() {
    let env = Env::initialized();
    for (key, value) in [
        ("budget.per_item", "800k"),
        ("budget.daily", "4M"),
        ("max_check_failures", "3"),
    ] {
        let r = env.hall(&env.repo, &["config", "get", key]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        assert_eq!(entry(&r)["source"], "default", "{key}");
        assert_eq!(entry(&r)["value"].to_string().trim_matches('"'), value);
    }
    let r = env.hall(&env.repo, &["config", "set", "budget.per_item", "none"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], "none");
    assert_eq!(entry(&r)["source"], "repo");
    let r = env.hall(&env.repo, &["budget"]);
    let item = r.json["caps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "budget.per_item")
        .unwrap()
        .clone();
    assert!(item["limit_tokens"].is_null(), "{item}");

    // `hall budget --set daily=none` writes "none": removing the key would
    // bring the default back.
    let r = env.hall(&env.repo, &["budget", "--set", "daily=none"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let text = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert!(text.contains("daily = \"none\""), "{text}");
    let r = env.hall(&env.repo, &["config", "get", "budget.daily"]);
    assert_eq!(entry(&r)["value"], "none");

    // The other key through each door.
    let r = env.hall(&env.repo, &["config", "set", "budget.daily", "none"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], "none");
    let r = env.hall(&env.repo, &["budget", "--set", "per_item=none"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let text = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert!(text.contains("per_item = \"none\""), "{text}");
    let r = env.hall(&env.repo, &["budget"]);
    let item = r.json["caps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "budget.per_item")
        .unwrap()
        .clone();
    assert!(item["limit_tokens"].is_null(), "{item}");

    // A role cap has no "none": the hint says how to remove it instead.
    let r = env.hall(&env.repo, &["config", "set", "budget.review.daily", "none"]);
    assert_ne!(r.code, 0, "{}", r.stdout);
    let msg = r.json["error"]["message"].as_str().unwrap().to_string();
    assert!(
        msg.contains("hall config unset budget.review.daily"),
        "{msg}"
    );
    assert!(!msg.contains("or none"), "{msg}");
    let r = env.hall(&env.repo, &["config", "set", "budget.daily", "lots"]);
    assert_ne!(r.code, 0, "{}", r.stdout);
    let msg = r.json["error"]["message"].as_str().unwrap().to_string();
    assert!(msg.contains("or none"), "{msg}");
}

/// A per-run cap that isn't set shows its role's default; "none" lifts it.
#[test]
fn per_run_caps_show_their_defaults_and_take_none() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["config", "get", "budget.review.max_usd"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], 6.0);
    assert_eq!(entry(&r)["source"], "default");
    let help = entry(&r)["help"].as_str().unwrap().to_string();
    assert!(help.contains("review 6.00"), "{help}");
    let r = env.hall(&env.repo, &["config", "get", "budget.intake.max_usd"]);
    assert_eq!(entry(&r)["value"], 0.5);

    let r = env.hall(
        &env.repo,
        &["config", "set", "budget.review.max_usd", "none"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], "none");
    assert_eq!(entry(&r)["source"], "repo");
    let text = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert!(text.contains(r#"max_usd = "none""#), "{text}");

    let r = env.hall(&env.repo, &["config", "unset", "budget.review.max_usd"]);
    assert_eq!(entry(&r)["value"], 6.0);
    assert_eq!(entry(&r)["source"], "default");
}

#[test]
fn bad_keys_and_values_are_usage_errors() {
    let env = Env::initialized();
    let before = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    for (args, needle) in [
        (
            vec!["config", "set", "nope", "1"],
            "no Hallmark setting named nope",
        ),
        (vec!["config", "set", "budget", "1"], "budget is a table"),
        (
            vec!["config", "set", "capture.mode", "sometimes"],
            "not one of gate, ask, off",
        ),
        (
            vec!["config", "set", "max_rejects", "many"],
            "not a whole number",
        ),
        (vec!["config", "set", "stuck_after", "30"], "not a duration"),
        (
            vec!["config", "set", "gates_timeout", "40"],
            "not a duration",
        ),
        (
            vec![
                "config",
                "set",
                "gates",
                r#"[{ cmd = "make test", timeout = "40" }]"#,
            ],
            "not a duration",
        ),
        (
            vec!["config", "set", "gates", r#"[{ command = "make test" }]"#],
            "invalid",
        ),
        (vec!["config", "get", "notify"], "notify is a table"),
        (vec!["config", "set", "assay_dir", ""], "assay_dir is empty"),
        (
            vec!["config", "set", "assay_dir", "../{id}"],
            "assay_dir can't use {id}",
        ),
    ] {
        let r = env.hall(&env.repo, &args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.stdout);
        assert_eq!(r.json["error"]["code"], "USAGE");
        let msg = r.json["error"]["message"].as_str().unwrap();
        assert!(msg.contains(needle), "{args:?}: {msg}");
        assert!(!r.json["error"]["next"].as_array().unwrap().is_empty());
    }
    let r = env.hall(&env.repo, &["config", "set", "budget", "1"]);
    assert_eq!(r.json["error"]["next"][0], "hall config list budget");
    let after = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert_eq!(before, after);
}

#[test]
fn assay_dir_defaults_to_next_to_the_main_checkout_and_takes_repo() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["config", "get", "assay_dir"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], "..");
    assert_eq!(entry(&r)["source"], "default");
    let r = env.hall(
        &env.repo,
        &["config", "set", "assay_dir", "../.worktrees/{repo}"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["value"], "../.worktrees/{repo}");
}

#[test]
fn headless_runs_cant_change_settings() {
    let env = Env::initialized();
    let out = env
        .cmd(&env.repo)
        .env("HALL_HEADLESS", "1")
        .args(["config", "set", "capture.mode", "off"])
        .output()
        .unwrap();
    let r = crate::common::reply(out);
    assert_eq!(r.code, 5, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "GATE_DENIED");
    // Reading is fine.
    let out = env
        .cmd(&env.repo)
        .env("HALL_HEADLESS", "1")
        .args(["config", "get", "capture.mode"])
        .output()
        .unwrap();
    assert_eq!(
        crate::common::reply(out).json["entries"][0]["value"],
        "gate"
    );
}

#[test]
fn a_worktree_writes_the_main_checkouts_file() {
    let env = Env::initialized();
    let (_, wt) = env.new_item("anything");
    let r = env.hall(&wt, &["config", "set", "base", "trunk"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let main = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    let mine = std::fs::read_to_string(wt.join(".hallmark.toml")).unwrap();
    assert!(main.contains("\"trunk\""), "{main}");
    assert!(!mine.contains("\"trunk\""), "{mine}");
}

#[test]
fn user_keys_go_to_the_user_config_and_env_wins() {
    let env = Env::new();
    let qmd = env.root.join("my-qmd");
    std::fs::write(&qmd, "").unwrap();
    let qmd = qmd.to_string_lossy().to_string();
    // tools.* lives only in the user config: no --user needed, no repo either.
    let r = env.hall(&env.root, &["config", "set", "tools.qmd", &qmd]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["scope"], "user");
    assert_eq!(entry(&r)["source"], "user");
    let text = std::fs::read_to_string(env.home.join("config.toml")).unwrap();
    assert!(text.contains("[tools]"), "{text}");

    // Tests point HALL_GH at a missing file; the environment wins.
    let r = env.hall(&env.root, &["config", "get", "tools.gh"]);
    assert_eq!(entry(&r)["source"], "env");

    let r = env.hall(
        &env.root,
        &[
            "config",
            "set",
            "--user",
            "notify.quiet_hours",
            "22:00-07:30",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    // Outside a repo, list shows only user keys.
    let r = env.hall(&env.root, &["config", "list"]);
    let scopes: Vec<&str> = r.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["scope"].as_str().unwrap())
        .collect();
    assert!(scopes.iter().all(|s| *s == "user"), "{scopes:?}");
    // Repo keys need a repo.
    let r = env.hall(&env.root, &["config", "set", "base", "trunk"]);
    assert_eq!(r.json["error"]["code"], "NOT_A_REPO");
}

#[test]
fn notify_keys_stay_in_the_user_config_and_a_lone_lens_is_a_list() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["config", "set", "notify.desktop", "false"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(entry(&r)["scope"], "user");
    let repo = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert!(!repo.contains("[notify]"), "{repo}");
    assert!(
        std::fs::read_to_string(env.home.join("config.toml"))
            .unwrap()
            .contains("desktop = false")
    );

    // Once the repo has its own [notify], keys go there, and unset removes
    // the table when it is left empty.
    std::fs::write(
        env.repo.join(".hallmark.toml"),
        format!("{repo}\n[notify]\ndesktop = true\n"),
    )
    .unwrap();
    let r = env.hall(&env.repo, &["config", "get", "notify.desktop"]);
    assert_eq!(entry(&r)["scope"], "repo");
    env.hall(&env.repo, &["config", "unset", "notify.desktop"]);
    let after = std::fs::read_to_string(env.repo.join(".hallmark.toml")).unwrap();
    assert!(!after.contains("[notify]"), "{after}");

    let r = env.hall(&env.repo, &["config", "set", "lenses", "correctness"]);
    assert_eq!(entry(&r)["value"], serde_json::json!(["correctness"]));
    let r = env.hall(&env.repo, &["config", "set", "lenses", "all"]);
    assert_eq!(entry(&r)["value"], "all");
}

/// `[tools]` reaches the programs Hallmark runs, and `HALL_*` still wins.
#[cfg(unix)]
#[test]
fn tools_in_the_user_config_reach_doctor_and_env_overrides() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let script = |name: &str| {
        let p = env.root.join(name);
        std::fs::write(&p, "#!/bin/sh\necho fake 1.0\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p.to_string_lossy().to_string()
    };
    let (gh, claude, other) = (script("my-gh"), script("my-claude"), script("other-gh"));
    env.hall(&env.root, &["config", "set", "tools.gh", &gh]);
    env.hall(&env.root, &["config", "set", "tools.claude", &claude]);

    let doctor = |gh_env: Option<&str>| {
        let mut c = env.cmd(&env.root);
        c.env_remove("HALL_GH").env_remove("HALL_CLAUDE");
        if let Some(v) = gh_env {
            c.env("HALL_GH", v);
        }
        crate::common::reply(c.arg("doctor").output().unwrap()).stdout
    };
    // No variable: the file's path is used.
    let out = doctor(None);
    assert!(out.contains(&gh), "{out}");
    assert!(out.contains("fake 1.0"), "{out}");
    // An empty variable falls through to the file.
    assert!(doctor(Some("")).contains(&gh));
    // A set variable wins.
    let out = doctor(Some(&other));
    assert!(out.contains(&other) && !out.contains(&gh), "{out}");
}

#[test]
fn a_repo_must_be_initialized_to_be_written() {
    let env = Env::new();
    let r = env.hall(&env.repo, &["config", "set", "base", "trunk"]);
    assert_eq!(r.json["error"]["code"], "NOT_INITIALIZED");
    assert_eq!(r.json["error"]["next"][0], "hall init");
}

/// The keys and kinds `hall config` offers: part of the contract.
#[test]
fn every_key_and_kind() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["config", "list"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let keys: Vec<String> = r.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            format!(
                "{} {} {}",
                e["scope"].as_str().unwrap(),
                e["key"].as_str().unwrap(),
                e["kind"].as_str().unwrap()
            )
        })
        .collect();
    assert_json_snapshot!("config_keys", keys);
}

#[test]
fn interactive_setup_needs_a_terminal() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["setup", "--interactive"]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
    assert!(
        r.json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("terminal")
    );
    assert_eq!(r.json["error"]["next"][0], "hall config list");
    let r = env.hall(&env.repo, &["setup", "claude", "--interactive"]);
    assert_eq!(r.code, 2);
}

/// `reviewer` was never read (L2): it is gone from the keys, and a file
/// that still sets it loads, with the key ignored.
#[test]
fn the_old_reviewer_key_is_ignored() {
    let env = Env::initialized();
    let file = env.repo.join(".hallmark.toml");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.insert_str(0, "reviewer = \"my-reviewer\"\n");
    std::fs::write(&file, text).unwrap();

    let r = env.hall(&env.repo, &["config", "list"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let keys: Vec<&str> = r.json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["key"].as_str().unwrap())
        .collect();
    assert!(keys.contains(&"fixer"), "{keys:?}");
    assert!(!keys.contains(&"reviewer"), "{keys:?}");
    assert!(!r.stdout.contains("my-reviewer"), "{}", r.stdout);

    let s = env.hall(&env.repo, &["schema", "config"]);
    assert_eq!(s.code, 0, "{}", s.stdout);
    let props = &s.json["schema"]["properties"];
    assert!(props.get("fixer").is_some(), "{}", s.stdout);
    assert!(props.get("reviewer").is_none(), "{}", s.stdout);
}

#[test]
fn model_settings_follow_claude_codes_catalog() {
    let env = Env::initialized();
    let values = |key: &str| {
        let r = env.hall(&env.repo, &["config", "list", key]);
        entry(&r)["values"].clone()
    };
    let built_in = serde_json::json!(hallmark::models::CLAUDE_CODE);
    assert_eq!(values("budget.review_model"), built_in);

    let dir = env.root.join("claude/cache/model-catalog");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, age: u64, v: Value| {
        let path = dir.join(name);
        std::fs::write(&path, v.to_string()).unwrap();
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        let f = std::fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(t).unwrap();
    };
    let listed = |ids: &[&str]| {
        let all = ["fable", "opus", "sonnet", "haiku"].iter().chain(ids);
        serde_json::json!(all.collect::<Vec<_>>())
    };

    write("floor.json", 0, serde_json::json!({ "version": 1 }));
    std::fs::write(dir.join("broken.json"), "{").unwrap();
    assert_eq!(values("budget.review_model"), built_in);

    write(
        "published.json",
        0,
        serde_json::json!({ "document": { "surfaces": { "cc": { "model_selector_config": [
            { "models": [{ "id": "claude-opus-8" }] },
        ] } } } }),
    );
    assert_eq!(values("budget.review_model"), listed(&["claude-opus-8"]));

    // The account's own catalog wins over the published one, the newest first.
    let account =
        |models: Value| serde_json::json!({ "catalog": { "config": { "models": models } } });
    write(
        "new-cc.json",
        60,
        account(serde_json::json!([
            { "id": "claude-opus-9" },
            { "id": "claude-opus-1", "disabled": true },
        ])),
    );
    write(
        "old-cc.json",
        3600,
        account(serde_json::json!([{ "id": "claude-opus-7" }])),
    );
    assert_eq!(values("budget.review_model"), listed(&["claude-opus-9"]));
    assert_eq!(values("budget.fix.fallback"), listed(&["claude-opus-9"]));
    assert_eq!(values("verify")[0], "off");
    assert_eq!(values("verify")[5], "claude-opus-9");
}

fn write_catalog(dir: &std::path::Path, name: &str, v: Value) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), v.to_string()).unwrap();
}

fn published(id: &str) -> Value {
    serde_json::json!({ "document": { "surfaces": { "cc": { "model_selector_config": [
        { "models": [{ "id": id }] },
    ] } } } })
}

fn models_check(r: &crate::common::Reply) -> Value {
    r.json["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "models")
        .unwrap()
        .clone()
}

#[test]
fn an_account_catalog_with_no_enabled_models_is_skipped() {
    let env = Env::initialized();
    let dir = env.root.join("claude/cache/model-catalog");
    write_catalog(&dir, "published.json", published("claude-opus-8"));
    write_catalog(
        &dir,
        "account.json",
        serde_json::json!({ "catalog": { "config": { "models": [
            { "id": "claude-opus-1", "disabled": true },
        ] } } }),
    );
    let r = env.hall(&env.repo, &["config", "list", "budget.review_model"]);
    let values = entry(&r)["values"].as_array().unwrap().clone();
    assert!(values.contains(&Value::from("claude-opus-8")), "{values:?}");
    assert!(
        !values.contains(&Value::from("claude-opus-1")),
        "{values:?}"
    );
}

#[cfg(unix)]
#[test]
fn the_catalog_is_read_from_dot_claude_in_home_by_default() {
    let env = Env::initialized();
    let home = env.root.join("fake-home");
    write_catalog(
        &home.join(".claude/cache/model-catalog"),
        "account.json",
        serde_json::json!({ "catalog": { "config": { "models": [{ "id": "claude-home-1" }] } } }),
    );
    let run = |args: &[&str]| {
        let mut c = env.std_cmd(&env.repo);
        c.env_remove("CLAUDE_CONFIG_DIR")
            .env("HOME", &home)
            .args(args);
        crate::common::reply(c.output().unwrap())
    };
    let r = run(&["config", "list", "budget.review_model"]);
    let values = entry(&r)["values"].as_array().unwrap().clone();
    assert!(values.contains(&Value::from("claude-home-1")), "{values:?}");

    let check = models_check(&run(&["doctor"]));
    let detail = check["detail"].as_str().unwrap();
    assert!(detail.contains("this account's"), "{detail}");
    // The real file name holds an account ID, and people paste doctor's output.
    assert!(!detail.contains("account.json"), "{detail}");
}

#[test]
fn doctor_says_where_the_model_list_comes_from() {
    let env = Env::initialized();
    let check = models_check(&env.hall(&env.repo, &["doctor"]));
    assert_eq!(check["ok"], true);
    let detail = check["detail"].as_str().unwrap();
    assert!(detail.starts_with("built-in list"), "{detail}");

    let dir = env.root.join("claude/cache/model-catalog");
    write_catalog(&dir, "published.json", published("claude-opus-8"));
    let check = models_check(&env.hall(&env.repo, &["doctor"]));
    let detail = check["detail"].as_str().unwrap();
    assert!(detail.contains("published"), "{detail}");
    assert!(!detail.contains("published.json"), "{detail}");
}
