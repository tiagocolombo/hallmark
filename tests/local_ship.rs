//! Shipping on this machine (ADR 0083): a project `hall project new` made,
//! with no remote, has its base fast-forwarded to the hallmarked commit.

use crate::c_support::*;
use crate::common::{Env, commit_file, git, p};
use serde_json::{Value, json};

/// A project `hall project new` made: no remote, and no `gh` (the test
/// environment has none).
fn created_project() -> Env {
    let mut env = Env::new();
    let dir = env.root.join("fresh");
    let args = ["project", "new", "fresh", "--path", &p(&dir)];
    let r = env.hall(&env.root, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    env.repo = dir;
    env
}

fn main_at(env: &Env) -> String {
    git(&env.repo, &["rev-parse", "refs/heads/main"])
}

/// One pass of the shipper. No steps: any model run would be an error.
fn ship_pass(env: &Env) -> Value {
    let script = env.script(json!([]));
    let args = ["daemon", "run", "--once", "--only", "shipper"];
    let r = env.hall_fake(&env.repo, &script, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(env.fake_calls().is_empty());
    r.json["steps"][0].clone()
}

/// The next pass holds `id` for `why`, and main stays at `base`.
fn stays_out(env: &Env, id: &str, base: &str, why: &str) {
    let step = ship_pass(env);
    assert!(step["what"].as_str().unwrap().contains(why), "{step}");
    assert_eq!(state(env, id), "hallmarked");
    assert_eq!(events(env, id, "held").len(), 1);
    assert!(events(env, id, "merged_locally").is_empty());
    assert_eq!(main_at(env), base);
}

#[test]
fn a_created_project_ships_by_fast_forward() {
    let env = created_project();
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    let args = ["new", "Use the retries", "--backlog", "--after", &id];
    let r = env.hall(&env.repo, &args);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let after = r.json["id"].as_str().unwrap().to_string();
    let r = env.hall(&env.repo, &["start", &after]);
    assert_eq!(r.json["error"]["code"], "WAITING", "{}", r.stdout);

    let step = ship_pass(&env);
    let what = step["what"].as_str().unwrap();
    assert!(what.contains("merged into main"), "{step}");
    assert_eq!(main_at(&env), sha);
    // The checkout moved with the branch.
    assert!(env.repo.join("retry.rs").is_file());
    assert_eq!(git(&env.repo, &["status", "--porcelain", "-uno"]), "");

    let merged = events(&env, &id, "merged_locally");
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["sha"], sha.as_str());
    assert_eq!(merged[0]["base"], "main");
    assert!(events(&env, &id, "shipped").is_empty());
    let r = env.hall(&env.repo, &["status", &id]);
    assert_eq!(r.json["state"], "closed");
    assert_eq!(r.json["delivered"], "merged");
    let doing = r.json["now"]["doing"].as_str().unwrap();
    assert!(
        doing.starts_with("Merged into main on this machine"),
        "{doing}"
    );

    // Once only, and what waited for it starts from the merged base.
    assert_eq!(ship_pass(&env)["progress"], "idle");
    let r = env.hall(&env.repo, &["start", &after]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let wt = std::path::PathBuf::from(r.json["worktree"].as_str().unwrap());
    assert_eq!(git(&wt, &["rev-parse", "HEAD"]), sha);
}

/// The base may be checked out nowhere, and a pass cut short after the
/// merge only has to record it.
#[test]
fn it_needs_no_checkout_of_the_base_and_finishes_a_cut_pass() {
    let env = created_project();
    git(&env.repo, &["checkout", "-q", "-b", "elsewhere"]);
    let (one, _, sha) = hallmarked_item(&env, "One");
    ship_pass(&env);
    assert_eq!(main_at(&env), sha);
    assert_eq!(state(&env, &one), "closed");

    let env = created_project();
    let (two, _, sha) = hallmarked_item(&env, "Two");
    git(&env.repo, &["merge", "-q", "--ff-only", &sha]);
    ship_pass(&env);
    assert_eq!(events(&env, &two, "merged_locally").len(), 1);
    assert_eq!(main_at(&env), sha);
}

#[test]
fn it_needs_a_hallmark_that_verifies() {
    let env = created_project();
    let base = main_at(&env);
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    let note = |args: &[&str]| {
        let all = [&["notes", "--ref", "refs/notes/hallmark"], args].concat();
        git(&env.repo, &all)
    };
    // A note that parses, but for another commit.
    let text = note(&["show", &sha]).replace(&sha, &base);
    note(&["add", "-f", "-m", &text, &sha]);
    stays_out(&env, &id, &base, "its note is for");

    let env = created_project();
    let base = main_at(&env);
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    git(
        &env.repo,
        &["notes", "--ref", "refs/notes/hallmark", "remove", &sha],
    );
    stays_out(&env, &id, &base, "no hallmark note");
}

#[test]
fn it_leaves_a_moved_or_dirty_base_alone() {
    let env = created_project();
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    commit_file(&env.repo, "other.rs", "// other\n");
    stays_out(&env, &id, &main_at(&env), "main moved to");
    assert!(!env.repo.join("retry.rs").exists());

    let env = created_project();
    commit_file(&env.repo, "notes.txt", "one\n");
    let base = main_at(&env);
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    std::fs::write(env.repo.join("notes.txt"), "mine\n").unwrap();
    stays_out(&env, &id, &base, "uncommitted changes in notes.txt");
    let notes = std::fs::read_to_string(env.repo.join("notes.txt")).unwrap();
    assert_eq!(notes, "mine\n");
}

/// `project add` only infers `local`, and a created project given a remote
/// goes there: both ship with the `ship` command.
#[test]
fn an_added_repository_or_one_with_a_remote_ships_with_its_command() {
    let added = Env::initialized();
    let r = added.hall(&added.root, &["project", "add", &p(&added.repo)]);
    assert_eq!(r.json["project"]["target"], "local", "{}", r.stdout);
    let remote = created_project();
    bare_remote(&remote);
    for env in [added, remote] {
        set_config(&env, "ship", &toml("echo shipped by the command"));
        let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
        ship_pass(&env);
        assert_eq!(events(&env, &id, "shipped").len(), 1);
        assert!(events(&env, &id, "merged_locally").is_empty());
        assert_ne!(main_at(&env), sha);
    }
}

#[test]
fn a_merged_item_still_shows_its_changes() {
    let env = created_project();
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    ship_pass(&env);
    assert_eq!(main_at(&env), sha);
    let r = env.hall(&env.repo, &["status", &id]);
    let branch = r.json["branch"].as_str().unwrap();
    let base = hallmark::git::diff_base(&env.repo, "main", branch, &sha);
    let range = format!("{base}...{sha}");
    assert_eq!(git(&env.repo, &["diff", "--name-only", &range]), "retry.rs");
}

/// The fast-forward runs in the worktree that has the base, not the main one.
#[test]
fn a_base_checked_out_in_a_linked_worktree_moves_there() {
    let env = created_project();
    let before = main_at(&env);
    let linked = env.root.join("linked");
    git(&env.repo, &["checkout", "-q", "-b", "elsewhere"]);
    git(&env.repo, &["worktree", "add", "-q", &p(&linked), "main"]);
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    ship_pass(&env);
    assert_eq!(state(&env, &id), "closed");
    assert_eq!(main_at(&env), sha);
    assert!(linked.join("retry.rs").is_file());
    assert_eq!(git(&linked, &["status", "--porcelain", "-uno"]), "");
    let elsewhere = git(&env.repo, &["rev-parse", "refs/heads/elsewhere"]);
    assert_eq!(elsewhere, before);
    assert!(!env.repo.join("retry.rs").exists());
}

#[test]
fn a_base_in_a_deleted_worktree_holds_the_item() {
    let env = created_project();
    let base = main_at(&env);
    let linked = env.root.join("linked");
    git(&env.repo, &["checkout", "-q", "-b", "elsewhere"]);
    git(&env.repo, &["worktree", "add", "-q", &p(&linked), "main"]);
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    std::fs::remove_dir_all(&linked).unwrap();
    stays_out(&env, &id, &base, "git worktree prune");
}

/// Git overwrites ignored files on a merge unless it is told not to.
#[test]
fn it_keeps_an_ignored_file_that_is_in_the_way() {
    let env = created_project();
    let base = main_at(&env);
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    // The item adds `retry.rs`, which you now ignore and have a copy of.
    std::fs::write(env.repo.join(".git/info/exclude"), "retry.rs\n").unwrap();
    std::fs::write(env.repo.join("retry.rs"), "mine\n").unwrap();
    stays_out(&env, &id, &base, "couldn't be fast-forwarded");
    let mine = std::fs::read_to_string(env.repo.join("retry.rs")).unwrap();
    assert_eq!(mine, "mine\n");
}
