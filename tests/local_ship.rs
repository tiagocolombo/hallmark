//! Shipping on this machine (ADR 0083): a project `hall project new` made,
//! with no remote, has the hallmarked commit merged into its base.

use crate::c_support::*;
use crate::common::{Env, commit_file, git, p};
use serde_json::{Value, json};

/// A project `hall project new` made: no remote, and no `gh` (the test
/// environment has none).
pub(crate) fn created_project() -> Env {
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
pub(crate) fn ship_pass(env: &Env) -> Value {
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
fn a_moved_base_gets_a_merge_commit() {
    // With the base checked out, and with it checked out nowhere.
    for elsewhere in [false, true] {
        let env = created_project();
        let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
        commit_file(&env.repo, "other.rs", "// other\n");
        let moved = main_at(&env);
        if elsewhere {
            git(&env.repo, &["checkout", "-q", "-b", "elsewhere"]);
        }
        ship_pass(&env);
        let merge = main_at(&env);
        let parents = git(&env.repo, &["log", "-1", "--format=%P", &merge]);
        assert_eq!(parents, format!("{moved} {sha}"));
        let subject = git(&env.repo, &["log", "-1", "--format=%s", &merge]);
        assert_eq!(subject, format!("Merge {id}: Retry webhooks"));
        let files = git(&env.repo, &["ls-tree", "--name-only", &merge]);
        assert!(files.contains("retry.rs") && files.contains("other.rs"));
        assert_eq!(events(&env, &id, "merged_locally")[0]["sha"], merge);
        assert_eq!(state(&env, &id), "closed");
        assert_eq!(env.repo.join("retry.rs").exists(), !elsewhere);
        assert_eq!(git(&env.repo, &["status", "--porcelain", "-uno"]), "");
    }
}

#[test]
fn a_conflict_holds_the_item_and_leaves_the_base() {
    let env = created_project();
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    commit_file(&env.repo, "retry.rs", "fn mine() {}\n");
    let base = main_at(&env);
    stays_out(&env, &id, &base, "conflicts with main");
    let held = events(&env, &id, "held")[0].to_string();
    assert!(held.contains("retry.rs"), "{held}");
    assert_eq!(events(&env, &id, "held")[0]["kind"], "ship_failed");
    ship_pass(&env);
    assert_eq!(events(&env, &id, "held").len(), 1);
    assert!(events(&env, &id, "released").is_empty());
    let mine = std::fs::read_to_string(env.repo.join("retry.rs")).unwrap();
    assert_eq!(mine, "fn mine() {}\n");
    assert_eq!(git(&env.repo, &["status", "--porcelain", "-uno"]), "");
}

/// The item waits while the base's checkout is dirty, says so once per set
/// of files, and merges by itself after.
#[test]
fn it_waits_for_a_clean_checkout_of_the_base() {
    let env = created_project();
    commit_file(&env.repo, "a.txt", "one\n");
    commit_file(&env.repo, "b.txt", "one\n");
    let base = main_at(&env);
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    let (two, _, _) = hallmarked_item(&env, "Retry emails");
    let write = |name: &str| std::fs::write(env.repo.join(name), "mine\n").unwrap();
    write("a.txt");
    ship_pass(&env);
    ship_pass(&env);
    let kinds = |id: &str| {
        let all = events(&env, id, "held");
        all.iter().map(|e| e["kind"].clone()).collect::<Vec<_>>()
    };
    for id in [&id, &two] {
        assert_eq!(kinds(id), ["dirty_base"]);
    }
    let r = env.hall(&env.repo, &["inbox"]);
    let inbox = r.json.to_string();
    assert!(
        inbox.contains("uncommitted changes in a.txt: commit or stash"),
        "{inbox}"
    );

    // The same file: nothing is written, not even to the index's journal.
    let journal = || env.hall(&env.repo, &["log", &id]).json["events"].clone();
    let before = journal();
    for _ in 0..3 {
        assert_eq!(ship_pass(&env)["progress"], "idle");
    }
    assert_eq!(journal(), before);

    // Another file: said again, once.
    write("b.txt");
    ship_pass(&env);
    ship_pass(&env);
    let held = events(&env, &id, "held");
    assert_eq!(held.len(), 2);
    assert!(held[1]["reason"].as_str().unwrap().contains("a.txt, b.txt"));
    assert_eq!(main_at(&env), base);
    let mine = std::fs::read_to_string(env.repo.join("a.txt")).unwrap();
    assert_eq!(mine, "mine\n");

    // Committed, which also moves the base: both merge, unasked.
    git(&env.repo, &["commit", "-qam", "mine"]);
    ship_pass(&env);
    ship_pass(&env);
    for id in [&id, &two] {
        assert_eq!(state(&env, id), "closed");
        assert_eq!(events(&env, id, "merged_locally").len(), 1);
    }
    assert_eq!(git(&env.repo, &["status", "--porcelain", "-uno"]), "");
}

fn registry(env: &Env) -> hallmark::commands::init::Registry {
    let text = std::fs::read_to_string(env.home.join("repos.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A repository you added ships here once you say so, and as before until
/// then, with a remote elsewhere or none.
#[test]
fn an_added_repository_ships_locally_once_you_choose_it() {
    {
        let env = Env::initialized();
        let config = |args: &[&str]| {
            let r = env.hall(&env.repo, &[&["config"], args].concat());
            assert_eq!(r.code, 0, "{}", r.stdout);
            r.json["entries"][0].clone()
        };
        set_config(&env, "ship", &toml("echo shipped by the command"));
        git(&env.repo, &["commit", "-qam", "chore: ship command"]);
        // Before the choice it reports what it does: ship with the command.
        let e = config(&["get", "target"]);
        assert_eq!(
            (&e["value"], &e["source"]),
            (&json!("github"), &json!("default"))
        );
        let e = config(&["set", "target", "local"]);
        assert_eq!(
            (&e["value"], &e["source"]),
            (&json!("local"), &json!("project"))
        );
        // Registering it again keeps the choice.
        let r = env.hall(&env.root, &["project", "add", &p(&env.repo)]);
        assert_eq!(r.json["project"]["target_chosen"], true, "{}", r.stdout);
        let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
        let step = ship_pass(&env);
        assert_eq!(events(&env, &id, "merged_locally").len(), 1, "{step}");
        assert_eq!(main_at(&env), sha);

        // Taken back, it ships as before.
        let e = config(&["unset", "target"]);
        assert_eq!(
            (&e["value"], &e["source"]),
            (&json!("github"), &json!("default"))
        );
        assert!(!registry(&env).ships_locally(&env.repo));
    }

    // With an `origin`, new work starts from origin/<base>, which local merges
    // don't move: the choice is refused, and it ships with its command.
    let env = Env::initialized();
    bare_remote(&env);
    let r = env.hall(&env.repo, &["config", "set", "target", "local"]);
    assert_eq!(r.json["error"]["code"], "USAGE", "{}", r.stdout);
    assert!(r.stdout.contains("`origin` remote"), "{}", r.stdout);
    assert!(!registry(&env).ships_locally(&env.repo));
}

/// A chosen `local` stops once any `origin` is added, GitHub or not: new work
/// then starts from origin/<base>, which local merges don't move.
#[test]
fn a_chosen_local_stops_once_an_origin_is_added() {
    let env = Env::initialized();
    set_config(&env, "ship", &toml("echo shipped by the command"));
    git(&env.repo, &["commit", "-qam", "chore: ship command"]);
    let r = env.hall(&env.repo, &["config", "set", "target", "local"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(registry(&env).ships_locally(&env.repo));
    bare_remote(&env);
    assert!(!registry(&env).ships_locally(&env.repo));
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    ship_pass(&env);
    assert_eq!(events(&env, &id, "shipped").len(), 1);
    assert!(events(&env, &id, "merged_locally").is_empty());
    assert_ne!(main_at(&env), sha);
}

/// A set-up repository missing from the registry reports what it does: ships
/// with its command.
#[test]
fn a_repository_missing_from_the_registry_reads_as_github() {
    let env = Env::initialized();
    let r = env.hall(&env.repo, &["config", "set", "target", "local"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let list = env.hall(&env.root, &["project", "list"]);
    let name = list.json["projects"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let r = env.hall(&env.root, &["project", "remove", &name]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let r = env.hall(&env.repo, &["config", "get", "target"]);
    assert_eq!(r.json["entries"][0]["value"], "github", "{}", r.stdout);
}

/// `local` never keeps the work of a project on GitHub off it.
#[test]
fn a_github_project_cant_ship_locally() {
    let env = Env::initialized();
    let github = ["remote", "add", "origin", "https://github.com/o/r.git"];
    let set = ["config", "set", "target", "local"];
    let r = env.hall(&env.repo, &set);
    assert_eq!(r.code, 0, "{}", r.stdout);
    // Put on GitHub after the choice.
    git(&env.repo, &github);
    assert!(!registry(&env).ships_locally(&env.repo));
    git(&env.repo, &["remote", "remove", "origin"]);
    assert!(registry(&env).ships_locally(&env.repo));

    git(&env.repo, &github);
    let r = env.hall(&env.repo, &["config", "set", "target", "github"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    let r = env.hall(&env.repo, &set);
    assert_eq!(r.json["error"]["code"], "USAGE", "{}", r.stdout);
    assert!(r.stdout.contains("has a GitHub remote"), "{}", r.stdout);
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
    stays_out(&env, &id, &base, "couldn't be moved");
    let mine = std::fs::read_to_string(env.repo.join("retry.rs")).unwrap();
    assert_eq!(mine, "mine\n");
}
