//! Planning the stories you answered questions about again (ADR 0068, step
//! 4). The Product Manager holds a story it can't write criteria for with a
//! question in the inbox. Once every question of the plan has an answer, its
//! held stories are planned again, once, with the answers in their requests.
//! Applying them stays yours: `hall plan apply`.

use crate::error::{ErrorCode, HallError, Result};
use crate::index::Index;
use crate::intake::{self, ListStop};
use crate::plans::{self, Plan, PlanId, Planned};
use crate::repo::{Repo, actor};
use crate::worker::{Progress, WorkerCtx};

/// The daemon tries this often; after that it is `hall plan again`.
const TRIES: usize = 2;

pub fn tick(ctx: &WorkerCtx) -> Result<Progress> {
    let repo = ctx.repo;
    let asking = plans::asking(&repo.hall);
    if asking.is_empty() {
        return Ok(Progress::Idle);
    }
    let ix = repo.index()?;
    for id in asking {
        let Some(_claim) = plans::claim(&repo.hall, id)? else {
            continue;
        };
        let plan = plans::load(&repo.hall, id)?;
        // Planned already, and the mark stayed behind.
        if plan.held.is_empty() {
            plans::stop_waiting(&repo.hall, id);
            continue;
        }
        let Ok(held) = answered(&ix, &plan)? else {
            continue;
        };
        // Before the board is read, and said as the other model workers do.
        if let Err(stop) = crate::budget::check(repo, None, "pm") {
            return Ok(stop.progress());
        }
        return Ok(match again(repo, "hall", &plan, &held)? {
            Ok(()) => Progress::worked(format!("{id} planned again with your answers")),
            // The loop is paused, or a cap is reached: as it is until then.
            Err(stop) if stop.limited => Progress::Idle,
            Err(stop) => {
                if plan.replan_failed.len() + 1 >= TRIES {
                    plans::give_up(&repo.hall, id, &stop.error.message)?;
                }
                Progress::worked(format!("{id}: {}", stop.error.message))
            }
        });
    }
    Ok(Progress::Idle)
}

/// `hall plan again <id>`.
pub fn now(repo: &Repo, id: &str) -> Result<Plan> {
    let id: PlanId = id.parse()?;
    // An unknown plan is said before anything is written beside it.
    plans::load(&repo.hall, id)?;
    let claim = plans::claim(&repo.hall, id)?;
    let plan = plans::load(&repo.hall, id)?;
    if plan.held.is_empty() {
        // A run stopped midway can leave the marks behind.
        plans::settled(&repo.hall, id);
        return Ok(plan);
    }
    if claim.is_none() {
        return Err(HallError::new(
            ErrorCode::WrongState,
            format!("{id} is being planned again already"),
        )
        .next([format!("hall plan {id}")]));
    }
    let ix = repo.index()?;
    match answered(&ix, &plan)? {
        Ok(held) => {
            again(repo, &actor(), &plan, &held)?.map_err(|stop| {
                // Nothing is lost: the answers stay, and so does the plan.
                // The setting to raise, when there is one, comes first.
                let mut next = stop.error.next.clone();
                next.push(format!("hall plan again {id}"));
                stop.error.next(next)
            })?;
            plans::with_answers(&ix, plans::load(&repo.hall, id)?)
        }
        Err(open) => Err(HallError::new(
            ErrorCode::WrongState,
            format!("{id} still waits for your answer to {}", open.join(", ")),
        )
        .next(open.iter().map(|q| format!("hall answer {q} <answer>")))),
    }
}

/// The held stories with their answers, or the questions still open.
type Answered = std::result::Result<Vec<(Planned, String)>, Vec<String>>;

fn answered(ix: &Index, plan: &Plan) -> Result<Answered> {
    let mut held = Vec::new();
    let mut open = Vec::new();
    for s in &plan.stories {
        let Some(q) = &s.question else { continue };
        match ix.question(&q.qid)?.and_then(|row| row.answer) {
            Some(answer) => held.push((s.clone(), answer)),
            None => open.push(q.qid.clone()),
        }
    }
    Ok(if open.is_empty() { Ok(held) } else { Err(open) })
}

/// The request with what was asked and answered. The options go with it: an
/// answer such as "a, but only for new customers" refers to them.
fn request(s: &Planned, answer: &str) -> String {
    let mut out = s.request.trim().to_string();
    if let Some(q) = &s.question {
        out.push_str(&format!("\n\nAsked: {}", q.text));
        if !q.options.is_empty() {
            let options: Vec<String> = ('a'..)
                .zip(&q.options)
                .map(|(letter, o)| format!("{letter}) {o}"))
                .collect();
            out.push_str(&format!("\nOptions: {}", options.join(", ")));
        }
    }
    out.push_str(&format!("\nAnswered: {answer}"));
    out
}

fn again(
    repo: &Repo,
    actor: &str,
    plan: &Plan,
    held: &[(Planned, String)],
) -> Result<std::result::Result<(), ListStop>> {
    let requests: Vec<String> = held.iter().map(|(s, a)| request(s, a)).collect();
    match intake::plan_list(repo, &requests, intake::Source::Answers) {
        Ok(made) => {
            let numbers: Vec<u32> = held.iter().map(|(s, _)| s.n).collect();
            plans::record_again(&repo.hall, actor, plan.id, &numbers, made)?;
            Ok(Ok(()))
        }
        Err(stop) => {
            plans::record_spent(&repo.hall, actor, plan.id, stop.cost_usd)?;
            if !stop.limited {
                let why = &stop.error.message;
                plans::record_replan_failed(&repo.hall, actor, plan.id, why)?;
            }
            Ok(Err(stop))
        }
    }
}
