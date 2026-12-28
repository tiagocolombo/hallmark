//! The Architect (ADR 0099): picks a new project's stack from its brief.
//!
//! A step of the Builder's worker, before its first run on the foundation of
//! a brief's plan and on no other item. The run is read-only: Hallmark writes
//! the design note to [`NOTE`] and commits it on the item's branch. That
//! commit is the mark that the step is done.

use std::path::Path;

use crate::config::Role;
use crate::error::{ErrorCode, Result};
use crate::event::{Body, Event};
use crate::item::Item;
use crate::lease;
use crate::repo::Repo;
use crate::runner::{self, Failure, Metered};
use crate::worker::{Progress, WorkerCtx};

/// The run role and the actor of its events. It runs under the Front Desk's
/// budget and model (`[budget.intake]`), as the Product Manager does.
pub const ACTOR: &str = "architect";

/// The design note, on the foundation's branch.
pub const NOTE: &str = "docs/stack.md";

/// Whether the item with these events is a new project's foundation: the
/// decision that made it says so, and only a brief's plan has one.
pub fn designs(repo: &Repo, events: &[Event]) -> Result<bool> {
    let made_by = events.iter().find_map(|e| match &e.body {
        Body::Created { backlog, .. } => backlog.as_ref()?.plan,
        _ => None,
    });
    let Some(step) = made_by else {
        return Ok(false);
    };
    match crate::plans::load(&repo.hall, step.plan) {
        Ok(p) => Ok(p
            .decisions
            .iter()
            .any(|d| d.n == step.decision && d.foundation)),
        Err(e) if e.code == ErrorCode::PlanNotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Whether the note was ever committed on the branch in `wt`, even if a
/// later commit moved it.
pub fn noted(wt: &Path) -> Result<bool> {
    let args = ["log", "-1", "--format=%H", "HEAD", "--", NOTE];
    Ok(!crate::git::run(wt, &args)?.is_empty())
}

/// Whether the branch in `wt` has no commit of its own yet: a foundation
/// with code on it has its stack already, and the brief mustn't pick another.
pub fn unbuilt(wt: &Path, base: &str) -> Result<bool> {
    let range = format!("{base}..HEAD");
    Ok(crate::git::run(wt, &["rev-list", "--count", &range])? == "0")
}

/// Runs the Architect once and commits its note. The Builder starts on the
/// next tick, with a lease of its own.
pub fn work(
    ctx: &WorkerCtx,
    item: &Item,
    held: &lease::Lease,
    events: &[Event],
) -> Result<Progress> {
    let repo = ctx.repo;
    let id = item.id;
    let wt = Path::new(&item.worktree);
    let prompt = prompt(repo, item, events);
    let mut req = runner::request(repo, Role::Intake, Some(ACTOR), prompt, wt)?;
    req.role = ACTOR.into();
    for (k, v) in req.env.iter_mut() {
        if k == "HALL_ACTOR" {
            *v = ACTOR.into();
        }
    }
    req.json_schema = Some(crate::plugin::file("schemas/architect.json").into());
    req.allowed_tools = ["Read", "Grep", "Glob", "StructuredOutput"]
        .map(String::from)
        .to_vec();
    let watch = lease::Watch::new(&repo.hall, held);
    req.lease = Some(watch.clone());
    let run = runner::run_metered(repo, ctx.runner, Some(id), &req)?;
    let taken = || {
        Ok(Progress::worked(format!(
            "{id}: a session took it over, so the Architect stopped"
        )))
    };
    let outcome = match run {
        Metered::Done(o) => o,
        Metered::Blocked(stop) => return Ok(stop.progress()),
        Metered::Failed {
            failure: Failure::RateLimited { until },
            ..
        } => {
            return Ok(Progress::Pause {
                reason: "Claude's plan limit".into(),
                until,
            });
        }
        Metered::Failed {
            failure: Failure::TakenOver,
            ..
        } => return taken(),
        // `run_metered` recorded it, and held the item on the second.
        Metered::Failed { failure, held, .. } => {
            return Ok(Progress::worked(format!(
                "{id} architect run failed{}: {}",
                if held { " (held)" } else { "" },
                failure.describe()
            )));
        }
    };
    // The worktree is the session's now: write nothing there.
    if watch.lost() {
        return taken();
    }
    let text = |key: &str| {
        outcome
            .structured()
            .and_then(|v| v[key].as_str())
            .unwrap_or_default()
            .trim()
    };
    // One line, whatever the model wrote: it is the note's heading.
    let stack = text("stack")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let note = text("note");
    if stack.is_empty() || note.is_empty() {
        let reason = "the architect returned no stack or no design note".into();
        return runner::failed(repo, id, ACTOR, reason);
    }
    match commit(wt, &stack, note) {
        Ok(()) => Ok(Progress::worked(format!(
            "{id}: the Architect picked {stack}; its note is in {NOTE}"
        ))),
        Err(e) => {
            let reason = format!("the design note could not be committed: {}", e.message);
            runner::failed(repo, id, ACTOR, reason)
        }
    }
}

/// Writes and commits the note. A failure leaves nothing behind, or the next
/// tick would take the file for someone's work.
fn commit(wt: &Path, stack: &str, note: &str) -> Result<()> {
    let path = wt.join(NOTE);
    let write = || -> Result<()> {
        std::fs::create_dir_all(path.parent().expect("in docs/"))?;
        std::fs::write(&path, format!("# Stack: {stack}\n\n{note}\n"))?;
        crate::git::run(wt, &["add", "--", NOTE])?;
        let message = format!("docs: Pick the stack\n\n{stack}");
        crate::git::run(wt, &["commit", "-q", "-m", &message, "--", NOTE])?;
        Ok(())
    };
    write().inspect_err(|_| {
        let _ = crate::git::run(wt, &["reset", "-q", "--", NOTE]);
        let _ = std::fs::remove_file(&path);
    })
}

fn prompt(repo: &Repo, item: &Item, events: &[Event]) -> String {
    let request = crate::event::request_with_criteria(events);
    let mut s = format!(
        "Pick the stack for the new project \"{}\" and write its design note. When the brief \
         names a stack, pick that one.\n\n\
         ## The foundation's request, with the brief\n\n{}\n",
        repo.name,
        request.as_deref().unwrap_or(&item.title).trim()
    );
    // Shown, not taken: the Builder gets them too.
    if let Some(w) = crate::words::pending(events, ACTOR) {
        s = w.after(s);
    }
    s
}
