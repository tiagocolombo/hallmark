//! The Dispatch Dock (workstream C, ADR 0019): ships hallmarked items.
//!
//! One tick claims one hallmarked item, checks that its branch is still at
//! the hallmarked commit, writes the PR body, runs the configured `ship`
//! command in the worktree, and records `shipped` (the item closes). An
//! item that already has a PR (adopted, or reopened to rebase it: ADR 0029)
//! runs `update` instead, which replaces the PR's head under a lease. It
//! never ships a commit without a hallmark: a branch that moved past it is
//! held for you instead. Child items never ship; they merge into their
//! parent (the lease candidates skip them).
//!
//! A project on the `local` target merges into its base on this machine: no
//! command, no `gh` (ADR 0083). While the base's checkout has uncommitted
//! changes the item waits, and merges by itself once they are gone.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::commands::record;
use crate::error::Result;
use crate::event::{Body, Event, VerdictKind, short};
use crate::findings::Ledger;
use crate::git;
use crate::item::{HoldKind, Item, ItemId, State};
use crate::lease;
use crate::repo::Repo;
use crate::worker::{Progress, WorkerCtx};

pub const ACTOR: &str = "shipper";

/// The ship command's time limit.
const SHIP_TIMEOUT_SECS: u64 = 600;

/// The lease held while the gates run after a rebase: longer than the
/// slowest gate, and than the ship command.
fn rebase_lease_ttl(config: &crate::config::Config) -> jiff::SignedDuration {
    jiff::SignedDuration::from_secs(SHIP_TIMEOUT_SECS.max(config.longest_gate_secs()) as i64 + 900)
}

pub fn tick(ctx: &WorkerCtx) -> Result<Progress> {
    let repo = ctx.repo;
    recheck_waiting(repo)?;
    let ttl = jiff::SignedDuration::from_secs(SHIP_TIMEOUT_SECS as i64 + 300);
    let Some((item, _)) = lease::claim_next(repo, "shipper", &ctx.holder, ttl, None)? else {
        return Ok(Progress::Idle);
    };
    let r = ship(repo, &item, &ctx.holder);
    let _ = lease::release(&repo.hall, item.id, &ctx.holder);
    r
}

/// `items/<id>/pr-body.md`: the PR description.
pub fn body_path(repo: &Repo, id: ItemId) -> PathBuf {
    repo.hall.item_dir(id).join("pr-body.md")
}

/// `items/<id>/review.md`: the review, posted as a PR comment.
pub fn review_path(repo: &Repo, id: ItemId) -> PathBuf {
    repo.hall.item_dir(id).join("review.md")
}

fn ship(repo: &Repo, item: &Item, ctx_holder: &str) -> Result<Progress> {
    let id = item.id;
    if item.state != State::Hallmarked {
        return Ok(Progress::Idle);
    }
    let wt = PathBuf::from(&item.worktree);
    if !wt.is_dir() {
        return held(
            repo,
            id,
            format!(
                "the worktree {} is missing; nothing to ship from",
                item.worktree
            ),
        );
    }
    let mut head = git::head(&wt)?;
    let Some(hallmark) = item.hallmark_sha.clone() else {
        return held(repo, id, "the item has no hallmarked commit".into());
    };
    if head != hallmark {
        return held(
            repo,
            id,
            format!(
                "the branch moved past the hallmark: HEAD is {}, the hallmark is on {}. \
                 Only reviewed commits ship: reset the branch to {}, or `hall pull-back {id}` \
                 and send it to review again",
                short(&head),
                short(&hallmark),
                short(&hallmark)
            ),
        );
    }
    if crate::stamp::read(&wt, &head).is_none() {
        return held(
            repo,
            id,
            format!(
                "{} has no hallmark note (refs/notes/hallmark); it can't ship",
                short(&head)
            ),
        );
    }
    if item.pr_url.is_none()
        && crate::commands::init::Registry::load().ships_locally(&repo.main_root)
    {
        return ship_locally(repo, item, &head);
    }
    // A follow-up stacked on a PR ships into that PR's branch, which only
    // works while the PR is open.
    let mut base = item.base.clone();
    if item.base != repo.config.base
        && let Some(lower) = repo
            .index()?
            .items(true)?
            .into_iter()
            .find(|i| i.branch == item.base)
        && let Some(url) = &lower.pr_url
        && let Ok(state) = crate::gh::pr_state(&repo.main_root, url)
        && !state.is_empty()
        && state != "OPEN"
    {
        if state == "MERGED" {
            // The parent's work reached the base: ship there.
            repo.hall.live(&format!(
                "{id}: the PR {url} it is stacked on merged; shipping into {}",
                repo.config.base
            ));
            base = repo.config.base.clone();
            crate::delivery::retarget(repo, ACTOR, item, &lower)?;
        } else {
            return held(
                repo,
                id,
                format!(
                    "the PR {url} this item is stacked on was {} without merging, so {} is no \
                     place to ship into. Nothing can re-target an item's base: drop it \
                     (`hall drop {id}`) and redo the work with `hall new` from {}",
                    state.to_lowercase(),
                    item.base,
                    repo.config.base
                ),
            );
        }
    }
    if base != repo.config.base && !crate::commands::new::stackable_base(repo, &base) {
        return held(
            repo,
            id,
            format!(
                "the base {base} is neither {} nor the branch of an open PR still at its \
                 hallmarked commit; its commits would ship without review",
                repo.config.base
            ),
        );
    }
    // An update only makes sense while the PR is open.
    if let Some(url) = &item.pr_url
        && let Ok(state) = crate::gh::pr_state(&repo.main_root, url)
        && !state.is_empty()
        && state != "OPEN"
    {
        // Merged with this very work in it (someone merged the update by
        // hand): it is delivered, and nothing is left for you.
        if state == "MERGED" && in_base(&wt, &base, &head) {
            return merged_already(repo, item, &head, url);
        }
        return held(
            repo,
            id,
            format!(
                "the PR {url} is {}, so there is nothing to update. Nothing was pushed: \
                 continue in a new item with `hall new --follow-up {url}`",
                state.to_lowercase()
            ),
        );
    }
    // Always on the latest base before the PR opens or moves (ADR 0030).
    match freshen(ctx_holder, repo, item, &base, &wt, &head)? {
        Fresh::Ship(at) => head = at,
        Fresh::Done(p) => return Ok(p),
    }
    let item = &repo.hall.load_item(id)?;
    let events = repo.hall.read_item(id)?;
    let risk = risk_line_for(
        &repo.config,
        &changed_files(&wt, &base, &head),
        item.needs_person.as_deref(),
    );
    let body = pr_body(
        item,
        &events,
        &commit_subjects(&wt, &base, &head),
        &base,
        &risk,
        !repo.config.review_comment.trim().is_empty(),
    );
    let body_file = body_path(repo, id);
    std::fs::write(&body_file, &body)?;
    let review_file = review_path(repo, id);
    std::fs::write(
        &review_file,
        // The description isn't touched on an update, so the comment, posted
        // on every ship and update, carries the current risk (ADR 0063).
        format!(
            "{}\n**Risk**: {risk}\n",
            review_comment(item, &events, item.pr_url.is_some()).trim_end()
        ),
    )?;
    let title = pr_title(&wt, &base, &head, &item.title);
    let issue = item
        .issue
        .as_ref()
        .map(|i| i.number.to_string())
        .unwrap_or_default();
    // An item that already has a PR (adopted, or reopened for a rebase)
    // updates it; anything else opens one.
    let lease;
    let (template, pr, pr_head) = match (&item.pr_url, &item.pr_head) {
        (Some(pr), Some(known)) => {
            lease = update_lease(repo, item, &events, &wt, known);
            (&repo.config.update, pr.as_str(), lease.as_str())
        }
        (Some(pr), None) => {
            return held(
                repo,
                id,
                format!(
                    "{pr} has no known head commit, so an update push can't be leased; \
                     run `hall adopt` in {} to record it",
                    item.worktree
                ),
            );
        }
        (None, _) => (&repo.config.ship, "", ""),
    };
    let cmd = crate::commands::new::fill_shell(
        template,
        &[
            ("branch", item.branch.as_str()),
            ("id", &id.to_string()),
            ("base", base.as_str()),
            ("title", title.as_str()),
            ("body_file", &crate::paths::display(&body_file)),
            ("review_file", &crate::paths::display(&review_file)),
            ("issue", &issue),
            ("pr", pr),
            ("pr_head", pr_head),
        ],
    );
    repo.hall.live(&format!(
        "{id} {}: {cmd}",
        if pr.is_empty() {
            "shipping"
        } else {
            "updating its PR"
        }
    ));
    // The ship command finds `gh` where Hallmark does (HALL_GH, `[tools] gh`,
    // PATH, Nix store).
    let path = crate::gh::path_with_gh().map(|p| p.to_string_lossy().into_owned());
    let mut env = vec![("HALL_ACTOR", ACTOR)];
    if let Some(p) = &path {
        env.push(("PATH", p.as_str()));
    }
    let run = crate::fixer::run_command(&cmd, &wt, SHIP_TIMEOUT_SECS, &env);
    let runs = repo.hall.item_runs(id);
    std::fs::create_dir_all(&runs)?;
    let _ = std::fs::write(
        runs.join(format!(
            "{}-ship.log",
            jiff::Timestamp::now().strftime("%Y%m%dT%H%M%S")
        )),
        format!("$ {cmd}\n{}\n{}", run.stdout, run.stderr),
    );
    if let Some(why) = run.failure() {
        let which = if item.pr_url.is_some() {
            "update"
        } else {
            "ship"
        };
        return held(repo, id, format!("the {which} command {why}"));
    }
    let pr_url = match &item.pr_url {
        Some(u) => Some(u.clone()),
        None => pr_url(&run.stdout),
    };
    let (item, shipped) = repo.hall.transact(id, |it, _| {
        if it.state != State::Hallmarked {
            return Ok((vec![], false));
        }
        Ok((
            vec![Event::new(
                ACTOR,
                Some(id),
                Body::Shipped {
                    sha: head.clone(),
                    pr_url: pr_url.clone(),
                },
            )],
            true,
        ))
    })?;
    repo.hall.unqueue(id)?;
    let (export, _) = record::write_export(repo, id, None)?;
    repo.hall.live(&format!(
        "{id} shipped{}; record at {}",
        pr_url
            .as_deref()
            .map(|u| format!(": {u}"))
            .unwrap_or_default(),
        crate::paths::display(&export)
    ));
    if !shipped {
        return Ok(Progress::worked(format!("{id} was already {}", item.state)));
    }
    // The review goes in a comment, never in the description (ADR 0039).
    let posted = match &pr_url {
        Some(url) => post_review(repo, &item, url, &base, &wt, &review_file, path.as_deref()),
        None => String::new(),
    };
    Ok(Progress::worked(format!(
        "{id} shipped{}{posted}",
        pr_url.map(|u| format!(": {u}")).unwrap_or_default()
    )))
}

/// Merges the hallmarked commit into the item's base on this machine and
/// closes the item. The note must verify, as for a push (ADR 0045). A dirty
/// checkout of the base makes it wait; anything else in the way holds it.
/// Either way the base is left alone.
fn ship_locally(repo: &Repo, item: &Item, head: &str) -> Result<Progress> {
    let (id, base) = (item.id, &item.base);
    if let Err(why) = crate::stamp::verify(repo, &repo.main_root, head) {
        return held(repo, id, format!("{}; it can't ship", why.reason(head)));
    }
    let at = match merge_into_base(repo, item, head)? {
        Ok(at) => at,
        Err((kind, why)) => return held_as(repo, id, kind, why),
    };
    let (_, merged) = repo.hall.transact(id, |it, _| {
        if it.state != State::Hallmarked {
            return Ok((vec![], false));
        }
        let body = Body::MergedLocally {
            sha: at.clone(),
            base: base.clone(),
        };
        Ok((vec![Event::new(ACTOR, Some(id), body)], true))
    })?;
    repo.hall.unqueue(id)?;
    if !merged {
        return Ok(Progress::Idle);
    }
    let _ = record::write_export(repo, id, None);
    let what = format!("{id} merged into {base} at {}", short(&at));
    repo.hall.live(&what);
    Ok(Progress::worked(what))
}

/// Why the item isn't merged, and the hold that says so.
type Blocked = (HoldKind, String);

/// Brings `head` into the item's base and returns the base's new commit: a
/// fast-forward, or a merge commit when the base moved. Tried again when the
/// base moves meanwhile.
fn merge_into_base(
    repo: &Repo,
    item: &Item,
    head: &str,
) -> Result<std::result::Result<String, Blocked>> {
    let (root, base) = (&repo.main_root, &item.base);
    let stop = |why: String| Ok(Err((HoldKind::ShipFailed, why)));
    let to = format!("refs/heads/{base}");
    let mut tries = 0;
    loop {
        tries += 1;
        let Some(tip) = git::rev(root, &to) else {
            return stop(format!("there is no branch {base} to merge into"));
        };
        // A tick cut short after the merge only records it.
        if git::is_ancestor(root, head, &tip) {
            return Ok(Ok(tip));
        }
        let checkout = checkout_of(root, base)?;
        if let Some(at) = &checkout {
            match dirty_base(base, at) {
                Ok(None) => {}
                Ok(Some(why)) => return Ok(Err((HoldKind::DirtyBase, why))),
                Err(e) => {
                    return stop(format!(
                        "{base} is checked out in {}, which can't be read ({}): if that \
                         folder was deleted, run `git worktree prune`, then retry",
                        crate::paths::display(at),
                        e.message
                    ));
                }
            }
        }
        // The merge is made beside the branch, so a conflict touches nothing.
        let new = if git::is_ancestor(root, &tip, head) {
            head.to_string()
        } else {
            let tree = match git::merge_tree(root, &tip, head)? {
                Ok(tree) => tree,
                Err(files) => {
                    return stop(format!(
                        "it conflicts with {base} at {} in {}: `hall pull-back` it, rebase \
                         it onto {base} and send it to review again",
                        short(&tip),
                        files.join(", ")
                    ));
                }
            };
            let msg = format!("Merge {}: {}", item.id, item.title);
            let args = ["commit-tree", &tree, "-p", &tip, "-p", head, "-m", &msg];
            match git::run(root, &args) {
                Ok(sha) => sha,
                Err(e) => return stop(format!("it couldn't be merged: {}", e.message)),
            }
        };
        let done = match &checkout {
            Some(at) => {
                // By default git silently overwrites an ignored file in the way.
                let merge = ["merge", "--ff-only", "--no-overwrite-ignore", "--quiet"];
                git::run(at, &[&merge[..], &[&new]].concat())
            }
            // Unlike update-ref, a fetch only fast-forwards, and refuses a
            // branch some worktree is in the middle of rebasing.
            None => {
                let spec = format!("{new}:{to}");
                let fetch = ["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"];
                git::run(root, &[&fetch[..], &[".", &spec]].concat())
            }
        };
        match done {
            Ok(_) => return Ok(Ok(new)),
            Err(_) if tries < 3 && git::rev(root, &to).as_ref() != Some(&tip) => {}
            Err(e) => return stop(format!("{base} couldn't be moved: {}", e.message)),
        }
    }
}

/// The worktree that has `base` checked out, if one does.
fn checkout_of(root: &Path, base: &str) -> Result<Option<PathBuf>> {
    let all = git::worktrees(root)?;
    let one = all.into_iter().find(|w| w.branch.as_deref() == Some(base));
    Ok(one.map(|w| w.path))
}

/// Why a merge into `base` waits for its checkout `at`: the uncommitted
/// files. None when it is clean.
fn dirty_base(base: &str, at: &Path) -> Result<Option<String>> {
    let files = git::dirty_files(at)?;
    Ok((!files.is_empty()).then(|| {
        format!(
            "{base} is checked out in {} with uncommitted changes in {}: commit or stash \
             them, and it merges by itself",
            crate::paths::display(at),
            files.join(", ")
        )
    }))
}

/// Looks again at the items that wait for a clean checkout of their base:
/// lifts the hold once it is clean, and renews it when other files are in
/// the way. While the same ones are, it writes nothing. One look per base.
fn recheck_waiting(repo: &Repo) -> Result<()> {
    let mut seen: BTreeMap<String, Option<String>> = BTreeMap::new();
    for item in repo.index()?.items(false)? {
        let Some(hold) = item.hold.as_ref().filter(|_| waits(&item)) else {
            continue;
        };
        let now = match seen.get(&item.base) {
            Some(why) => why.clone(),
            None => {
                // One that can't be read is lifted too: shipping says why.
                let why = checkout_of(&repo.main_root, &item.base)?
                    .and_then(|at| dirty_base(&item.base, &at).ok().flatten());
                seen.insert(item.base.clone(), why.clone());
                why
            }
        };
        if now.as_ref() == Some(&hold.reason) {
            continue;
        }
        let body = match now {
            Some(reason) => Body::Held {
                kind: HoldKind::DirtyBase,
                reason,
            },
            None => Body::Released {
                reason: Some(format!("the checkout of {} is clean", item.base)),
                granted_tokens: None,
            },
        };
        repo.hall.transact(item.id, |it, _| {
            // Pulled back or retried meanwhile: nothing to say.
            // Another slot may have written the same hold meanwhile.
            let same = matches!(&body, Body::Held { reason, .. }
                if it.hold.as_ref().is_some_and(|h| &h.reason == reason));
            let events = if waits(it) && !same {
                vec![Event::new(ACTOR, Some(it.id), body)]
            } else {
                vec![]
            };
            Ok((events, ()))
        })?;
    }
    Ok(())
}

/// Whether the item waits for a clean checkout of its base.
fn waits(item: &Item) -> bool {
    item.state == State::Hallmarked
        && item
            .hold
            .as_ref()
            .is_some_and(|h| h.kind == HoldKind::DirtyBase)
}

/// The commit an update push replaces: the PR's head as last recorded, or
/// where the branch is on `origin` when Hallmark itself put it there. An
/// update can push and then fail (`gh pr edit` losing the network); the
/// recorded head is then behind, and leasing on it would be rejected on
/// every try. A head Hallmark hallmarked for this item is its own work, so
/// it may be replaced; anyone else's push still stops the update.
fn update_lease(repo: &Repo, item: &Item, events: &[Event], wt: &Path, known: &str) -> String {
    let Some(remote) = git::remote_head(wt, "origin", &item.branch) else {
        return known.to_string();
    };
    if remote == known {
        return remote;
    }
    let ours = events
        .iter()
        .any(|e| matches!(&e.body, Body::Hallmarked { sha, .. } if *sha == remote));
    if !ours {
        return known.to_string();
    }
    repo.hall.live(&format!(
        "{}: the PR is at {}, which Hallmark pushed for it; the update replaces that",
        item.id,
        short(&remote)
    ));
    remote
}

/// Runs `review_comment` on the PR. A failure doesn't undo the ship: it is
/// logged and said in the step, and the review stays in review.md.
fn post_review(
    repo: &Repo,
    item: &Item,
    pr: &str,
    base: &str,
    wt: &Path,
    review_file: &Path,
    path: Option<&str>,
) -> String {
    let template = repo.config.review_comment.trim();
    if template.is_empty() {
        return String::new();
    }
    let id = item.id;
    let shown = crate::paths::display(review_file);
    // The gh Hallmark is configured with (HALL_GH, `[tools] gh`), never
    // another one that happens to be on PATH.
    if crate::gate::words(template).first().map(String::as_str) == Some("gh")
        && crate::gh::find().is_none()
    {
        repo.hall
            .live(&format!("{id}: gh wasn't found; the review is in {shown}"));
        return format!("; gh wasn't found, so the review is in {shown}");
    }
    let cmd = crate::commands::new::fill_shell(
        template,
        &[
            ("pr", pr),
            ("review_file", &crate::paths::display(review_file)),
            ("branch", item.branch.as_str()),
            ("id", &id.to_string()),
            ("base", base),
        ],
    );
    let mut env = vec![("HALL_ACTOR", ACTOR)];
    if let Some(p) = path {
        env.push(("PATH", p));
    }
    let run = crate::fixer::run_command(&cmd, wt, SHIP_TIMEOUT_SECS, &env);
    let _ = std::fs::write(
        repo.hall.item_runs(id).join(format!(
            "{}-review-comment.log",
            jiff::Timestamp::now().strftime("%Y%m%dT%H%M%S")
        )),
        format!("$ {cmd}\n{}\n{}", run.stdout, run.stderr),
    );
    match run.failure() {
        None => {
            repo.hall.live(&format!("{id}: the review is on {pr}"));
            "; the review is in a comment".into()
        }
        Some(why) => {
            repo.hall.live(&format!(
                "{id}: the review comment command {why}; the review is in {shown}"
            ));
            format!("; the review comment command {why} (the review is in {shown})")
        }
    }
}

/// What the rebase before shipping decided.
enum Fresh {
    /// Ship this commit: the hallmarked one, or its rebase carrying the
    /// hallmark.
    Ship(String),
    /// Not now: the item went back through the loop, or was held.
    Done(Progress),
}

/// Rebases a hallmarked branch onto the latest `base` before it ships.
///
/// - Already on top of it: ship as is.
/// - A clean rebase with the same patch (`git patch-id --stable`) whose
///   gates pass at the new commit: the hallmark is carried to it, and it
///   ships. No review is spent on a change the reviewer already approved.
/// - A clean rebase whose patch changed, or whose gates fail: the rebased
///   commit goes back through the loop (`pulled_back`, then `ready`).
/// - Conflicts: the rebase is undone and the item goes back to
///   development with a rebase request; the Delivery office resolves it
///   with a headless dev run and sends it to review.
fn freshen(
    holder: &str,
    repo: &Repo,
    item: &Item,
    base: &str,
    wt: &std::path::Path,
    head: &str,
) -> Result<Fresh> {
    let id = item.id;
    let Some(target) = crate::delivery::base_ref(wt, base) else {
        // No base to rebase onto here; the ship command finds out.
        return Ok(Fresh::Ship(head.to_string()));
    };
    let upstream = crate::delivery::upstream(repo, id, wt, &target)?;
    let rebased = crate::delivery::rebase(wt, &target.git_ref, &upstream)?;
    let (from, to, old_base) = match rebased {
        crate::delivery::Rebased::UpToDate => return Ok(Fresh::Ship(head.to_string())),
        crate::delivery::Rebased::Failed(why) => {
            return held(
                repo,
                id,
                format!("the rebase onto {} failed: {why}", target.name),
            )
            .map(Fresh::Done);
        }
        crate::delivery::Rebased::Conflict { files } => {
            let _ = git::run(wt, &["rebase", "--abort"]);
            let reason = format!(
                "{} conflicts with {} in {}",
                item.branch,
                target.name,
                if files.is_empty() {
                    "some files".to_string()
                } else {
                    files.join(", ")
                }
            );
            back(
                repo,
                id,
                vec![
                    Body::PulledBack {
                        reason: Some(reason.clone()),
                    },
                    Body::RebaseRequested {
                        onto: base.to_string(),
                        reason: reason.clone(),
                        files,
                    },
                ],
            )?;
            let what = format!("{id} not shipped: {reason}; the Delivery office rebases it");
            repo.hall.live(&what);
            return Ok(Fresh::Done(Progress::worked(what)));
        }
        crate::delivery::Rebased::Clean { from, to, old_base } => (from, to, old_base),
    };
    let same = match (
        git::patch_id(wt, &old_base, &from),
        git::patch_id(wt, &target.git_ref, &to),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    };
    repo.hall.live(&format!(
        "{id} rebased onto {}: {} → {}{}",
        target.name,
        short(&from),
        short(&to),
        if same {
            ", same patch; running the gates"
        } else {
            ", the patch changed"
        }
    ));
    let mut checks = Vec::new();
    if same {
        let renew = || {
            let _ = lease::claim(
                &repo.hall,
                id,
                "shipper",
                holder,
                // Renewed before each gate, so it outlasts the slowest.
                rebase_lease_ttl(&repo.config),
            );
        };
        match crate::assayer::checks::gates_at(
            repo,
            id,
            &to,
            &format!("rebase-{}", short(&to)),
            &renew,
        ) {
            Ok(runs) => checks = runs,
            Err(e) if e.code == crate::error::ErrorCode::Claimed => {
                // Every check slot is busy: put the branch back and try on
                // a later pass.
                let _ = git::run(wt, &["reset", "--hard", &from]);
                return Ok(Fresh::Done(Progress::Idle));
            }
            Err(e) => {
                let _ = git::run(wt, &["reset", "--hard", &from]);
                return Err(e);
            }
        }
    }
    let passed = checks.iter().all(|r| r.exit_code == 0);
    let carried = same && passed;
    let reason = (!carried).then(|| {
        if same {
            let failed: Vec<&str> = checks
                .iter()
                .filter(|r| r.exit_code != 0)
                .map(|r| r.command.as_str())
                .collect();
            format!("the gates failed after the rebase: {}", failed.join(", "))
        } else {
            "the patch changed in the rebase, so it is reviewed again".to_string()
        }
    });
    let rebased_ev = Body::Rebased {
        from: from.clone(),
        to: to.clone(),
        onto: target.name.clone(),
        carried,
        checks,
        reason: reason.clone(),
    };
    if carried {
        repo.hall
            .append_item(id, &Event::new(ACTOR, Some(id), rebased_ev))?;
        crate::stamp::carry(repo, id, &from, &to, ACTOR)?;
        return Ok(Fresh::Ship(to));
    }
    let round = item.round + 1;
    back(
        repo,
        id,
        vec![
            rebased_ev,
            Body::PulledBack {
                reason: reason.clone(),
            },
            Body::Ready {
                sha: to.clone(),
                round,
                note: Some(format!("rebased onto {}", target.name)),
            },
        ],
    )?;
    repo.hall.queue(&crate::journal::Ticket {
        id,
        sha: to.clone(),
        round,
        queued_at: jiff::Timestamp::now(),
    })?;
    let what = format!(
        "{id} not shipped: rebased onto {} at {}; {}; back to review",
        target.name,
        short(&to),
        reason.unwrap_or_default()
    );
    repo.hall.live(&what);
    Ok(Fresh::Done(Progress::worked(what)))
}

/// Appends `bodies` while the item is still hallmarked.
fn back(repo: &Repo, id: ItemId, bodies: Vec<Body>) -> Result<()> {
    repo.hall.transact(id, |it, _| {
        if it.state != State::Hallmarked {
            return Ok((vec![], ()));
        }
        Ok((
            bodies
                .into_iter()
                .map(|b| Event::new(ACTOR, Some(id), b))
                .collect(),
            (),
        ))
    })?;
    Ok(())
}

/// `head`'s work is already in the latest `base`: merging it would change
/// nothing (`git merge-tree`), however the PR was merged (merge, squash or
/// rebase).
fn in_base(wt: &std::path::Path, base: &str, head: &str) -> bool {
    let Some(target) = crate::delivery::base_ref(wt, base) else {
        return false;
    };
    let Ok(tree) = git::run(
        wt,
        &[
            "rev-parse",
            "--verify",
            &format!("{}^{{tree}}", target.git_ref),
        ],
    ) else {
        return false;
    };
    git::run(wt, &["merge-tree", "--write-tree", &target.git_ref, head])
        .is_ok_and(|out| out.lines().next().map(str::trim) == Some(tree.trim()))
}

/// The hallmarked update reached the base through its merged PR: record it
/// as shipped (the item closes), with nothing pushed.
fn merged_already(repo: &Repo, item: &Item, head: &str, url: &str) -> Result<Progress> {
    let id = item.id;
    let (_, shipped) = repo.hall.transact(id, |it, _| {
        if it.state != State::Hallmarked {
            return Ok((vec![], false));
        }
        Ok((
            vec![Event::new(
                ACTOR,
                Some(id),
                Body::Shipped {
                    sha: head.to_string(),
                    pr_url: None,
                },
            )],
            true,
        ))
    })?;
    repo.hall.unqueue(id)?;
    if !shipped {
        return Ok(Progress::Idle);
    }
    let _ = record::write_export(repo, id, None);
    let what = format!("{id} closed: {url} merged with its hallmarked work already in it");
    repo.hall.live(&what);
    Ok(Progress::worked(what))
}

fn held(repo: &Repo, id: ItemId, reason: String) -> Result<Progress> {
    held_as(repo, id, HoldKind::ShipFailed, reason)
}

fn held_as(repo: &Repo, id: ItemId, kind: HoldKind, reason: String) -> Result<Progress> {
    repo.hall.append_item(
        id,
        &Event::new(
            ACTOR,
            Some(id),
            Body::Held {
                kind,
                reason: reason.clone(),
            },
        ),
    )?;
    repo.hall.live(&format!("{id} not shipped: {reason}"));
    Ok(Progress::worked(format!("{id} held: {reason}")))
}

/// The PR URL in the ship command's output: the last `…/pull/<n>` URL, else
/// the last URL.
pub fn pr_url(out: &str) -> Option<String> {
    let urls: Vec<&str> = out
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| "\"'<>()[],;.".contains(c)))
        .filter(|w| w.starts_with("https://") || w.starts_with("http://"))
        .collect();
    let is_pull = |u: &&str| {
        u.split_once("/pull/")
            .is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    urls.iter()
        .rev()
        .find(|u| is_pull(u))
        .or_else(|| urls.last())
        .map(|u| u.to_string())
}

/// The item's title as a conventional commit, typed by the commits it
/// ships (ADR 0035): the squash merge of the PR is what release tooling
/// reads. `freshen` just fetched the base, so this reads it locally.
fn pr_title(wt: &Path, base: &str, head: &str, title: &str) -> String {
    let log = git::run(
        wt,
        &[
            "log",
            "--format=%B%x00",
            &format!("{}..{head}", base_ref(wt, base)),
        ],
    )
    .unwrap_or_default();
    crate::conventional::pr_title(title, log.split('\0').map(str::trim))
}

/// The base as this checkout knows it: `origin/<base>` when fetched.
fn base_ref(wt: &Path, base: &str) -> String {
    let remote = format!("refs/remotes/origin/{base}");
    if git::rev(wt, &remote).is_some() {
        remote
    } else {
        format!("refs/heads/{base}")
    }
}

/// The files the PR changes against its base.
fn changed_files(wt: &Path, base: &str, head: &str) -> Vec<String> {
    git::run(
        wt,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            &format!("{}...{head}", base_ref(wt, base)),
        ],
    )
    .unwrap_or_default()
    .lines()
    .map(str::trim)
    .filter(|l| !l.is_empty())
    .map(String::from)
    .collect()
}

/// The PR description's Risk (ADR 0063, ADR 0097): includes `[merge]` tiers
/// and `[contracts] locked` paths.
pub fn risk_line_for(
    config: &crate::config::Config,
    files: &[String],
    needs_person: Option<&str>,
) -> String {
    let locked = config.contracts.locked_in(files);
    if locked.is_empty()
        || config.contracts.require_approval == crate::config::ContractApproval::Off
    {
        return risk_line(&config.merge, files, needs_person);
    }
    let locked_list = locked
        .iter()
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(", ");
    if config.merge.mode == crate::config::MergeMode::Off {
        let mut s = risk_line(&config.merge, files, needs_person);
        s.push_str(&format!(
            " Touches locked contract{} {locked_list} (`[contracts] locked`).",
            if locked.len() == 1 { "" } else { "s" }
        ));
        return s;
    }
    let mut parts = Vec::new();
    let lit_paths = config.merge_lit_paths(files);
    if !lit_paths.is_empty() {
        parts.push(format!(
            "A person merges it: touches {}.",
            lit_paths
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let (from_merge, _) = config.merge.approvals_needed(files);
    let (needed, tiered, _) = config.effective_approvals_needed(files);
    if needed > 0 {
        let mut why = Vec::new();
        if !tiered.is_empty() {
            why.push(format!(
                "{} (`[merge] {}`)",
                tiered
                    .iter()
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                if from_merge == 1 {
                    "one_approval"
                } else {
                    "two_approvals"
                }
            ));
        }
        if config.contracts.require_approval.min_approvals() > 0 {
            why.push(format!("{locked_list} (`[contracts] locked`)"));
        }
        parts.push(format!(
            "Needs {} approval{} from people before it merges: touches {}.",
            needed,
            if needed == 1 { "" } else { "s" },
            why.join(" and ")
        ));
    }
    if let Some(r) = needs_person.map(str::trim).filter(|r| !r.is_empty()) {
        if config.merge.reviewer_holds() {
            parts.push(format!("The reviewer asked for a person's approval: {r}"));
        } else {
            parts.push(format!(
                "Noted, not held (`[merge] needs_person = \"note\"`); the reviewer asked for a \
                 person: {r}"
            ));
        }
    }
    if parts.is_empty() {
        risk_line(&config.merge, files, needs_person)
    } else {
        parts.join(" ")
    }
}

/// The PR description's Risk (ADR 0063): who has to approve the merge and
/// why, from the paths it touches and the reviewer's word.
pub fn risk_line(
    merge: &crate::config::Merge,
    files: &[String],
    needs_person: Option<&str>,
) -> String {
    // With the merger off nothing gates the merge: a person merges every PR,
    // so the tiers promise nothing (ADR 0063).
    if merge.mode == crate::config::MergeMode::Off {
        let mut s = String::from("A person merges it: `[merge] mode` is off.");
        if let Some(r) = needs_person.map(str::trim).filter(|r| !r.is_empty()) {
            s.push_str(&format!(" The reviewer asked for a person's approval: {r}"));
        }
        return s;
    }
    let lit = crate::assayer::base::globset(&merge.lit);
    let lit_paths: Vec<&String> = files.iter().filter(|f| lit.is_match(f)).collect();
    let (needed, tiered) = merge.approvals_needed(files);
    let mut parts = Vec::new();
    if !lit_paths.is_empty() {
        parts.push(format!(
            "A person merges it: touches {} (`[merge] lit`).",
            lit_paths
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if needed > 0 {
        parts.push(format!(
            "Needs {} approval{} from people before it merges: touches {} (`[merge] {}`).",
            needed,
            if needed == 1 { "" } else { "s" },
            tiered
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", "),
            if needed == 1 {
                "one_approval"
            } else {
                "two_approvals"
            }
        ));
    }
    if let Some(r) = needs_person.map(str::trim).filter(|r| !r.is_empty()) {
        if merge.reviewer_holds() {
            parts.push(format!("The reviewer asked for a person's approval: {r}"));
        } else {
            parts.push(format!(
                "Noted, not held (`[merge] needs_person = \"note\"`); the reviewer asked for a \
                 person: {r}"
            ));
        }
    }
    if parts.is_empty() {
        "Low: touches no path that needs a person, and the reviewer asked for none; it merges \
         on its hallmark once CI is green."
            .into()
    } else {
        parts.join(" ")
    }
}

/// The subjects of the commits the PR ships, oldest first, merges left out.
fn commit_subjects(wt: &Path, base: &str, head: &str) -> Vec<String> {
    git::run(
        wt,
        &[
            "log",
            "--reverse",
            "--no-merges",
            "--format=%s",
            &format!("{}..{head}", base_ref(wt, base)),
        ],
    )
    .unwrap_or_default()
    .lines()
    .map(str::trim)
    .filter(|l| !l.is_empty())
    .map(String::from)
    .collect()
}

/// Marks Hallmark's review comment on a PR: the Delivery office never reads
/// it as feedback.
pub const REVIEW_MARK: &str = "<!-- hallmark:review -->";

/// The PR description (ADR 0039, 0057, 0063): What, Why, How, Testing, How
/// to revert and Risk, and the issue it closes. No review: that goes in a comment
/// ([`review_comment`]).
///
/// - What: the author's summary (`propose-ready --summary`), else the title.
/// - Why: `propose-ready --why`, else the request, else the issue.
/// - How: `propose-ready --how`, else the commits.
/// - Testing: `propose-ready --tested`, then the gates that passed on the
///   hallmarked commit.
/// - How to revert: `propose-ready --revert` when given, then always a
///   `git revert` line for the commit the PR lands as.
/// - Risk: its merge tier ([`risk_line`]): a person merges it, the approvals
///   it needs and why, or low.
///
/// `review_posted` is whether a review comment will be posted; when it isn't,
/// the footer says the review stays local.
pub fn pr_body(
    item: &Item,
    events: &[Event],
    commits: &[String],
    base: &str,
    risk: &str,
    review_posted: bool,
) -> String {
    let proposed = events.iter().rev().find_map(|e| match &e.body {
        Body::ProposedReady {
            why,
            how,
            tested,
            revert,
            ..
        } => Some((why.clone(), how.clone(), tested.clone(), revert.clone())),
        _ => None,
    });
    let (why, how, tested, revert) = proposed.unwrap_or_default();
    // A follow-up's request is generated (PR feedback, CI logs): never the
    // Why. It gets a one-line pointer to the PR instead.
    let follow_up = events.iter().find_map(|e| match &e.body {
        Body::Created {
            follow_up: Some(url),
            ..
        } => Some(format!("Follow-up to {url}.")),
        _ => None,
    });
    // Otherwise the request, with any scope the Lead added (ADR 0068).
    let request = follow_up.or_else(|| crate::event::request_of(events));
    let criteria = crate::event::criteria_of(events);
    let mut s = String::new();
    let what = item
        .summary
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(&item.title);
    let _ = writeln!(s, "## What\n\n{}\n", what.trim());

    let why = why
        .or(request)
        .filter(|w| !w.trim().is_empty())
        .or_else(|| item.issue.as_ref().map(|i| format!("Issue #{}.", i.number)))
        .unwrap_or_else(|| item.title.clone());
    let _ = writeln!(s, "## Why\n\n{}\n", why.trim());
    if !criteria.is_empty() {
        let _ = writeln!(s, "Acceptance criteria:\n");
        for c in &criteria {
            let _ = writeln!(s, "- [ ] {c}");
        }
        s.push('\n');
    }

    let _ = writeln!(s, "## How\n");
    match how.filter(|h| !h.trim().is_empty()) {
        Some(h) => {
            let _ = writeln!(s, "{}", h.trim());
        }
        None if !commits.is_empty() => {
            for c in commits {
                let _ = writeln!(s, "- {c}");
            }
        }
        None => {
            let _ = writeln!(s, "See the commits.");
        }
    }

    // Testing: what the author said, then the gates that passed last. The
    // gates are the repository's own checks, not the review.
    let _ = writeln!(s, "\n## Testing\n");
    if let Some(t) = tested.filter(|t| !t.trim().is_empty()) {
        let _ = writeln!(s, "{}\n", t.trim());
    }
    let gates: Option<Vec<String>> = events.iter().rev().find_map(|e| match &e.body {
        Body::Checks {
            passed: true, runs, ..
        } => Some(runs.iter().map(|r| format!("`{}`", r.command)).collect()),
        _ => None,
    });
    match gates {
        Some(g) if !g.is_empty() => {
            let _ = writeln!(
                s,
                "The repository's gates passed on this commit: {}.",
                g.join(", ")
            );
        }
        Some(_) => {
            let _ = writeln!(s, "This repository has no gates configured.");
        }
        None => {
            let _ = writeln!(s, "No gate run is recorded for this commit.");
        }
    }

    let _ = writeln!(s, "\n## How to revert\n");
    match revert.filter(|r| !r.trim().is_empty()) {
        Some(r) => {
            let _ = writeln!(
                s,
                "{}\n\nAlso `git revert` the commit this PR lands as on `{base}`.",
                r.trim()
            );
        }
        None => {
            let _ = writeln!(
                s,
                "`git revert` the commit this PR lands as on `{base}`; the author listed no other steps."
            );
        }
    }
    let _ = writeln!(s, "\n## Risk\n\n{}", risk.trim());
    if let Some(i) = &item.issue {
        let _ = writeln!(s, "\nCloses #{}", i.number);
    }
    if review_posted {
        let _ = writeln!(
            s,
            "\n---\n\nReviewed and hallmarked as {}: the review is in the comments.",
            item.id
        );
    } else {
        let _ = writeln!(
            s,
            "\n---\n\nReviewed and hallmarked as {0}: the review stays local (`hall export {0}`).",
            item.id
        );
    }
    s
}

/// The review as a PR comment (ADR 0039): the verdict, every finding and
/// how it was settled, the checks and the usage. On an update of a PR
/// already shipped (`update: true`), it covers what happened since: why
/// the item came back, and the findings raised or settled since.
pub fn review_comment(item: &Item, events: &[Event], update: bool) -> String {
    let id = item.id;
    let mut s = String::new();
    // Where the previous ship was, for an update.
    let last_ship = update
        .then(|| {
            events
                .iter()
                .rposition(|e| matches!(e.body, Body::Shipped { .. }))
        })
        .flatten();
    let shipped_round = last_ship.map_or(0, |i| {
        events[..i]
            .iter()
            .filter_map(|e| match &e.body {
                Body::Verdict { round, .. } => Some(*round),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    });
    let approval = events.iter().rev().find_map(|e| match &e.body {
        Body::Verdict {
            verdict: VerdictKind::Approve,
            summary,
            reviewer,
            round,
            ..
        } => Some((summary.clone(), reviewer.clone(), *round, e.actor.clone())),
        _ => None,
    });

    let _ = writeln!(s, "{REVIEW_MARK}");
    let _ = writeln!(
        s,
        "## Hallmark review{}: approved\n",
        if last_ship.is_some() {
            " of this update"
        } else {
            ""
        }
    );
    match &approval {
        Some((summary, reviewer, round, actor)) => {
            if let Some(t) = summary {
                let _ = writeln!(s, "{}\n", t.trim());
            }
            let _ = writeln!(
                s,
                "Hallmarked at `{}` in round {round} after {} rejected review{}{}.",
                short(item.hallmark_sha.as_deref().unwrap_or("?")),
                item.rejects,
                if item.rejects == 1 { "" } else { "s" },
                reviewer
                    .as_deref()
                    .map(|r| format!(", reviewed by {r}"))
                    .unwrap_or_default()
            );
            // Blocking findings a second model refuted in the approving
            // round: the summary above is the reviewer's, written before.
            for e in events {
                if let Body::Verified {
                    round: r,
                    model,
                    checked,
                    dropped,
                    ..
                } = &e.body
                    && r == round
                    && !dropped.is_empty()
                {
                    let _ = writeln!(
                        s,
                        "\nThe verifier ({}) checked {checked} blocking finding{} and dropped \
                         {}, so the approval followed the verifier, not the summary above:",
                        model.as_deref().unwrap_or("a second model"),
                        if *checked == 1 { "" } else { "s" },
                        dropped.len()
                    );
                    for d in dropped {
                        let _ = writeln!(
                            s,
                            "- {} · {} · `{}:{}` · {}: {}",
                            d.severity.as_str(),
                            d.lens.as_str(),
                            d.file,
                            d.line,
                            d.title.trim(),
                            d.reason.trim()
                        );
                    }
                }
            }
            if let Some(who) = crate::assayer::verdict::override_by(actor) {
                if who == "you" {
                    let _ = writeln!(
                        s,
                        "\n**A human override**: {who} approved it with `hall verdict`; \
                         the assayer did not."
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "\nRecorded by {who} with `hall verdict`, not the assayer."
                    );
                }
            }
        }
        None => {
            let _ = writeln!(s, "Hallmarked after {} rounds.", item.round);
        }
    }
    // The approval carried across a rebase onto the latest base.
    let carried = events.iter().rev().find_map(|e| match &e.body {
        Body::Rebased {
            from,
            onto,
            carried: true,
            to,
            checks,
            ..
        } if item.hallmark_sha.as_deref() == Some(to.as_str()) => Some((
            from.clone(),
            onto.clone(),
            !checks.is_empty() && checks.iter().all(|c| c.cached),
        )),
        _ => None,
    });
    // After such a rebase the commits a fix claimed were never pushed.
    let rebased_onto = carried.as_ref().map(|(_, onto, _)| onto.clone());
    if let Some((from, onto, all_cached)) = carried {
        let gates = if all_cached {
            "the gates had passed on this tree before (cached), so none ran again"
        } else {
            "the gates passed again"
        };
        let _ = writeln!(
            s,
            "\nRebased onto `{onto}` before shipping: the patch is identical to the approved `{}` \
             and {gates}.",
            short(&from)
        );
    }

    if let Some(i) = last_ship {
        let why = reasons(&events[i + 1..]);
        if !why.is_empty() {
            let _ = writeln!(s, "\n### Why it was reviewed again\n");
            for w in why {
                let _ = writeln!(s, "{w}");
            }
        }
    }

    let ledger = Ledger::from_events(events);
    let mut tracked: Vec<_> = ledger
        .findings
        .iter()
        .filter(|t| {
            t.finding.round > shipped_round
                || t.settled_round.is_some_and(|r| r > shipped_round)
                || t.status == crate::findings::Status::Open
        })
        .collect();
    tracked.sort_by_key(|t| {
        (
            t.status != crate::findings::Status::Open,
            t.finding.severity,
        )
    });
    let _ = writeln!(s, "\n### Findings\n");
    if tracked.is_empty() {
        let _ = writeln!(s, "None.");
    }
    for t in tracked {
        let f = &t.finding;
        let _ = writeln!(
            s,
            "- **{}** {}{} · {} · `{}:{}` · {}",
            f.id,
            f.severity.as_str(),
            if f.pre_existing {
                " (pre-existing)"
            } else {
                ""
            },
            f.lens.as_str(),
            f.file,
            f.line,
            f.title.trim()
        );
        let note = t
            .note
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| format!(" The reviewer: {}", crate::output::clip(n, 200)))
            .unwrap_or_default();
        let outcome = match t.status {
            crate::findings::Status::Fixed => format!(
                "Fixed{}{}.{note}",
                match (&rebased_onto, t.claimed_by.as_deref()) {
                    (Some(onto), _) => format!(" before the rebase onto `{onto}`"),
                    (None, Some(c)) => format!(" in `{}`", short(c)),
                    (None, None) => String::new(),
                },
                t.settled_round
                    .map(|r| format!(", confirmed in round {r}"))
                    .unwrap_or_default()
            ),
            crate::findings::Status::Withdrawn => format!(
                "Withdrawn{}.{note}",
                t.settled_round
                    .map(|r| format!(" in round {r}"))
                    .unwrap_or_default()
            ),
            crate::findings::Status::Open => {
                let fix = if f.fix.trim().is_empty() {
                    String::new()
                } else {
                    format!(" Suggested: {}", crate::output::clip(&f.fix, 200))
                };
                if f.pre_existing {
                    format!(
                        "Still open (pre-existing: not introduced by this change, and not its \
                         to fix).{fix}"
                    )
                } else {
                    format!("Still open ({} rides along).{fix}", f.severity.as_str())
                }
            }
        };
        let _ = writeln!(s, "  - {outcome}");
        if let Some(d) = &t.dispute {
            let _ = writeln!(
                s,
                "  - Disputed by the fixer: {}",
                crate::output::clip(d, 200)
            );
        }
    }

    let checks = events.iter().rev().find_map(|e| match &e.body {
        Body::Checks {
            passed: true, runs, ..
        } => Some(runs.clone()),
        _ => None,
    });
    let _ = writeln!(s, "\n### Checks\n");
    match checks {
        Some(runs) if !runs.is_empty() => {
            for r in runs {
                let _ = writeln!(
                    s,
                    "- `{}` passed ({:.1}s{})",
                    r.command,
                    r.duration_ms as f64 / 1000.0,
                    if r.cached { ", cached" } else { "" }
                );
            }
        }
        _ => {
            let _ = writeln!(s, "No gates are configured.");
        }
    }
    let usage = record::usage_by_role(events);
    if !usage.is_empty() {
        let tokens: u64 = usage.iter().map(|u| u.2).sum();
        let cost: f64 = usage.iter().map(|u| u.3).sum();
        let mut roles: Vec<(String, f64)> = Vec::new();
        for (role, _, _, c) in &usage {
            match roles.iter_mut().find(|(r, _)| r == role) {
                Some(x) => x.1 += c,
                None => roles.push((role.clone(), *c)),
            }
        }
        let by: Vec<String> = roles
            .iter()
            .map(|(r, c)| format!("{r} {}", crate::usage::fmt_usd(*c)))
            .collect();
        let _ = writeln!(
            s,
            "\n### Usage\n\n{} tokens · {} at list price ({})",
            crate::usage::fmt_tokens(tokens),
            crate::usage::fmt_usd(cost),
            by.join(", ")
        );
    }
    let _ = writeln!(
        s,
        "\n---\n\nThe full record stays local: `hall export {id}`."
    );
    s
}

/// Why a shipped item came back through review, from the events since it
/// shipped: the PR comments it addressed, red CI, a conflict, or, when none
/// of those, a person reopening it.
fn reasons(events: &[Event]) -> Vec<String> {
    let mut out = Vec::new();
    let mut reopened = false;
    for e in events {
        match &e.body {
            Body::FeedbackRequested { comments, .. } => {
                out.push(format!(
                    "- It addressed {} PR comment{}:",
                    comments.len(),
                    if comments.len() == 1 { "" } else { "s" }
                ));
                for c in comments {
                    let at = match (&c.path, c.line) {
                        (Some(p), Some(l)) => format!(" on `{p}:{l}`"),
                        (Some(p), None) => format!(" on `{p}`"),
                        _ => String::new(),
                    };
                    out.push(format!(
                        "  - @{}{at}: {}",
                        c.author,
                        crate::output::clip(&c.body, 160)
                    ));
                }
            }
            Body::CiFixRequested { failing, .. } => {
                let names: Vec<String> = failing.iter().map(|f| format!("`{}`", f.name)).collect();
                out.push(format!("- It fixed failing CI: {}.", names.join(", ")));
            }
            Body::RebaseRequested { onto, reason, .. } => {
                out.push(format!(
                    "- It was rebased onto `{onto}`: {}.",
                    reason.trim().trim_end_matches('.')
                ));
            }
            Body::Reopened { .. } => reopened = true,
            // Back on its PR unchanged (ADR 0047): what came before was
            // never shipped.
            Body::Restored { .. } => {
                out.clear();
                reopened = false;
            }
            _ => {}
        }
    }
    if out.is_empty() && reopened {
        out.push("- It was reopened for more work.".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_gate_gets_a_rebase_lease_longer_than_itself() {
        let c = crate::config::Config::parse("gates = [{ cmd = 'cargo test', timeout = '2h' }]\n")
            .unwrap();
        assert!(rebase_lease_ttl(&c).as_secs() > 7200);
        assert!(rebase_lease_ttl(&crate::config::Config::default()).as_secs() < 7200);
    }
    use serde_json::{Value, json};

    fn item(follow_up: Option<&str>) -> Item {
        let now = jiff::Timestamp::now();
        let mut v = json!({
            "id": "H-0042", "title": "Retry webhooks", "state": "hallmarked",
            "branch": "hm/H-0042-retry", "worktree": "/w", "base": "main",
            "created_at": now, "updated_at": now, "state_since": now,
            "round": 4, "rejects": 1, "hallmark_sha": "def5678def5678",
            "adopted": false, "events": 0,
            "pr_url": "https://github.com/acme/app/pull/12",
        });
        if let Some(u) = follow_up {
            v["follow_up"] = json!(u);
        }
        serde_json::from_value(v).unwrap()
    }

    fn ev(body: Value) -> Event {
        Event::new(
            "test",
            Some(ItemId(42)),
            serde_json::from_value(body).unwrap(),
        )
    }

    fn finding(id: &str, round: u32) -> Value {
        json!({"id": id, "round": round, "lens": "correctness", "severity": "major",
            "file": "a.rs", "line": 1, "title": format!("Title {id}"),
            "scenario": "s", "fix": "f"})
    }

    fn verdict(round: u32, kind: &str, found: Vec<Value>, prior: Value) -> Event {
        let mut e = ev(
            json!({"event": "verdict", "sha": "abc1234", "round": round, "verdict": kind,
            "findings": found, "prior": prior,
            "counts": {"blocker": 0, "major": 0, "minor": 0, "nit": 0}}),
        );
        e.actor = "assayer".into();
        e
    }

    #[test]
    fn a_human_approval_is_named_as_an_override() {
        let mut events = vec![verdict(1, "approve", vec![], json!([]))];
        let c = review_comment(&item(None), &events, false);
        assert!(!c.contains("human override"), "{c}");
        assert!(!c.contains("`hall verdict`"), "{c}");
        events[0].actor = "you".into();
        let c = review_comment(&item(None), &events, false);
        assert!(
            c.contains(
                "**A human override**: you approved it with `hall verdict`; the assayer did not."
            ),
            "{c}"
        );
        events[0].actor = "agent".into();
        let c = review_comment(&item(None), &events, false);
        assert!(!c.contains("human override"), "{c}");
        assert!(
            c.contains("Recorded by agent with `hall verdict`, not the assayer."),
            "{c}"
        );
    }

    #[test]
    fn an_approval_the_verifier_produced_names_what_it_dropped() {
        let events = vec![
            ev(json!({"event": "verified", "sha": "abc1234", "round": 1,
                "model": "claude-sonnet-5-5", "checked": 1,
                "dropped": [{"lens": "correctness", "severity": "blocker",
                    "file": "retry.rs", "line": 3, "title": "Two workers can retry",
                    "reason": "retry.rs:3 takes the row lock"}]})),
            verdict(1, "approve", vec![], json!([])),
        ];
        let c = review_comment(&item(None), &events, false);
        assert!(
            c.contains("The verifier (claude-sonnet-5-5) checked 1 blocking finding and dropped 1"),
            "{c}"
        );
        assert!(
            c.contains("- blocker · correctness · `retry.rs:3` · Two workers can retry: retry.rs:3 takes the row lock"),
            "{c}"
        );
        // A verification from another round isn't this approval's.
        let events = vec![events[0].clone(), verdict(2, "approve", vec![], json!([]))];
        let c = review_comment(&item(None), &events, false);
        assert!(!c.contains("The verifier"), "{c}");
    }

    /// F1 raised and fixed, shipped, then F2 raised and fixed after `since`.
    fn updated(since: Value) -> Vec<Event> {
        vec![
            verdict(1, "changes", vec![finding("F1", 1)], json!([])),
            verdict(
                2,
                "approve",
                vec![],
                json!([{"id": "F1", "status": "fixed"}]),
            ),
            ev(
                json!({"event": "shipped", "sha": "abc1234", "pr_url": "https://github.com/acme/app/pull/12"}),
            ),
            ev(since),
            verdict(3, "changes", vec![finding("F2", 3)], json!([])),
            verdict(
                4,
                "approve",
                vec![],
                json!([{"id": "F2", "status": "fixed"}]),
            ),
        ]
    }

    #[test]
    fn a_restored_ci_fix_is_not_claimed_by_the_next_update() {
        let events = vec![
            ev(json!({"event": "ci_fix_requested",
                "pr_url": "https://github.com/acme/app/pull/12",
                "failing": [{"name": "test (windows-latest)"}]})),
            ev(json!({"event": "restored",
                "pr_url": "https://github.com/acme/app/pull/12",
                "sha": "abc1234", "reason": "CI passed on a re-run"})),
            ev(json!({"event": "reopened", "pr_url": "u", "pr_head": "h",
                "base": "main", "worktree": "/w"})),
        ];
        let why = reasons(&events);
        assert_eq!(why, vec!["- It was reopened for more work.".to_string()]);
    }

    #[test]
    fn an_update_lists_only_the_findings_since_the_last_ship() {
        let events = updated(json!({"event": "ci_fix_requested",
            "pr_url": "https://github.com/acme/app/pull/12",
            "failing": [{"name": "test"}]}));
        let c = review_comment(&item(None), &events, true);
        assert!(c.contains("- It fixed failing CI: `test`."), "{c}");
        assert!(c.contains("**F2**"), "{c}");
        assert!(!c.contains("**F1**"), "settled before the last ship:\n{c}");
        // A first review lists everything.
        let first = review_comment(&item(None), &events, false);
        assert!(
            first.contains("**F1**") && first.contains("**F2**"),
            "{first}"
        );
    }

    #[test]
    fn a_cached_check_says_so_in_the_comment() {
        let mut events = updated(json!({"event": "rebase_requested", "onto": "main",
            "reason": "r"}));
        events.push(ev(json!({"event": "checks", "sha": "abc1234", "round": 4,
        "passed": true, "runs": [
            {"command": "cargo test", "exit_code": 0, "duration_ms": 2500, "cached": true},
            {"command": "cargo fmt", "exit_code": 0, "duration_ms": 1000}
        ]})));
        let c = review_comment(&item(None), &events, false);
        assert!(c.contains("- `cargo test` passed (2.5s, cached)"), "{c}");
        assert!(c.contains("- `cargo fmt` passed (1.0s)"), "{c}");
    }

    #[test]
    fn a_carried_rebase_served_from_the_cache_does_not_say_the_gates_ran() {
        let rebased = |cached: bool| {
            let mut events = updated(json!({"event": "reopened", "pr_url": "u", "pr_head": "h",
                "base": "main", "worktree": "/w"}));
            events.push(ev(json!({"event": "rebased", "from": "abc1234",
                "to": "def5678def5678", "onto": "origin/main", "carried": true,
                "checks": [{"command": "cargo test", "exit_code": 0, "duration_ms": 1,
                    "cached": cached}]})));
            events
        };
        let c = review_comment(&item(None), &rebased(true), false);
        assert!(c.contains("passed on this tree before (cached)"), "{c}");
        assert!(!c.contains("passed again"), "{c}");
        let c = review_comment(&item(None), &rebased(false), false);
        assert!(c.contains("the gates passed again"), "{c}");
    }

    #[test]
    fn an_update_after_a_rebase_says_so() {
        let events = updated(json!({"event": "rebase_requested", "onto": "main",
            "reason": "the branch conflicts with main."}));
        let c = review_comment(&item(None), &events, true);
        assert!(
            c.contains("- It was rebased onto `main`: the branch conflicts with main."),
            "{c}"
        );
    }

    #[test]
    fn a_fix_before_a_carried_rebase_isnt_named_by_its_old_sha() {
        let mut events = updated(json!({"event": "reopened", "pr_url": "u", "pr_head": "h",
            "base": "main", "worktree": "/w"}));
        events.push(ev(
            json!({"event": "fix_submitted", "sha": "abc1234", "fixes": ["F1"]}),
        ));
        events.push(ev(
            json!({"event": "rebased", "from": "abc1234", "to": "def5678def5678",
            "onto": "origin/main", "carried": true}),
        ));
        let c = review_comment(&item(None), &events, false);
        assert!(
            c.contains("Rebased onto `origin/main` before shipping"),
            "{c}"
        );
        assert!(
            c.contains("Fixed before the rebase onto `origin/main`"),
            "{c}"
        );
        assert!(!c.contains("Fixed in `"), "{c}");
    }

    #[test]
    fn a_pre_existing_finding_is_marked_and_not_the_changes_to_fix() {
        let mut old = finding("F1", 1);
        old["pre_existing"] = json!(true);
        old["title"] = json!("Old race");
        let events = vec![verdict(1, "approve", vec![old], json!([]))];
        let c = review_comment(&item(None), &events, false);
        assert!(
            c.contains("- **F1** major (pre-existing) · correctness · `a.rs:1` · Old race"),
            "{c}"
        );
        assert!(
            c.contains(
                "Still open (pre-existing: not introduced by this change, and not its to fix)."
            ),
            "{c}"
        );
        assert!(!c.contains("rides along"), "{c}");
    }

    #[test]
    fn a_follow_ups_why_is_a_pointer_not_the_generated_request() {
        let events = vec![ev(json!({"event": "created", "title": "t", "branch": "b",
            "worktree": "/w", "base": "main",
            "request": "Follow-up to PR #12\nReview feedback:\n- @me: Hallmark review",
            "follow_up": "https://github.com/acme/app/pull/12"}))];
        let u = "https://github.com/acme/app/pull/12";
        let b = pr_body(&item(Some(u)), &events, &[], "main", "Low.", true);
        assert!(b.contains(&format!("## Why\n\nFollow-up to {u}.\n")), "{b}");
        assert!(
            !b.contains("Review feedback") && !b.contains("Hallmark review"),
            "{b}"
        );
    }

    #[test]
    fn the_why_includes_scope_the_lead_added() {
        let events = vec![
            ev(json!({"event": "created", "title": "t", "branch": "b",
                "worktree": "/w", "base": "main", "request": "Retry failed webhooks"})),
            ev(json!({"event": "scope_added", "request": "Cap retries at 6"})),
        ];
        let b = pr_body(&item(None), &events, &[], "main", "Low.", true);
        assert!(
            b.contains("## Why\n\nRetry failed webhooks\n\nAdded scope: Cap retries at 6\n"),
            "{b}"
        );
    }

    #[test]
    fn the_pr_lists_the_acceptance_criteria() {
        let events = vec![
            ev(json!({"event": "created", "title": "t", "branch": "b",
                "worktree": "/w", "base": "main", "request": "Retry failed webhooks",
                "criteria": ["retries with backoff"]})),
            ev(
                json!({"event": "scope_added", "request": "Cap retries at 6",
                "criteria": ["stops after 6 attempts"]}),
            ),
        ];
        let b = pr_body(&item(None), &events, &[], "main", "Low.", true);
        assert!(
            b.contains(
                "Acceptance criteria:\n\n- [ ] retries with backoff\n- [ ] stops after 6 attempts\n"
            ),
            "{b}"
        );
    }

    #[test]
    fn the_risk_line_names_the_tier_its_paths_and_the_reviewers_reason() {
        let mut m = crate::config::Merge {
            lit: vec![".github/".into()],
            one_approval: vec!["billing/".into()],
            two_approvals: vec!["installer/".into()],
            mode: crate::config::MergeMode::Auto,
            ..Default::default()
        };
        let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // With the merger off a person merges, and the tiers promise nothing.
        let off = crate::config::Merge {
            mode: crate::config::MergeMode::Off,
            ..m.clone()
        };
        assert_eq!(
            risk_line(&off, &f(&["billing/charge.rs"]), None),
            "A person merges it: `[merge] mode` is off."
        );
        assert!(risk_line(&m, &f(&["src/a.rs"]), None).starts_with("Low: touches no path"));
        assert_eq!(
            risk_line(&m, &f(&["billing/charge.rs", "src/a.rs"]), None),
            "Needs 1 approval from people before it merges: touches `billing/charge.rs` (`[merge] one_approval`)."
        );
        // The highest tier wins; lit is said on its own.
        assert_eq!(
            risk_line(
                &m,
                &f(&["billing/charge.rs", "installer/setup.sh", ".github/ci.yml"]),
                None
            ),
            "A person merges it: touches `.github/ci.yml` (`[merge] lit`). Needs 2 approvals from people before it merges: touches `installer/setup.sh` (`[merge] two_approvals`)."
        );
        assert_eq!(
            risk_line(&m, &f(&["src/a.rs"]), Some(" it changes the updater ")),
            "The reviewer asked for a person's approval: it changes the updater"
        );
        // With `needs_person = "note"` (ADR 0072) the request is written
        // down, not promised as a wait.
        let note = crate::config::Merge {
            needs_person: crate::config::NeedsPerson::Note,
            ..m.clone()
        };
        assert_eq!(
            risk_line(&note, &f(&["src/a.rs"]), Some(" it changes the updater ")),
            "Noted, not held (`[merge] needs_person = \"note\"`); the reviewer asked for a \
             person: it changes the updater"
        );
        m.one_approval.clear();
        assert!(risk_line(&m, &f(&["billing/charge.rs"]), Some("")).starts_with("Low:"));
        assert_eq!(
            m.approvals_needed(&f(&["installer/x", "billing/y"])),
            (2, f(&["installer/x"]))
        );
        assert_eq!(m.approvals_needed(&f(&["src/a.rs"])), (0, vec![]));
    }

    #[test]
    fn the_footer_says_when_no_review_is_posted() {
        let b = pr_body(&item(None), &[], &[], "main", "Low.", false);
        assert!(
            b.contains("the review stays local (`hall export H-0042`)"),
            "{b}"
        );
        assert!(!b.contains("in the comments"), "{b}");
        let b = pr_body(&item(None), &[], &[], "main", "Low.", true);
        assert!(b.contains("the review is in the comments"), "{b}");
    }

    #[test]
    fn how_to_revert_names_the_base_the_pr_targets() {
        let mut it = item(None);
        it.base = "hm/H-0050-retry".into();
        let b = pr_body(&it, &[], &[], "main", "Low.", true);
        assert!(b.contains("on `main`"), "{b}");
        assert!(!b.contains("hm/H-0050-retry"), "{b}");
    }

    #[test]
    fn pr_urls() {
        assert_eq!(
            pr_url("Creating pull request…\nhttps://github.com/acme/app/pull/42\n").as_deref(),
            Some("https://github.com/acme/app/pull/42")
        );
        // A real PR beats a later "create a PR" link; trailing dots go.
        assert_eq!(
            pr_url("opened https://github.com/acme/app/pull/7. see https://github.com/acme/app/pull/new/x")
                .as_deref(),
            Some("https://github.com/acme/app/pull/7")
        );
        assert_eq!(
            pr_url("done: <https://git.example.com/merge_requests/3>").as_deref(),
            Some("https://git.example.com/merge_requests/3")
        );
        assert_eq!(pr_url("Everything up-to-date"), None);
    }
}
