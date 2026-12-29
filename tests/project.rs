//! `hall project`: the project registry (ADR 0080).

use crate::common::{Env, git, p};
use serde_json::{Value, json};

/// An Env whose projects root is inside its temp dir.
fn env() -> Env {
    let env = Env::new();
    std::fs::create_dir_all(&env.home).unwrap();
    std::fs::write(
        env.home.join("config.toml"),
        format!("[projects]\nroot = \"{}\"\n", p(&env.root.join("projects"))),
    )
    .unwrap();
    env
}

fn registry(env: &Env) -> Value {
    serde_json::from_str(&std::fs::read_to_string(env.home.join("repos.json")).unwrap()).unwrap()
}

fn entry(env: &Env, name: &str) -> Value {
    registry(env)["repos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn new_makes_a_project_from_nothing_and_keeps_the_brief() {
    let env = env();
    let brief = "A place to keep family recipes,\nand share them by link.\n";
    let r = env.hall(
        &env.root,
        &["project", "new", "recipe-box", "--brief", brief],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    let dir = env.root.join("projects").join("recipe-box");
    assert_eq!(r.json["project"]["path"], p(&dir));
    assert_eq!(r.json["project"]["origin"], "created");
    assert_eq!(r.json["project"]["target"], "local");
    assert_eq!(r.json["project"]["autopilot"], "autopilot");
    assert_eq!(r.json["project"]["memory"], "local");
    assert_eq!(r.json["project"]["status"], "ok");
    assert!(r.json["next"].as_array().is_some_and(|n| !n.is_empty()));

    // git on main, hall set up, one commit with everything in it.
    assert_eq!(git(&dir, &["branch", "--show-current"]), "main");
    assert!(dir.join(".hallmark.toml").is_file());
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");
    // The brief, verbatim, as the first memory entry.
    let vision = dir.join(".git/hallmark/memory/product/vision.md");
    assert_eq!(std::fs::read_to_string(&vision).unwrap(), brief);
    assert_eq!(r.json["brief"], p(&vision));
    // Registered as created.
    let e = entry(&env, "recipe-box");
    assert_eq!(e["origin"], "created");
    assert!(e["created_at"].is_string());

    // Twice: the same project, nothing touched.
    let again = env.hall(
        &env.root,
        &["project", "new", "recipe-box", "--brief", "other"],
    );
    assert_eq!(again.code, 0, "{}", again.stdout);
    assert_eq!(again.json["changed"], false);
    assert_eq!(again.json["project"]["path"], p(&dir));
    assert_eq!(std::fs::read_to_string(&vision).unwrap(), brief);
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn new_takes_a_path_options_and_a_brief_file_and_refuses_a_full_folder() {
    let env = env();
    let brief = env.root.join("brief.md");
    std::fs::write(&brief, "# Idea\n\nA tiny API.\n").unwrap();
    let r = env.hall(
        &env.root,
        &[
            "project",
            "new",
            "api",
            "--path",
            "elsewhere/api",
            "--brief-file",
            &p(&brief),
            "--autopilot",
            "manual",
            "--memory",
            "repo",
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let dir = env.root.join("elsewhere").join("api");
    assert_eq!(r.json["project"]["path"], p(&dir));
    assert_eq!(r.json["project"]["autopilot"], "manual");
    assert_eq!(r.json["project"]["memory"], "repo");
    assert_eq!(
        std::fs::read_to_string(dir.join(".git/hallmark/memory/product/vision.md")).unwrap(),
        "# Idea\n\nA tiny API.\n"
    );

    // A folder with something in it isn't a new project.
    let full = env.root.join("full");
    std::fs::create_dir_all(&full).unwrap();
    std::fs::write(full.join("notes.txt"), "mine").unwrap();
    let r = env.hall(&env.root, &["project", "new", "full", "--path", &p(&full)]);
    assert_eq!(r.code, 2, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "USAGE");
    assert!(
        r.json["error"]["next"][0]
            .as_str()
            .unwrap()
            .starts_with("hall project add"),
        "{}",
        r.stdout
    );
    assert!(!full.join(".git").exists(), "nothing was done to it");
    // Nor is a bad name, or a name already taken.
    assert_eq!(env.hall(&env.root, &["project", "new", "a/b"]).code, 2);
    assert_eq!(
        env.hall(&env.root, &["project", "new", "api", "--path", "other"])
            .code,
        2
    );
}

/// With no identity in git at all, the first commit uses a local fallback.
#[test]
fn new_commits_with_a_fallback_identity_when_git_has_none() {
    let env = env();
    let bare_home = env.root.join("bare-home");
    std::fs::create_dir_all(&bare_home).unwrap();
    let out = env
        .cmd(&env.root)
        .args(["project", "new", "fresh", "--json"])
        .env("HOME", &bare_home)
        .env("XDG_CONFIG_HOME", &bare_home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_AUTHOR_NAME")
        .env_remove("GIT_AUTHOR_EMAIL")
        .env_remove("GIT_COMMITTER_NAME")
        .env_remove("GIT_COMMITTER_EMAIL")
        .env_remove("EMAIL")
        .output()
        .unwrap();
    let r = crate::common::reply(out);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let dir = env.root.join("projects").join("fresh");
    assert_eq!(
        git(&dir, &["log", "-1", "--format=%ae"]),
        "hallmark@localhost"
    );
}

#[test]
fn add_registers_a_repository_you_have() {
    let env = env();
    // Not set up yet, with a GitHub remote: init runs, target github.
    git(
        &env.repo,
        &["remote", "add", "origin", "https://github.com/acme/app.git"],
    );
    let r = env.hall(&env.root, &["project", "add", &p(&env.repo)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert!(env.repo.join(".hallmark.toml").is_file(), "hall init ran");
    assert_eq!(r.json["project"]["name"], "app");
    assert_eq!(r.json["project"]["origin"], "added");
    assert_eq!(r.json["project"]["target"], "github");
    assert_eq!(r.json["project"]["autopilot"], "autopilot");
    assert_eq!(entry(&env, "app")["target"], "github");
    // Twice: nothing changes.
    let again = env.hall(&env.root, &["project", "add", &p(&env.repo)]);
    assert_eq!(again.json["changed"], false, "{}", again.stdout);

    // Already set up, no remote: init doesn't run again, target local.
    let other = env.root.join("tool");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    std::fs::write(other.join("README.md"), "# tool\n").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "init"]);
    assert_eq!(env.hall(&other, &["init"]).code, 0);
    let toml = std::fs::read_to_string(other.join(".hallmark.toml")).unwrap();
    let r = env.hall(
        &env.root,
        &["project", "add", &p(&other), "--autopilot", "manual"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["project"]["target"], "local");
    assert_eq!(r.json["project"]["autopilot"], "manual");
    assert_eq!(
        std::fs::read_to_string(other.join(".hallmark.toml")).unwrap(),
        toml
    );

    // Not a repository at all.
    let plain = env.root.join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let r = env.hall(&env.root, &["project", "add", &p(&plain)]);
    assert_eq!(r.json["error"]["code"], "NOT_A_REPO", "{}", r.stdout);
    let next = r.json["error"]["next"].to_string();
    assert!(next.contains("hall project new"), "{next}");
}

#[test]
fn list_remove_and_rename_keep_the_registry() {
    let env = env();
    assert_eq!(env.hall(&env.root, &["project", "new", "one"]).code, 0);
    assert_eq!(
        env.hall(&env.root, &["project", "add", &p(&env.repo)]).code,
        0
    );
    let r = env.hall(&env.root, &["project", "list"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let names: Vec<&str> = r.json["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["one", "app"]);
    assert_eq!(r.json["root"], p(&env.root.join("projects")));

    let r = env.hall(&env.root, &["project", "rename", "one", "uno"]);
    assert_eq!(r.json["changed"], true, "{}", r.stdout);
    assert_eq!(r.json["project"]["name"], "uno");
    // Again: already so.
    let r = env.hall(&env.root, &["project", "rename", "one", "uno"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], false);

    let dir = env.root.join("projects").join("one");
    let r = env.hall(&env.root, &["project", "remove", "uno"]);
    assert_eq!(r.json["changed"], true, "{}", r.stdout);
    assert!(dir.join(".git").is_dir(), "files are never deleted");
    assert_eq!(entry(&env, "uno"), Value::Null);

    for args in [
        vec!["project", "remove", "uno"],
        vec!["project", "rename", "ghost", "spirit"],
    ] {
        let r = env.hall(&env.root, &args);
        assert_eq!(r.code, 3, "{}", r.stdout);
        assert_eq!(r.json["error"]["code"], "PROJECT_NOT_FOUND");
        assert!(!r.json["error"]["next"].as_array().unwrap().is_empty());
    }
}

/// Entries from before 0.4 keep working, and read with the defaults.
#[test]
fn an_old_registry_reads_with_the_defaults() {
    let env = env();
    std::fs::create_dir_all(&env.home).unwrap();
    std::fs::write(
        env.home.join("repos.json"),
        json!({"repos": [{"name": "app", "path": p(&env.repo)}]}).to_string(),
    )
    .unwrap();
    let r = env.hall(&env.root, &["project", "list"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let e = &r.json["projects"][0];
    assert_eq!(e["target"], "github");
    assert_eq!(e["autopilot"], "assisted");
    assert_eq!(e["memory"], "local");
    assert_eq!(e["origin"], "added");
    assert_eq!(e["status"], "not_initialized");
    // The daemon still reads it.
    let r = env.hall(&env.root, &["daemon", "status"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["repos"][0]["name"], "app");
}

#[test]
fn not_a_repo_and_not_initialized_point_at_projects() {
    let env = env();
    let outside = env.root.join("nowhere");
    std::fs::create_dir_all(&outside).unwrap();
    let r = env.hall(&outside, &["status"]);
    assert_eq!(r.json["error"]["code"], "NOT_A_REPO", "{}", r.stdout);
    let next = r.json["error"]["next"].to_string();
    assert!(
        next.contains("hall project new") && next.contains("hall project add"),
        "{next}"
    );
    let r = env.hall(&env.repo, &["status"]);
    assert_eq!(r.json["error"]["code"], "NOT_INITIALIZED", "{}", r.stdout);
    let next = r.json["error"]["next"].to_string();
    assert!(
        next.contains("hall project new") && next.contains("hall project add"),
        "{next}"
    );
}

#[test]
fn every_reply_matches_its_schema() {
    let env = env();
    let schema = env.hall(&env.root, &["schema", "project"]);
    assert_eq!(schema.code, 0, "{}", schema.stdout);
    let props = &schema.json["schema"]["properties"];
    for key in ["action", "changed", "next"] {
        assert!(props.get(key).is_some(), "{key}: {}", schema.stdout);
    }
    let r = env.hall(&env.root, &["project", "new", "s"]);
    for key in r.json.as_object().unwrap().keys() {
        assert!(props.get(key).is_some(), "{key} isn't in the schema");
    }
}

/// A refused `add` changes nothing.
#[test]
fn add_refuses_a_taken_name_before_touching_the_repository() {
    let env = env();
    assert_eq!(env.hall(&env.root, &["project", "new", "app"]).code, 0);
    let r = env.hall(&env.root, &["project", "add", &p(&env.repo)]);
    assert_eq!(r.json["error"]["code"], "USAGE", "{}", r.stdout);
    assert!(!env.repo.join(".hallmark.toml").exists());
    let repos = registry(&env)["repos"].as_array().unwrap().clone();
    assert_eq!(repos.len(), 1, "{repos:?}");
}

#[test]
fn new_accepts_an_existing_empty_folder() {
    let env = env();
    let dir = env.root.join("empty");
    std::fs::create_dir_all(&dir).unwrap();
    let r = env.hall(&env.root, &["project", "new", "x", "--path", &p(&dir)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn add_again_keeps_the_autopilot() {
    let env = env();
    let path = p(&env.repo);
    let r = env.hall(
        &env.root,
        &["project", "add", &path, "--autopilot", "manual"],
    );
    assert_eq!(r.code, 0, "{}", r.stdout);
    let r = env.hall(&env.root, &["project", "add", &path]);
    assert_eq!(r.json["changed"], false, "{}", r.stdout);
    assert_eq!(r.json["project"]["autopilot"], "manual");
}

/// A `new` that failed at the commit is finished by running it again.
#[test]
fn new_run_again_finishes_after_a_failed_commit() {
    let env = env();
    let out = env
        .cmd(&env.root)
        .args(["project", "new", "late", "--brief", "idea", "--json"])
        .env("GIT_CONFIG_COUNT", "2")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "true")
        .env("GIT_CONFIG_KEY_1", "gpg.program")
        .env("GIT_CONFIG_VALUE_1", "hall-no-such-gpg")
        .output()
        .unwrap();
    assert_ne!(crate::common::reply(out).code, 0);
    assert!(
        !env.home.join("repos.json").exists() || entry(&env, "late") == Value::Null,
        "nothing half-made is registered"
    );
    let r = env.hall(&env.root, &["project", "new", "late"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["project"]["origin"], "created");
    assert!(r.json["brief"].is_string(), "{}", r.stdout);
    let dir = env.root.join("projects").join("late");
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");
}

#[test]
fn new_refuses_a_registered_project_whose_folder_is_gone() {
    let env = env();
    assert_eq!(env.hall(&env.root, &["project", "new", "gone"]).code, 0);
    std::fs::remove_dir_all(env.root.join("projects").join("gone")).unwrap();
    let r = env.hall(&env.root, &["project", "new", "gone"]);
    assert_eq!(r.json["error"]["code"], "USAGE", "{}", r.stdout);
    assert_eq!(r.json["error"]["next"][0], "hall project remove gone");
}

/// A path with a space stays one argument in `next`.
#[test]
fn next_quotes_paths_and_names() {
    let env = env();
    let r = env.hall(&env.root, &["project", "new", "recipe box"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let q = if cfg!(windows) { '"' } else { '\'' };
    let path = r.json["project"]["path"].as_str().unwrap().to_string();
    assert_eq!(r.json["next"][0], format!("cd {q}{path}{q}"));
    let r = env.hall(&env.root, &["project", "remove", "recipe box"]);
    assert_eq!(r.json["next"][0], format!("hall project add {q}{path}{q}"));
}

/// The whole JSON of `new` and `list`, so a changed reply is noticed.
#[test]
fn the_json_replies_are_pinned() {
    let env = env();
    let new = env.hall(&env.root, &["project", "new", "pin"]);
    assert_eq!(new.code, 0, "{}", new.stdout);
    let root = env.root.join("projects");
    let path = new.json["project"]["path"].clone();
    assert_eq!(path, p(&root.join("pin")));
    let project = json!({
        "name": "pin",
        "path": path,
        "target": "local",
        "autopilot": "autopilot",
        "memory": "local",
        "origin": "created",
        "created_at": new.json["project"]["created_at"],
        "status": "ok",
    });
    let mut got = new.json.clone();
    let next = got.as_object_mut().unwrap().remove("next").unwrap();
    assert_eq!(
        got,
        json!({"action": "new", "changed": true, "project": project})
    );
    assert_eq!(next[1], "hall new \"<request>\"");
    assert_eq!(next[2], "hall project list");

    let list = env.hall(&env.root, &["project", "list"]);
    assert_eq!(
        list.json,
        json!({
            "action": "list",
            "changed": false,
            "projects": [project],
            "root": p(&root),
            "next": ["hall project new <name>", "hall project add <path>"],
        })
    );
}

#[test]
fn rename_of_an_unknown_name_onto_a_taken_one_is_not_found() {
    let env = env();
    assert_eq!(env.hall(&env.root, &["project", "new", "recipes"]).code, 0);
    let r = env.hall(&env.root, &["project", "rename", "recipe-bx", "recipes"]);
    assert_eq!(r.json["error"]["code"], "PROJECT_NOT_FOUND", "{}", r.stdout);
}

#[test]
fn a_broken_registry_is_backed_up_before_it_is_replaced() {
    let env = env();
    let broken = "{\"repos\": [],}";
    std::fs::write(env.home.join("repos.json"), broken).unwrap();
    assert_eq!(env.hall(&env.root, &["project", "new", "x"]).code, 0);
    assert_eq!(
        std::fs::read_to_string(env.home.join("repos.json.bak")).unwrap(),
        broken
    );
}

/// The autopilot level is a setting, kept in the registry (ADR 0084).
#[test]
fn config_shows_and_changes_the_autopilot() {
    let env = env();
    let r = env.hall(&env.root, &["project", "new", "fresh"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let dir = std::path::PathBuf::from(r.json["project"]["path"].as_str().unwrap());
    let entry = |args: &[&str]| {
        let r = env.hall(&dir, args);
        assert_eq!(r.code, 0, "{}", r.stdout);
        let e = r.json["entries"].as_array().unwrap();
        let e = e.iter().find(|e| e["key"] == "autopilot").unwrap();
        (
            e["value"].clone(),
            e["source"].clone(),
            r.json["changed"].clone(),
        )
    };
    let is = |level: &str, source: &str, changed: bool| {
        (
            Value::from(level),
            Value::from(source),
            Value::from(changed),
        )
    };
    assert_eq!(
        entry(&["config", "list"]),
        is("autopilot", "default", false)
    );
    let set = ["config", "set", "autopilot", "assisted"];
    assert_eq!(entry(&set), is("assisted", "project", true));
    assert_eq!(entry(&set), is("assisted", "project", false));
    let r = env.hall(&dir, &["config", "set", "autopilot", "always"]);
    assert_eq!(r.json["error"]["code"], "USAGE", "{}", r.stdout);
    assert!(
        r.stdout.contains("manual, assisted, autopilot"),
        "{}",
        r.stdout
    );
    // Back to what a project hall made starts with.
    let unset = ["config", "unset", "autopilot"];
    assert_eq!(entry(&unset), is("autopilot", "default", true));
}

/// An added project starts on autopilot; one registered before that was the
/// default keeps its level until someone changes it (ADR 0102).
#[test]
fn an_added_project_defaults_to_autopilot_and_a_registered_one_keeps_its_level() {
    let env = env();
    let config = |action: &str| {
        let r = env.hall(&env.repo, &["config", action, "autopilot"]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        let e = &r.json["entries"][0];
        json!([e["value"], e["source"], r.json["changed"]])
    };
    assert_eq!(env.hall(&env.repo, &["init"]).code, 0);
    assert_eq!(config("get"), json!(["autopilot", "default", false]));
    assert_eq!(config("unset"), json!(["autopilot", "default", false]));

    // What earlier versions stored: a bare `assisted`, or no level at all.
    let path = env.home.join("repos.json");
    let app = p(&env.repo);
    for old in [
        json!({"repos": [{"name": "app", "path": app, "autopilot": "assisted"}]}),
        json!({"repos": [{"name": "app", "path": app}]}),
    ] {
        std::fs::write(&path, old.to_string()).unwrap();
        assert_eq!(config("get"), json!(["assisted", "project", false]));
        // Registering it again keeps it.
        assert_eq!(env.hall(&env.repo, &["init"]).code, 0);
        let r = env.hall(&env.repo, &["project", "add", "."]);
        assert_eq!(r.json["project"]["autopilot"], "assisted", "{}", r.stdout);
        assert_eq!(config("get"), json!(["assisted", "project", false]));
        assert_eq!(config("unset"), json!(["autopilot", "default", true]));
        assert_eq!(config("unset"), json!(["autopilot", "default", false]));
    }

    // Nothing starts by itself in a repository that isn't registered.
    std::fs::remove_file(&path).unwrap();
    assert_eq!(config("get")[0], "assisted");
}

/// Only a project hall made builds its backlog by itself (ADR 0084).
#[test]
fn the_builder_is_on_in_new_projects_only() {
    let env = env();
    let get = |dir: &std::path::Path, key: &str| {
        let r = env.hall(dir, &["config", "get", key]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        r.json["entries"][0]["value"].clone()
    };
    let r = env.hall(&env.root, &["project", "new", "fresh"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let fresh = std::path::PathBuf::from(r.json["project"]["path"].as_str().unwrap());
    assert_eq!(get(&fresh, "builder"), true);
    assert_eq!(get(&fresh, "budget.per_item"), "2M");
    // It is in the first commit, for every clone.
    let config = git(&fresh, &["show", "HEAD:.hallmark.toml"]);
    assert!(config.contains("builder = true"), "{config}");

    for (name, args) in [("one", vec!["init"]), ("two", vec!["project", "add", "."])] {
        let dir = env.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "start"]);
        let r = env.hall(&dir, &args);
        assert_eq!(r.code, 0, "{}", r.stdout);
        assert_eq!(get(&dir, "builder"), false, "{name}");
    }
}
