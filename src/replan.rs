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
        let plan = plans::load(&repo.hall, id)?;
        let Ok(held) = answered(&ix, &plan)? else {
            continue;
        };
        return Ok(match again(repo, &plan, &held)? {
            Ok(()) => Progress::worked(format!("{id} planned again with your answers")),
            // The loop is paused, or a cap is reached: as it is until then.
            Err(stop) if stop.limited => Progress::Idle,
            Err(stop) => {
                if plan.replan_failed.len() + 1 >= TRIES {
                    plans::stop_waiting(&repo.hall, id);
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
    let plan = plans::load(&repo.hall, id)?;
    if plan.held.is_empty() {
        return Ok(plan);
    }
    match answered(&repo.index()?, &plan)? {
        Ok(held) => {
            again(repo, &plan, &held)?.map_err(|stop| {
                // Nothing is lost: the answers stay, and so does the plan.
                let next = [format!("hall plan again {id}"), "hall budget".into()];
                stop.error.next(next)
            })?;
            plans::load(&repo.hall, id)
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

fn again(
    repo: &Repo,
    plan: &Plan,
    held: &[(Planned, String)],
) -> Result<std::result::Result<(), ListStop>> {
    let requests: Vec<String> = held
        .iter()
        .map(|(s, answer)| {
            let asked = s.question.as_ref().map_or("", |q| q.text.as_str());
            format!("{}\n\nAsked: {asked}\nAnswered: {answer}", s.request.trim())
        })
        .collect();
    match intake::plan_list(repo, &requests, false) {
        Ok(made) => {
            let numbers: Vec<u32> = held.iter().map(|(s, _)| s.n).collect();
            plans::record_again(&repo.hall, &actor(), plan.id, &numbers, made)?;
            Ok(Ok(()))
        }
        Err(stop) => {
            if !stop.limited {
                let why = &stop.error.message;
                plans::record_replan_failed(&repo.hall, &actor(), plan.id, why)?;
            }
            Ok(Err(stop))
        }
    }
}
