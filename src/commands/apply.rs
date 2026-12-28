//! `hall plan apply` (ADR 0068): makes a recorded plan's items, all in the
//! backlog, with no model run.
//!
//! Each decision is recorded in the plan's journal once it is done, and what
//! it wrote to an item names the plan and the decision. So an apply that
//! stopped between the two finds its own work and never does it twice.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use schemars::JsonSchema;
use serde::Serialize;

use super::new::{backlogged, book_planning, follows, scope_into, title_from};
use crate::board::{self, Card};
use crate::error::Result;
use crate::event::Body;
use crate::intake::{self, Checks, Decision, RawPlan};
use crate::item::{Backlogged, ItemId, PlanStep, State};
use crate::journal::ev;
use crate::output::{Render, Response, clip};
use crate::plans::{self, After, Applied, Outcome, Plan, PlanId, PlanState, Planned, Step};
use crate::repo::{Repo, actor};

#[derive(Debug, Serialize, JsonSchema)]
pub struct ApplyOut {
    /// False when there was nothing left to apply: this call did nothing.
    pub changed: bool,
    pub plan: Plan,
}

impl Render for ApplyOut {
    fn render(&self) -> String {
        let p = &self.plan;
        let held = !p.held.is_empty();
        let mut s = match (self.changed, held) {
            (true, false) => format!("Applied {}. New items are in the backlog.\n\n", p.id),
            (true, true) => format!("Applied what it could of {}.\n\n", p.id),
            (false, false) => format!("{} was already applied; nothing was created.\n\n", p.id),
            (false, true) => format!("Nothing more of {} can be applied yet.\n\n", p.id),
        };
        for a in &p.applied {
            let _ = writeln!(s, "D{} {}", a.decision, a.line());
            if let Some(d) = p.decisions.iter().find(|d| d.n == a.decision) {
                let _ = writeln!(s, "   {}", title(d, &stories(p, d)));
            }
            let _ = writeln!(s, "   {}", a.reason);
        }
        for h in &p.held {
            let qids = h.questions.join(", ");
            let answered = |id: &String| {
                let mut asked = p.stories.iter().filter_map(|x| x.question.as_ref());
                asked.any(|q| q.qid == *id && q.answer.is_some())
            };
            let _ = if h.questions.iter().all(answered) {
                writeln!(
                    s,
                    "D{} waits to be planned again with your answer to {qids}",
                    h.decision
                )
            } else {
                writeln!(s, "D{} waits for {qids}", h.decision)
            };
        }
        if let Some(f) = super::plan::replan_failure(p) {
            s.push_str(&f);
        }
        s
    }
}

pub fn apply(repo: &Repo, id: &str) -> Result<Response> {
    let id: PlanId = id.parse()?;
    let plan = plans::load(&repo.hall, id)?;
    if plan.state == PlanState::Applied {
        return reply(repo, plan, false);
    }
    // The diffs are read before the lock; states are read again under it.
    let targets: Vec<ItemId> = plan
        .decisions
        .iter()
        .filter(|d| d.decision == Decision::Merge)
        .filter_map(|d| d.target)
        .collect();
    let mut board = board::of(repo, &targets);

    let (plan, changed) = repo.hall.with_repo_lock(|| {
        // Another apply may have gone on meanwhile.
        let mut plan = plans::load(&repo.hall, id)?;
        if plan.state == PlanState::Applied {
            return Ok((plan, false));
        }
        let mut found = found(repo, &plan)?;
        let before = plan.applied.len();
        for i in order(&plan.decisions) {
            let step = plan.decisions[i].clone();
            if plan.held.iter().any(|h| h.decision == step.n) {
                continue;
            }
            let known = plan.applied.iter().find(|a| a.decision == step.n).cloned();
            let done = match known {
                Some(a) => a,
                None => {
                    let a = match found.remove(&step.n) {
                        // It may have stopped before it booked the share.
                        Some(a) => {
                            book_missing(repo, &plan, &a)?;
                            a
                        }
                        None => carry_out(repo, &plan, &step, &board)?,
                    };
                    plans::record_applied(&repo.hall, &actor(), id, &a)?;
                    plan.applied.push(a.clone());
                    a
                }
            };
            // What merges into the same item adds up.
            if done.outcome == Outcome::Merged
                && let Some(card) = board.iter_mut().find(|c| c.id == done.item)
            {
                card.lines += step.estimate_lines.unwrap_or(0);
            }
        }
        let changed = plan.applied.len() > before;
        Ok((plans::load(&repo.hall, id)?, changed))
    })?;
    reply(repo, plan, changed)
}

fn reply(repo: &Repo, plan: Plan, changed: bool) -> Result<Response> {
    let plan = plans::with_answers(&repo.index()?, plan)?;
    let mut next = super::plan::answers(&plan);
    // What was merged is in started work now: someone has to build it.
    for a in &plan.applied {
        let show = format!("hall status {}", a.item);
        if a.outcome == Outcome::Merged && !next.contains(&show) {
            next.push(show);
        }
    }
    next.extend([
        "hall next --start".to_string(),
        "hall status --open".into(),
        format!("hall plan {}", plan.id),
    ]);
    Ok(Response::new(ApplyOut { changed, plan }, next))
}

/// The decisions in the plan's order, except that one comes after those it
/// waits for: their items must exist to be named.
fn order(steps: &[Step]) -> Vec<usize> {
    let mut left: Vec<usize> = (0..steps.len()).collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let waits = |i: usize| {
            steps[i].after.iter().any(|a| match a {
                After::Decision(n) => left.iter().any(|&j| j != i && steps[j].n == *n),
                After::Item(_) => false,
            })
        };
        // The checks leave no circle; one would still come out in order.
        let at = left.iter().position(|&i| !waits(i)).unwrap_or(0);
        out.push(left.remove(at));
    }
    out
}

/// What an interrupted apply wrote to items without recording it.
fn found(repo: &Repo, plan: &Plan) -> Result<BTreeMap<u32, Applied>> {
    let targets: Vec<ItemId> = plan.decisions.iter().filter_map(|d| d.target).collect();
    let mut out = BTreeMap::new();
    // Only an item made since the plan, or one it names, can hold its work.
    for item in repo
        .index()?
        .items(true)?
        .iter()
        .filter(|i| i.created_at >= plan.created_at || targets.contains(&i.id))
    {
        let events = repo.hall.read_item(item.id)?;
        let planned = events.iter().find_map(|e| match &e.body {
            Body::Planned { reason, .. } => reason.clone(),
            _ => None,
        });
        for e in &events {
            let (step, outcome, reason) = match &e.body {
                Body::Created {
                    backlog: Some(b), ..
                } => (b.plan, Outcome::Created, planned.clone()),
                Body::ScopeAdded { plan, reason, .. } => (*plan, Outcome::Merged, reason.clone()),
                _ => continue,
            };
            if let Some(step) = step.filter(|s| s.plan == plan.id) {
                let done = Applied {
                    decision: step.decision,
                    outcome,
                    item: item.id,
                    reason: reason.unwrap_or_else(|| "made by an interrupted apply".into()),
                };
                out.insert(step.decision, done);
            }
        }
    }
    Ok(out)
}

/// Books a found decision's share, unless its item has it already.
fn book_missing(repo: &Repo, plan: &Plan, a: &Applied) -> Result<()> {
    let mark = PlanStep {
        plan: plan.id,
        decision: a.decision,
    };
    let events = repo.hall.read_item(a.item)?;
    let booked = events
        .iter()
        .any(|e| matches!(&e.body, Body::PlanningCost { plan, .. } if *plan == Some(mark)));
    if booked {
        return Ok(());
    }
    book_planning(repo, a.item, plan.share_usd(a.decision), Some(mark))
}

fn stories<'a>(plan: &'a Plan, step: &Step) -> Vec<&'a Planned> {
    plan.stories
        .iter()
        .filter(|s| step.stories.contains(&s.n))
        .collect()
}

fn title(step: &Step, stories: &[&Planned]) -> String {
    if let Some(slice) = &step.slice {
        return clip(&slice.title, 72);
    }
    let titles: Vec<String> = stories.iter().map(|s| name(s)).collect();
    clip(&titles.join("; "), 72)
}

/// The story's title, or else its request's first line, as `hall new` has it.
fn name(p: &Planned) -> String {
    match p.story.title.trim() {
        "" => title_from(&p.request),
        t => t.to_string(),
    }
}

/// The stories' requests as typed, then the Lead's advice.
fn request(step: &Step, stories: &[&Planned]) -> String {
    let mut s = match stories {
        [one] => one.request.trim().to_string(),
        many => many
            .iter()
            .map(|p| format!("{}:\n{}", name(p), p.request.trim()))
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    if let Some(c) = &step.slice {
        let _ = write!(
            s,
            "\n\nThis item is slice {} of {}: {}. Build only what its own criteria ask; the \
             other slices are items of their own.",
            c.n, c.of, c.title
        );
    }
    if !step.approach.is_empty() {
        let _ = write!(
            s,
            "\n\nThe Lead's advice (not a requirement): {}",
            step.approach
        );
    }
    s
}

/// The most urgent of the stories' priorities.
fn priority(stories: &[&Planned]) -> Option<String> {
    ["now", "next", "later"]
        .into_iter()
        .find(|p| stories.iter().any(|s| s.story.priority == *p))
        .map(String::from)
}

/// The items this step waits for: `D2` is the item that decision made, was
/// added to or found. A part's work arrives with its parent.
fn after(repo: &Repo, plan: &Plan, step: &Step) -> Result<Vec<ItemId>> {
    let made = |n: u32| plan.applied.iter().find(|a| a.decision == n);
    let named = step.after.iter().filter_map(|a| match a {
        After::Item(id) => Some(*id),
        After::Decision(n) => made(*n).map(|a| a.item),
    });
    // A follow-up waits for what it builds on, as `hall new --backlog` has it.
    let follows = step.target.filter(|_| step.decision == Decision::FollowUp);
    let mut ids: Vec<ItemId> = Vec::new();
    for id in named.chain(follows) {
        let id = repo.hall.load_item(id)?.parent.unwrap_or(id);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// Does one decision. Call under the repo lock.
fn carry_out(repo: &Repo, plan: &Plan, step: &Step, board: &[Card]) -> Result<Applied> {
    let done = |outcome, item, reason| Applied {
        decision: step.n,
        outcome,
        item,
        reason,
    };
    let mark = PlanStep {
        plan: plan.id,
        decision: step.n,
    };
    let stories = stories(plan, step);
    let criteria: Vec<String> = match &step.slice {
        Some(slice) => slice.criteria.clone(),
        None => stories
            .iter()
            .flat_map(|s| s.story.criteria.iter().cloned())
            .collect(),
    };
    let mut request = request(step, &stories);
    let mut after = after(repo, plan, step)?;
    let mut decision = step.decision;
    let mut reason = step.reason.clone();

    match (step.decision, step.target) {
        (Decision::Duplicate, Some(target)) => {
            if repo.hall.load_item(target)?.state == State::Dropped {
                reason = format!(
                    "{reason}; {target} was dropped since, so use `hall new` if you still want it"
                );
            }
            return Ok(done(Outcome::Duplicate, target, reason));
        }
        (Decision::Merge, Some(target)) => {
            // A started item can't be made to wait, so its scope says it.
            let first: Vec<ItemId> = after.iter().copied().filter(|i| *i != target).collect();
            let scope = if first.is_empty() {
                request.clone()
            } else {
                format!(
                    "{request}\n\nThis part needs {} first.",
                    super::id_list(&first)
                )
            };
            let merged = match still_merges(repo, step, board) {
                Err(why) => Err(why),
                Ok(()) => scope_into(repo, target, &scope, criteria.clone(), &reason, Some(mark))?
                    .ok_or_else(|| format!("{target} left development")),
            };
            match merged {
                Ok(_) => {
                    book_planning(repo, target, plan.share_usd(step.n), Some(mark))?;
                    return Ok(done(Outcome::Merged, target, reason));
                }
                Err(why) => {
                    reason = format!("{why}; made one new item instead");
                    // While the target is open its work isn't on the base,
                    // so the new item follows it.
                    let item = repo.hall.load_item(target)?;
                    if item.state.is_terminal() {
                        decision = Decision::New;
                    } else {
                        decision = Decision::FollowUp;
                        request = follows(repo, target, &request, true);
                        let first = item.parent.unwrap_or(target);
                        if !after.contains(&first) {
                            after.push(first);
                        }
                    }
                }
            }
        }
        (Decision::FollowUp, Some(target)) => request = follows(repo, target, &request, true),
        _ => decision = Decision::New,
    }

    let item = backlogged(
        repo,
        title(step, &stories),
        request,
        criteria,
        Backlogged {
            priority: priority(&stories),
            estimate_lines: step.estimate_lines,
            after,
            plan: Some(mark),
        },
    )?;
    let planned = Body::Planned {
        parallel: false,
        children: Vec::new(),
        reason: Some(reason.clone()),
        decision: Some(decision.as_str().to_string()),
        target: step.target.filter(|_| decision == Decision::FollowUp),
    };
    repo.hall
        .append_item(item.id, &ev(&actor(), Some(item.id), planned))?;
    book_planning(repo, item.id, plan.share_usd(step.n), Some(mark))?;
    Ok(done(Outcome::Created, item.id, reason))
}

/// The rules `hall new` merges by, against the target as it is now.
fn still_merges(repo: &Repo, step: &Step, board: &[Card]) -> std::result::Result<(), String> {
    let raw = RawPlan {
        decision: step.decision.as_str().into(),
        target: step.target.map(|t| t.to_string()).unwrap_or_default(),
        paths: step.paths.clone(),
        estimate_lines: step.estimate_lines.unwrap_or(0),
        ..Default::default()
    };
    let checks = Checks {
        board,
        max_lines: repo.config.intake.max_item_lines as u64,
        security: &repo.config.security_review,
        no_merge: false,
        exists: &|_| true,
    };
    intake::check(&raw, &checks).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_comes_after_the_ones_it_waits_for() {
        let step = |n, after: &[u32]| Step {
            n,
            decision: Decision::New,
            target: None,
            stories: vec![n],
            after: after.iter().map(|d| After::Decision(*d)).collect(),
            paths: vec![],
            estimate_lines: None,
            approach: String::new(),
            reason: String::new(),
            slice: None,
            foundation: false,
        };
        let plan = [step(1, &[]), step(2, &[1]), step(3, &[])];
        assert_eq!(order(&plan), [0, 1, 2]);
        let plan = [step(1, &[3]), step(2, &[]), step(3, &[])];
        assert_eq!(order(&plan), [1, 2, 0]);
        // A circle can't be recorded; it still ends.
        assert_eq!(order(&[step(1, &[2]), step(2, &[1])]), [0, 1]);
    }
}
