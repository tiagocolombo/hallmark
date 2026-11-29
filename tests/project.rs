//! `hall project`: the project registry (ADR 0080).

mod common;

use common::{Env, git, p};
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
    let r = common::reply(out);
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
    assert_eq!(r.json["project"]["autopilot"], "assisted");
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
