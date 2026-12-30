//! The Builder (ADR 0084): develops an item nobody works on, in its
//! worktree, with a headless run. Off unless `builder = true`.
//!
//! One tick claims one item in development that no session works on and runs
//! the `builder` plugin agent with the request, the criteria and the Lead's
//! advice. As with the fixer, **a script decides when it's done**: the item
//! left development because the run called `hall propose-ready`, or the run
//! failed. The next tick retries once; the second failure holds the item.
//!
//! A new project's foundation gets a tick of the Architect first
//! ([`crate::architect`]).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::{SignedDuration, Timestamp};

use crate::architect;
use crate::config::{Role, Sandbox};
use crate::error::Result;
use crate::event::{Body, Event, short};
use crate::item::{HoldKind, Item, ItemId, State};
use crate::lease;
use crate::repo::Repo;
use crate::runner::{self, Failure, Metered};
use crate::worker::{Progress, WorkerCtx};

/// The run role, the lease role and the actor of the Builder's events.
pub const ACTOR: &str = "builder";

/// How long an item is in development before the Builder takes it: a session
/// that just ran `hall new` or `hall start` joins it within this.
const GRACE: SignedDuration = SignedDuration::from_secs(60);

/// Whether the Builder may develop `i`: in development, no session on it,
/// not someone's adopted branch, and no Delivery office work waiting.
/// Parallel parts and their parents belong to the session that split them.
pub fn buildable(i: &Item, items: &[Item], now: Timestamp) -> bool {
    i.state == State::Development
        && !i.attended
        && !i.adopted
        && i.hold.is_none()
        && i.parent.is_none()
        && i.rebase.is_none()
        && i.feedback.is_none()
        && i.ci_fix.is_none()
        && now.duration_since(i.state_since) >= GRACE
        && !items.iter().any(|c| c.parent == Some(i.id))
}

pub fn tick(ctx: &WorkerCtx) -> Result<Progress> {
    let repo = ctx.repo;
    if !repo.config.builder {
        return Ok(Progress::Idle);
    }
    let ttl =
        SignedDuration::from_secs(repo.config.budget.timeout_secs(Role::Builder).max(60) + 600);
    let Some((item, held)) = lease::claim_next(repo, ACTOR, &ctx.holder, ttl, None)? else {
        return Ok(Progress::Idle);
    };
    // Folded fresh under the lease: a session may have joined since.
    let r = if buildable(&item, &[], crate::worker::now()) {
        work(ctx, &item, &held)
    } else {
        Ok(Progress::Idle)
    };
    let _ = lease::release(&repo.hall, item.id, &ctx.holder);
    r
}

fn work(ctx: &WorkerCtx, item: &Item, held: &lease::Lease) -> Result<Progress> {
    let repo = ctx.repo;
    let id = item.id;
    let wt = PathBuf::from(&item.worktree);
    if !wt.is_dir() {
        return hold(
            repo,
            item,
            format!(
                "the worktree {} is missing; the Builder can't work",
                item.worktree
            ),
        );
    }
    let events = repo.hall.read_item(id)?;
    // Changes no Builder run left are someone's work, never ours to commit:
    // any written after its last run here ended.
    let dirty = crate::git::changed(&wt, true)?;
    let last = last_run(repo, id, item.state_since);
    // A note left uncommitted by an interrupted Architect step is its own.
    let resumable = |f: &String| f == architect::NOTE && architect::own_note(repo, id, &wt);
    let theirs: Vec<&str> = dirty
        .iter()
        .filter(|f| !resumable(f))
        .filter(|f| last.is_none_or(|end| written(&wt, f).is_none_or(|t| t > end)))
        .map(String::as_str)
        .collect();
    if !theirs.is_empty() {
        return hold(
            repo,
            item,
            format!(
                "someone is changing its worktree ({}); the Builder leaves it alone",
                theirs.join(", ")
            ),
        );
    }

    // A new project's stack is picked before anything is built on it.
    let designed = architect::designs(repo, &events)?;
    let noted = designed && architect::noted(&wt)?;
    // Uncommitted files here are an earlier Builder run's: code already.
    if designed && !noted && dirty.iter().all(resumable) && architect::unbuilt(&wt, &item.base)? {
        return architect::work(ctx, item, held, &events);
    }

    let registries = if designed {
        architect::registries(repo, id)
    } else {
        Vec::new()
    };
    let foundation = designed.then_some(Foundation {
        noted,
        registries: &registries,
    });
    let mut req = runner::request(
        repo,
        Role::Builder,
        Some(ACTOR),
        prompt(repo, item, &events, &dirty, foundation),
        &wt,
    )?;
    req.permission_mode = Some("acceptEdits".into());
    req.allowed_tools = tools(&repo.config.run_commands());
    if designed {
        // The foundation has no configured gates yet and must run the stack's
        // generator, move files up from `_scaffold`, and run its new tests
        // inside the sandbox.
        req.allowed_tools.push("Bash".into());
        architect::save_allow_read(repo, id, &sandbox(repo).allow_read)?;
        runner::allow_domains(&mut req, &registries);
        if req.engine.as_deref() == Some("codex") && req.codex_requires_consent() {
            return hold(
                repo,
                item,
                "Codex needs registry access and can read credentials in deny_read paths and \
                 send them to any host. Choose another Builder or set [sandbox] \
                 allow_codex_foundation = true in the main checkout and retry."
                    .into(),
            );
        }
        runner::allow_paths(&mut req, &architect::caches(&sandbox(repo), &registries));
        req.sandboxed_claude_suffix = "\nInclude `--allow-foundation-gates` on `hall propose-ready` so the committed \
             gates run here inside the command sandbox.\n";
    }
    req.env.extend(crate::fixer::path_with_hall());
    req.lease = Some(lease::Watch::new(&repo.hall, held));
    let run = runner::run_metered(repo, ctx.runner, Some(id), &req)?;
    match &run {
        Metered::Blocked(stop) => return Ok(stop.progress()),
        Metered::Failed {
            failure: Failure::RateLimited { until },
            ..
        } => {
            return Ok(Progress::Pause {
                reason: "configured engines reached their limits".into(),
                until: *until,
            });
        }
        _ => {}
    }
    let taken = matches!(
        &run,
        Metered::Failed {
            failure: Failure::TakenOver,
            ..
        }
    );
    // The item moving is what counts, even when the run then failed.
    let now = repo.hall.load_item(id)?;
    let proposed = now.state != State::Development;
    // A run that didn't propose is retried with the person's words.
    if proposed {
        let words = crate::words::pending(&events, ACTOR);
        crate::words::delivered(repo, id, ACTOR, words.as_ref(), &events)?;
    }
    if proposed {
        return Ok(Progress::worked(match now.frozen_sha.as_deref() {
            Some(sha) => format!("{id} built and sent to review at {}", short(sha)),
            None => format!("{id} built; it waits for your call"),
        }));
    }
    if taken {
        return Ok(Progress::worked(format!(
            "{id}: a session took it over, so the Builder stopped"
        )));
    }
    match run {
        // `run_metered` recorded it, and held the item on the second.
        Metered::Failed { failure, held, .. } => Ok(Progress::worked(format!(
            "{id} builder run failed{}: {}",
            if held { " (held)" } else { "" },
            failure.describe()
        ))),
        Metered::Done(o) => {
            if let Some(hold) = &now.hold {
                return Ok(Progress::worked(format!("{id} held: {}", hold.reason)));
            }
            let said = o
                .result
                .and_then(|r| r.result)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .map(|s| format!(" — {}", crate::output::clip(&s, 240)))
                .unwrap_or_default();
            runner::failed(
                repo,
                id,
                ACTOR,
                format!("the builder ended without `hall propose-ready`{said}"),
            )
        }
        Metered::Blocked(stop) => Ok(stop.progress()),
    }
}

/// When `file` was last written; for a deleted one, its directory.
fn written(wt: &Path, file: &str) -> Option<SystemTime> {
    wt.join(file)
        .ancestors()
        .find_map(|p| p.symlink_metadata().ok())?
        .modified()
        .ok()
}

/// When the last Builder run on `id` since `since` last wrote to its stream:
/// its end, however it ended. A rate limit or a daemon that died records no
/// failure, so the stream is the proof a run was here.
fn last_run(repo: &Repo, id: ItemId, since: Timestamp) -> Option<SystemTime> {
    let runs = std::fs::read_dir(repo.hall.item_runs(id)).ok()?;
    let suffix = format!("-{ACTOR}.jsonl");
    // Some file systems stamp a file a moment behind the clock.
    let since = since - SignedDuration::from_secs(1);
    runs.flatten()
        .filter(|f| f.file_name().to_string_lossy().ends_with(&suffix))
        .filter_map(|f| f.metadata().ok()?.modified().ok())
        .filter(|t| Timestamp::try_from(*t).is_ok_and(|t| t >= since))
        .max()
}

fn hold(repo: &Repo, item: &Item, reason: String) -> Result<Progress> {
    let what = format!("{} held: {reason}", item.id);
    repo.hall.append_item(
        item.id,
        &Event::new(
            ACTOR,
            Some(item.id),
            Body::Held {
                kind: HoldKind::Other,
                reason,
            },
        ),
    )?;
    Ok(Progress::worked(what))
}

/// The fixer's tools, with `hall propose-ready` in place of its commands.
pub(crate) fn tools(commands: &[String]) -> Vec<String> {
    let mut t = crate::fixer::tools(commands);
    t.retain(|r| r != "Bash(hall findings:*)" && r != "Bash(hall fixed:*)");
    t.push("Bash(hall propose-ready:*)".into());
    t.push("Bash(hall extensions show:*)".into());
    t.push("Bash(hall spec:*)".into());
    t.push("Bash(hall verify:*)".into());
    t
}

/// The sandbox settings a run gets: a linked worktree's are not trusted.
pub(crate) fn sandbox(repo: &Repo) -> Sandbox {
    if runner::config_trusted(repo) {
        repo.config.sandbox.clone()
    } else {
        Sandbox::default()
    }
}

struct Foundation<'a> {
    noted: bool,
    registries: &'a [String],
}

/// The run's prompt: everything it needs, since the agent replaces the
/// default system prompt (docs/spikes.md, spike 3). `foundation`: present
/// only for a new project's foundation item (ADR 0080).
fn prompt(
    repo: &Repo,
    item: &Item,
    events: &[Event],
    dirty: &[String],
    foundation: Option<Foundation<'_>>,
) -> String {
    let id = item.id;
    let mut s = format!(
        "Build Hallmark item {id} \"{}\".\n\n\
         - Worktree (your only workspace; you are already in it): {}\n\
         - Branch: {} · base: {}\n",
        item.title, item.worktree, item.branch, item.base,
    );
    // The Lead's advice is part of the request.
    match crate::event::request_with_criteria(events) {
        Some(r) => s.push_str(&format!("\n## The request\n\n{}\n", r.trim())),
        None => s.push_str("\nThe title is the whole request.\n"),
    }
    if let Some(f) = foundation {
        if f.noted {
            s.push_str(&format!(
                "\n## The stack\n\nThe Architect picked it. Read its design note, `{}`, committed \
                 on this branch, and build on that stack.\n",
                architect::NOTE
            ));
        }
        let dir = architect::SCAFFOLD_DIR;
        let regs = if f.registries.is_empty() && f.noted {
            ", using `domains = []` if the stack needs none".into()
        } else if f.registries.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = f.registries.iter().map(|r| format!("`{r}`")).collect();
            format!("; your sandbox can currently reach {}", list.join(", "))
        };
        let base = sandbox(repo);
        let caches = architect::caches(&base, f.registries);
        let cache_rule = if caches.is_empty() {
            format!(
                "If the stack installs from a registry, also list its package cache in both \
                 `[sandbox] allow_write` and `allow_read`. A list you set replaces the default, so \
                 `allow_read` must keep all of these: {}",
                serde_json::json!(base.allow_read)
            )
        } else {
            let with = |old: &[String]| {
                let mut all = old.to_vec();
                for c in &caches {
                    if !all.contains(c) {
                        all.push(c.clone());
                    }
                }
                serde_json::json!(all).to_string()
            };
            format!(
                "Under `[sandbox]` also write these two lines, so later runs can use the \
                 package caches:\n   `allow_write = {}`\n   `allow_read = {}`",
                with(&base.allow_write),
                with(&base.allow_read)
            )
        };
        let note = if f.noted {
            format!(", `{}`", architect::NOTE)
        } else {
            String::new()
        };
        s.push_str(&format!(
            "\n## Scaffolding the foundation\n\n\
             This is a new project's foundation. Follow these rules before you call \
             `hall propose-ready`:\n\n\
             1. Run the stack's own generator in a temporary subdirectory (`{dir}`), because this \
             worktree already has files and generators refuse a non-empty directory.\n\
             2. Move everything the generator creates (including dotfiles, except any `.git` \
             directory) up to the repository root, fix any package or project name that took \
             `{dir}`, and remove `{dir}` completely so no leftover subdirectory remains.\n\
             3. Keep every file already in the repository (`.hallmark.toml`, `.hallmark/`, \
             `CLAUDE.md`/`AGENTS.md`, `README.md`{note}): update `README.md` with how to start \
             and test the project rather than deleting existing files.\n\
             4. Add at least one test and make sure it passes. The test gate must print how many \
             tests passed (turn on test logging where the runner is quiet), and must rerun them \
             every time rather than report them up to date (for Gradle, `test --rerun`).\n\
             5. Set the project's `gates` (the test command and any format, lint or type checks) \
             and `[sandbox] domains` (the package registries the stack needs{regs}) in \
             `.hallmark.toml`, keeping its existing settings, and commit everything. {cache_rule}\n"
        ));
    }
    if let Some(w) = crate::words::pending(events, ACTOR) {
        s.push_str(&format!("\n{}", w.section));
    }
    // Only a failure since the item last moved or was released is news.
    if runner::failures_in_a_row(events, ACTOR) > 0
        && let Some(reason) = events.iter().rev().find_map(|e| match &e.body {
            Body::RunFailed { role, reason, .. } if role == ACTOR => Some(reason),
            _ => None,
        })
    {
        s.push_str(&format!(
            "\n## Your previous run failed\n\n{reason}\n\
             Its commits are on the branch (`git log`): go on from there, and don't repeat \
             that failure.\n"
        ));
    }
    if !dirty.is_empty() {
        s.push_str(&format!(
            "\nAn earlier run left uncommitted changes, yours to finish or undo: {}.\n",
            dirty.join(", ")
        ));
    }
    // The repo's own development and live-verification skills (ADR 0037,
    // ADR 0098), from the base, as a person's session gets them.
    if let Ok(base) = crate::assayer::base::Base::resolve(repo, &item.base) {
        let origin = format!("{} at {}", base.name, short(&base.sha));
        if let Some(skill) = crate::skills::read(&repo.main_root, &base.sha, "hallmark") {
            s.push_str(&format!("\n{}\n", crate::skills::section(&skill, &origin)));
        }
        if let Some(verify_skill) = crate::skills::read(&repo.main_root, &base.sha, "verify") {
            s.push_str(&format!(
                "\n{}\n",
                crate::skills::section(&verify_skill, &origin)
            ));
        }
    }
    if let Some(x) = crate::extensions::session(&repo.config.extensions) {
        s.push_str(&format!("\n{x}\n"));
    }
    let gates: Vec<String> = repo.config.gates.iter().map(|g| format!("`{g}`")).collect();
    s.push_str("\n## When you are done\n\n1. Commit everything with git in this worktree.\n");
    if gates.is_empty() {
        s.push_str("2. This repo has no configured gates; run its tests if you can.\n");
    } else {
        s.push_str(&format!(
            "2. The gates: {}. Hallmark runs every one in full on your commit. While building, \
             run only the related tests: a test gate narrowed by adding arguments to the end of \
             its command. Before you propose, run the quick gates (format, lint, types) in \
             full.\n",
            gates.join(", ")
        ));
    }
    s.push_str(&format!(
        "3. Run `hall propose-ready {id} --summary \"…\" --why \"…\" --how \"…\"{}`. A run that \
         ends without it counts as failed.\n\n\
         Never push, never open a PR, never run `hall ready`.\n",
        if item.has_criteria {
            " --tested \"<how each criterion is met>\""
        } else {
            ""
        }
    ));
    s
}

/// What the Builder's own session is told when it starts, instead of the
/// notes for a person's session: its prompt already has the request.
pub fn session_note(item: &Item) -> String {
    format!(
        "Hallmark: you are the Builder for {} \"{}\" in worktree {}. Build it there, commit, and \
         end with `hall propose-ready {}`. Never push.",
        item.id,
        item.title,
        crate::paths::display(Path::new(&item.worktree)),
        item.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{CiFixRequest, FeedbackRequest, RebaseRequest};

    fn plain() -> Item {
        let created = serde_json::json!({
            "v": 1, "t": "2026-01-01T00:00:00Z", "actor": "you", "item": "H-0001",
            "event": "created", "title": "T", "branch": "b", "worktree": "/w", "base": "main",
        });
        let e: Event = serde_json::from_value(created).unwrap();
        crate::event::fold(ItemId(1), &[e]).unwrap()
    }

    #[test]
    fn only_a_plain_unattended_item_is_buildable() {
        let now = Timestamp::now();
        let item = plain();
        assert!(buildable(&item, std::slice::from_ref(&item), now));

        type Change = fn(&mut Item);
        let cases: [(&str, Change); 8] = [
            ("adopted", |i| i.adopted = true),
            ("attended", |i| i.attended = true),
            ("a part", |i| i.parent = Some(ItemId(2))),
            ("in review", |i| i.state = State::Review),
            ("just started", |i| i.state_since = Timestamp::now()),
            ("a rebase", |i| {
                i.rebase = Some(RebaseRequest {
                    onto: "main".into(),
                    reason: "moved".into(),
                    files: Vec::new(),
                    since: i.state_since,
                })
            }),
            ("PR comments", |i| {
                i.feedback = Some(FeedbackRequest {
                    comments: Vec::new(),
                    since: i.state_since,
                })
            }),
            ("red CI", |i| {
                i.ci_fix = Some(CiFixRequest {
                    pr_url: "u".into(),
                    failing: Vec::new(),
                    since: i.state_since,
                })
            }),
        ];
        for (what, change) in cases {
            let mut i = plain();
            change(&mut i);
            assert!(!buildable(&i, &[], now), "{what}");
        }

        let mut part = plain();
        part.id = ItemId(2);
        part.parent = Some(item.id);
        assert!(!buildable(&item, &[item.clone(), part], now), "open part");
    }
}
