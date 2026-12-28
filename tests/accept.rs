//! ADR 0084: `hall accept` records that a person tried a merged story and
//! accepts it. Nothing waits for it.

use crate::c_support::*;
use crate::common::{Env, git};
use crate::local_ship::{created_project, ship_pass};
use hallmark::commands::ItemView;
use hallmark::commands::status::StatusList;
use hallmark::event::Body;
use hallmark::output::Render;
use hallmark::repo::Repo;
use serde_json::{Value, json};

const URL: &str = "https://github.com/acme/app/pull/1";

fn accepted(env: &Env, id: &str) -> Value {
    env.hall(&env.repo, &["status", id]).json["accepted"].clone()
}

/// The item as `hall status` draws it for a person.
fn view(env: &Env, id: &str) -> ItemView {
    let repo = Repo::discover(&env.repo).unwrap();
    let (item, _) = repo.hall.fold_item(id.parse().unwrap()).unwrap();
    ItemView::from(&item)
}

/// The item's PR shipped, as the shipper records it.
fn shipped(env: &Env, id: &str, sha: &str) {
    append(
        env,
        id,
        "shipper",
        Body::Shipped {
            sha: sha.into(),
            pr_url: Some(URL.into()),
        },
    );
}

/// How the watch saw the PR end.
fn delivered(env: &Env, id: &str, outcome: &str) {
    append(
        env,
        id,
        "shipper",
        Body::Delivered {
            pr_url: URL.into(),
            outcome: outcome.into(),
        },
    );
}

fn refused(env: &Env, id: &str) {
    let r = env.hall(&env.repo, &["accept", id, "--note", "too soon"]);
    assert_eq!(r.code, 4, "{}", r.stdout);
    assert_eq!(r.json["error"]["code"], "WRONG_STATE", "{}", r.stdout);
    let message = r.json["error"]["message"].as_str().unwrap();
    assert!(message.contains("isn't merged"), "{message}");
    assert!(events(env, id, "accepted").is_empty());
    assert!(accepted(env, id).is_null());
}

#[test]
fn a_locally_merged_item_is_accepted_once_with_your_words() {
    let env = created_project();
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    ship_pass(&env);
    assert!(accepted(&env, &id).is_null());

    let r = env.hall(&env.repo, &["accept", &id, "--note", "Retries work"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert_eq!(r.json["state"], "closed");
    assert_eq!(r.json["accepted"]["note"], "Retries work");
    assert!(!r.json["next"].as_array().unwrap().is_empty());
    assert_eq!(events(&env, &id, "accepted")[0]["note"], "Retries work");
    assert_eq!(accepted(&env, &id)["note"], "Retries work");

    // Again, even with other words: nothing new.
    let before = env.journal(&id).len();
    let r = env.hall(&env.repo, &["accept", &id, "--note", "Other words"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], false);
    assert_eq!(r.json["accepted"]["note"], "Retries work");
    assert_eq!(env.journal(&id).len(), before);

    let text = view(&env, &id).render();
    assert!(text.contains("accepted  \"Retries work\""), "{text}");
    let list = StatusList {
        repo: "fresh".into(),
        items: vec![view(&env, &id)],
        inbox: 0,
    };
    let text = list.render();
    assert!(text.contains("accepted: \"Retries work\""), "{text}");
    let all = env.hall(&env.repo, &["status", "--all"]);
    assert_eq!(all.json["items"][0]["accepted"]["note"], "Retries work");
}

#[test]
fn an_item_merged_on_github_is_accepted_without_a_note() {
    let env = Env::initialized();
    let (id, _, sha) = hallmarked_item(&env, "Retry webhooks");
    shipped(&env, &id, &sha);
    // Its PR is still open.
    refused(&env, &id);
    delivered(&env, &id, "merged");

    let r = env.hall(&env.repo, &["accept", &id]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(r.json["changed"], true);
    assert!(accepted(&env, &id)["at"].is_string());
    assert!(accepted(&env, &id).get("note").is_none());
    let text = view(&env, &id).render();
    assert!(text.contains("accepted  yes"), "{text}");

    let list = StatusList {
        repo: "fresh".into(),
        items: vec![view(&env, &id)],
        inbox: 0,
    }
    .render();
    let row = list
        .lines()
        .find(|l| l.contains(&id))
        .unwrap_or_else(|| panic!("no row for {id}: {list}"));
    assert!(row.ends_with(" · accepted"), "{list}");
    assert!(!row.contains("accepted:"), "{list}");
}

#[test]
fn an_item_that_isnt_merged_is_refused() {
    let env = Env::initialized();
    let (developing, _) = env.new_item("Retry emails");
    refused(&env, &developing);

    let (closed, _, sha) = hallmarked_item(&env, "Retry webhooks");
    refused(&env, &closed);
    shipped(&env, &closed, &sha);
    delivered(&env, &closed, "closed");
    refused(&env, &closed);

    let r = env.hall(&env.repo, &["drop", &developing, "--reason", "no"]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    refused(&env, &developing);
}

#[test]
fn nothing_waits_for_acceptance() {
    let env = created_project();
    let (one, _, _) = hallmarked_item(&env, "One");
    let (two, _, sha) = hallmarked_item(&env, "Two");
    ship_pass(&env);
    assert_eq!(state(&env, &one), "closed");
    let args = ["new", "--title", "Next", "--backlog", "--after", &one];
    let next = env.hall(&env.repo, &args);
    assert_eq!(next.code, 0, "{}", next.stdout);
    let next = next.json["id"].as_str().unwrap().to_string();

    // Another item merges, and one after the first starts.
    ship_pass(&env);
    assert_eq!(state(&env, &two), "closed");
    assert_eq!(events(&env, &two, "merged_locally").len(), 1);
    git(&env.repo, &["merge-base", "--is-ancestor", &sha, "main"]);
    let r = env.hall(&env.repo, &["start", &next]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert_eq!(state(&env, &next), "development");
    assert!(events(&env, &one, "accepted").is_empty());
}

/// The Builder and the fixer can't accept for a person.
#[test]
fn a_workers_run_cant_accept() {
    let env = created_project();
    let (id, _, _) = hallmarked_item(&env, "Retry webhooks");
    ship_pass(&env);
    let out = env
        .cmd(&env.repo)
        .env("HALL_ACTOR", "builder")
        .env("HALL_HEADLESS", "1")
        .args(["--json", "accept", &id])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5));
    assert!(events(&env, &id, "accepted").is_empty());
    assert_eq!(json!(accepted(&env, &id)), Value::Null);
}
