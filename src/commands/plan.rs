//! `hall plan` (ADR 0068): plans a list of requests, and shows plans. It
//! records the plan and creates nothing from it.

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::Path;

use schemars::JsonSchema;
use serde::Serialize;

use super::apply::ApplyOut;
use super::{ItemView, next_for};
use crate::cli::{PlanAction, PlanArgs};
use crate::error::{ErrorCode, HallError, Result};
use crate::event::{Body, PrioritizedBy};
use crate::intake;
use crate::item::ItemId;
use crate::journal::ev;
use crate::output::{Render, Response, clip};
use crate::plans::{self, Plan, PlanId, PlanState};
use crate::repo::{Repo, actor};

/// The most requests one plan takes: more than this doesn't fit one run's
/// answer and time.
const MAX_REQUESTS: usize = 30;

/// What `hall plan` returns: one plan, or with `--open` the ones not applied.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum PlanReply {
    One(PlanOut),
    List(PlansOut),
    Prioritized(Box<PrioritizedOut>),
    Applied(ApplyOut),
}

/// What `hall plan prioritize` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PrioritizedOut {
    #[serde(flatten)]
    pub item: ItemView,
    /// False when you had already set this priority.
    pub changed: bool,
}

impl Render for PrioritizedOut {
    fn render(&self) -> String {
        self.item.render()
    }
}

/// `hall plan prioritize <id> <priority>`: your call, kept over any plan's.
fn prioritize(repo: &Repo, id: &str, priority: &str) -> Result<Response> {
    let id: ItemId = id.parse()?;
    crate::repo::deny_worker("plan prioritize", id)?;
    let (item, changed) = repo.hall.transact(id, |item, _| {
        if item.state.is_terminal() {
            return Err(super::flow::wrong_state(
                item,
                "its priority no longer matters",
            ));
        }
        if item.priority_by_you && item.priority.as_deref() == Some(priority) {
            return Ok((vec![], false));
        }
        let e = ev(
            &actor(),
            Some(id),
            Body::Prioritized {
                priority: priority.to_string(),
                by: PrioritizedBy::You,
            },
        );
        Ok((vec![e], true))
    })?;
    let out = PrioritizedOut {
        item: ItemView::from(&item),
        changed,
    };
    Ok(Response::new(out, next_for(&item)))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlanOut {
    /// Whether this call made the plan (false when it only shows it).
    pub created: bool,
    pub plan: Plan,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlansOut {
    pub plans: Vec<PlanLine>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlanLine {
    pub id: PlanId,
    pub state: PlanState,
    pub created_at: jiff::Timestamp,
    pub stories: usize,
    pub decisions: usize,
    /// The stories' titles.
    pub titles: Vec<String>,
}

pub fn plan(cwd: &Path, a: PlanArgs) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    match &a.action {
        Some(PlanAction::Prioritize { id, priority }) => {
            return prioritize(&repo, id, priority.as_str());
        }
        Some(PlanAction::Apply { id }) => return super::apply::apply(&repo, id),
        Some(PlanAction::Again { id }) => return Ok(shown(crate::replan::now(&repo, id)?, false)),
        None => {}
    }
    if a.open {
        let plans: Vec<PlanLine> = plans::all(&repo.hall)
            .iter()
            .filter(|p| p.state == PlanState::Proposed)
            .map(|p| PlanLine {
                id: p.id,
                state: p.state,
                created_at: p.created_at,
                stories: p.stories.len(),
                decisions: p.decisions.len(),
                titles: p.stories.iter().map(|s| s.story.title.clone()).collect(),
            })
            .collect();
        let next = match plans.last() {
            Some(p) => vec![format!("hall plan {}", p.id)],
            None => vec!["hall plan \"<request>\" \"<request>\"".into()],
        };
        return Ok(Response::new(PlansOut { plans }, next));
    }
    // One argument that is a plan's ID shows that plan.
    if a.file.is_none()
        && let [one] = a.requests.as_slice()
        && let Ok(id) = one.parse::<PlanId>()
    {
        let plan = plans::load(&repo.hall, id)?;
        return Ok(shown(plans::with_answers(&repo.index()?, plan)?, false));
    }
    // Among several, a plan's ID is a mistake, not a request to pay for.
    if a.file.is_none()
        && a.requests.len() > 1
        && let Some(id) = a.requests.iter().find_map(|r| r.parse::<PlanId>().ok())
    {
        return Err(HallError::usage(format!(
            "{id} is a plan's ID, not a request; show one plan at a time"
        ))
        .next([format!("hall plan {id}")]));
    }
    let requests = requests(&a)?;
    let made =
        intake::plan_list(&repo, &requests, intake::Source::Requests).map_err(|s| s.error)?;
    let plan = plans::record(&repo.hall, &actor(), made)?;
    Ok(shown(plan, true))
}

/// What to run for a plan's questions: answer the open ones, or once all are
/// answered, plan the held stories again.
pub fn answers(plan: &Plan) -> Vec<String> {
    let asked = plan.stories.iter().filter_map(|s| s.question.as_ref());
    let open: Vec<String> = asked
        .filter(|q| q.answer.is_none())
        .map(|q| format!("hall answer {} <answer>", q.qid))
        .collect();
    if open.is_empty() && !plan.held.is_empty() {
        return vec![format!("hall plan again {}", plan.id)];
    }
    open
}

/// The last failure to plan the answered stories again, for the text replies.
pub fn replan_failure(plan: &Plan) -> Option<String> {
    let why = plan.replan_failed.last()?;
    Some(format!(
        "\nPlanning it again with your answers failed: {why}\nTry again: hall plan again {}\n",
        plan.id
    ))
}

fn shown(plan: Plan, created: bool) -> Response {
    let next = next_steps(&plan);
    Response::new(PlanOut { created, plan }, next)
}

/// What to run with a plan at hand.
pub fn next_steps(plan: &Plan) -> Vec<String> {
    match plan.state {
        PlanState::Proposed if !plan.held.is_empty() => {
            let mut next = answers(plan);
            next.extend([
                format!("hall plan apply {}", plan.id),
                format!("hall plan {}", plan.id),
            ]);
            next
        }
        PlanState::Proposed => vec![
            format!("hall plan apply {}", plan.id),
            format!("hall plan {}", plan.id),
            "hall plan --open".to_string(),
        ],
        PlanState::Applied => vec!["hall next --start".into(), "hall status --open".into()],
    }
}

/// The requests given as arguments, or one per paragraph of `--file`.
fn requests(a: &PlanArgs) -> Result<Vec<String>> {
    const HOW: [&str; 3] = [
        "hall plan \"<request>\" \"<request>\"",
        "hall plan --file <path>",
        "hall plan --open",
    ];
    let v: Vec<String> = match &a.file {
        Some(f) => {
            let text = if f == Path::new("-") {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                std::fs::read_to_string(f).map_err(|e| {
                    HallError::usage(format!("--file {}: {e}", crate::paths::display(f))).next(HOW)
                })?
            };
            paragraphs(&text)
        }
        None => a
            .requests
            .iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect(),
    };
    if v.is_empty() {
        return Err(HallError::usage("say what you want: one or more requests").next(HOW));
    }
    if v.len() > MAX_REQUESTS {
        return Err(HallError::usage(format!(
            "{} requests; a plan takes at most {MAX_REQUESTS}, so plan the list in parts",
            v.len()
        ))
        .next(HOW));
    }
    Ok(v)
}

/// Paragraphs, separated by blank lines.
fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines().chain([""]) {
        if !line.trim().is_empty() {
            cur.push(line);
        } else if !cur.is_empty() {
            out.push(cur.join("\n").trim().to_string());
            cur.clear();
        }
    }
    out
}

impl Render for PlanOut {
    fn render(&self) -> String {
        let p = &self.plan;
        let mut s = format!(
            "{} · {} stor{} in {} decision{} · {}\n",
            p.id,
            p.stories.len(),
            if p.stories.len() == 1 { "y" } else { "ies" },
            p.decisions.len(),
            if p.decisions.len() == 1 { "" } else { "s" },
            match (p.state, p.applied.len()) {
                (PlanState::Applied, _) => "applied".to_string(),
                (_, 0) => "proposed, nothing is created yet".into(),
                (_, n) => format!("{n} applied, the rest not yet"),
            },
        );
        for d in &p.decisions {
            let _ = write!(s, "\nD{} {}", d.n, d.decision.as_str().replace('_', "-"));
            if let Some(t) = d.target {
                let _ = write!(s, " {t}");
            }
            if let Some(n) = d.estimate_lines {
                let _ = write!(s, " · about {n} lines");
            }
            if !d.after.is_empty() {
                let after: Vec<String> = d.after.iter().map(|a| a.to_string()).collect();
                let _ = write!(s, " · after {}", after.join(", "));
            }
            if let Some(h) = p.held.iter().find(|h| h.decision == d.n) {
                let _ = write!(s, " · held for {}", h.questions.join(", "));
            }
            let done = p.applied.iter().find(|a| a.decision == d.n);
            if let Some(a) = done {
                let _ = write!(s, " · {}", a.line());
            }
            // What applying says replaces it: why a merge became a new item.
            let _ = writeln!(s, "\n   {}", done.map_or(&d.reason, |a| &a.reason));
            if !d.approach.is_empty() {
                let _ = writeln!(s, "   approach: {}", d.approach);
            }
            if let Some(c) = &d.slice {
                let _ = writeln!(s, "   slice {} of {}: {}", c.n, c.of, c.title);
                for x in &c.criteria {
                    let _ = writeln!(s, "      - {x}");
                }
            }
            for st in p.stories.iter().filter(|x| d.stories.contains(&x.n)) {
                let _ = writeln!(s, "   {}. {} [{}]", st.n, st.story.title, st.story.priority);
                if d.slice.is_some() {
                    continue;
                }
                for c in &st.story.criteria {
                    let _ = writeln!(s, "      - {c}");
                }
                if let Some(q) = &st.question {
                    let _ = writeln!(s, "      {}? {}", q.qid, q.text);
                    for (letter, o) in ('a'..).zip(&q.options) {
                        let best = q.default.as_ref() == Some(o);
                        let best = if best { " (recommended)" } else { "" };
                        let _ = writeln!(s, "        {letter}) {o}{best}");
                    }
                    if let (Some(d), true) = (&q.default, q.options.is_empty()) {
                        let _ = writeln!(s, "        recommended: {d}");
                    }
                    let _ = match &q.answer {
                        Some(a) => writeln!(s, "        answered: {a}"),
                        None => writeln!(s, "        hall answer {} <answer>", q.qid),
                    };
                }
            }
        }
        let mut asked = p.stories.iter().filter_map(|x| x.question.as_ref());
        if let Some(f) = replan_failure(p) {
            s.push_str(&f);
        } else if !p.held.is_empty() && asked.all(|q| q.answer.is_some()) {
            let _ = writeln!(
                s,
                "\nEvery question is answered: the daemon plans the held stories again, or run \
                 hall plan again {}",
                p.id
            );
        }
        if !p.changed.is_empty() {
            s.push_str("\nHallmark's notes on this plan:\n");
            for c in &p.changed {
                let _ = writeln!(s, "  - {c}");
            }
        }
        s
    }
}

impl Render for PlansOut {
    fn render(&self) -> String {
        if self.plans.is_empty() {
            return "No open plans.\n".into();
        }
        let mut s = String::new();
        for p in &self.plans {
            let _ = writeln!(s, "{}  {}", p.id, clip(&p.titles.join(" · "), 90));
        }
        s
    }
}

/// The error for planning that can't go on: nothing is recorded.
pub fn failed(code: ErrorCode, reason: &str) -> HallError {
    HallError::new(code, format!("{reason}; no plan was made")).next(match code {
        ErrorCode::BudgetExceeded => vec!["hall budget", "hall usage --by role"],
        _ => vec!["hall doctor", "hall plan --open"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_shows_each_decision_with_its_stories() {
        use crate::intake::{Decision, Story};
        use crate::plans::{After, Planned, Step};
        let story = |n, title: &str| Planned {
            n,
            request: title.into(),
            question: None,
            story: Story {
                title: title.into(),
                criteria: vec![format!("{title} works")],
                priority: "next".into(),
                reason: String::new(),
                duplicate_of: None,
            },
        };
        let step = |n, decision, target: Option<&str>, stories, after, estimate_lines| Step {
            n,
            decision,
            target: target.map(|t| t.parse().unwrap()),
            stories,
            after,
            paths: vec![],
            estimate_lines,
            approach: if n == 1 {
                "Reuse the queue.".into()
            } else {
                String::new()
            },
            reason: "It fits.".into(),
            slice: None,
            foundation: false,
        };
        let mut out = PlanOut {
            created: true,
            plan: Plan {
                id: PlanId(1),
                cost_usd: 0.0,
                shares: Default::default(),
                applied: vec![],
                held: vec![],
                replan_failed: vec![],
                state: PlanState::Proposed,
                created_at: jiff::Timestamp::UNIX_EPOCH,
                stories: vec![story(1, "Retry"), story(2, "Export"), story(3, "Cap")],
                decisions: vec![
                    step(1, Decision::New, None, vec![1, 3], vec![], Some(40)),
                    step(
                        2,
                        Decision::FollowUp,
                        Some("H-0004"),
                        vec![2],
                        vec![After::Decision(1), After::Item("H-0004".parse().unwrap())],
                        None,
                    ),
                ],
                changed: vec!["story 2 is one new item: the Lead left it out".into()],
            },
        };
        insta::assert_snapshot!("plan_text", out.render());
        out.plan.stories.truncate(1);
        out.plan.decisions.truncate(1);
        assert!(
            out.render()
                .starts_with("P-0001 · 1 story in 1 decision · ")
        );
        // A slice shows its own criteria, not the whole story's.
        out.plan.decisions[0].slice = Some(crate::slices::Slice {
            n: 1,
            of: 2,
            title: "Retry once".into(),
            criteria: vec!["one retry".into()],
        });
        let text = out.render();
        assert!(
            text.contains("   slice 1 of 2: Retry once\n      - one retry\n"),
            "{text}"
        );
        assert!(!text.contains("Retry works"), "{text}");
        assert_eq!(PlansOut { plans: vec![] }.render(), "No open plans.\n");
        let line = |n, titles: &[&str]| PlanLine {
            id: PlanId(n),
            state: PlanState::Proposed,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            stories: titles.len(),
            decisions: 1,
            titles: titles.iter().map(|t| t.to_string()).collect(),
        };
        let list = PlansOut {
            plans: vec![line(1, &["Retry", "Export"]), line(2, &["Cap"])],
        };
        assert_eq!(list.render(), "P-0001  Retry · Export\nP-0002  Cap\n");
    }

    #[test]
    fn the_text_of_a_held_plan_and_of_applying_it() {
        use crate::intake::{Decision, Story};
        use crate::plans::{Asked, Held, Planned, Step};
        let plan = Plan {
            cost_usd: 0.0,
            shares: Default::default(),
            id: PlanId(1),
            state: PlanState::Proposed,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            stories: vec![Planned {
                n: 1,
                request: "Cap".into(),
                question: Some(Asked {
                    qid: "Q-1".into(),
                    text: "How many?".into(),
                    options: vec![],
                    default: Some("Ten".into()),
                    answer: None,
                }),
                story: Story {
                    title: "Cap".into(),
                    criteria: vec![],
                    priority: "next".into(),
                    reason: String::new(),
                    duplicate_of: None,
                },
            }],
            decisions: vec![Step {
                n: 1,
                decision: Decision::New,
                target: None,
                slice: None,
                foundation: false,
                stories: vec![1],
                after: vec![],
                paths: vec![],
                estimate_lines: None,
                approach: String::new(),
                reason: "It waits.".into(),
            }],
            changed: vec![],
            applied: vec![],
            held: vec![Held {
                decision: 1,
                questions: vec!["Q-1".into()],
            }],
            replan_failed: vec!["it timed out".into()],
        };
        let failed = "\nPlanning it again with your answers failed: it timed out\n\
                      Try again: hall plan again P-0001\n";
        let out = PlanOut {
            created: false,
            plan: plan.clone(),
        };
        assert_eq!(
            out.render(),
            format!(
                "P-0001 · 1 story in 1 decision · proposed, nothing is created yet\n\
                 \nD1 new · held for Q-1\n   It waits.\n   1. Cap [next]\n      \
                 Q-1? How many?\n        recommended: Ten\n        \
                 hall answer Q-1 <answer>\n{failed}"
            )
        );
        let out = ApplyOut {
            changed: false,
            plan: plan.clone(),
        };
        assert_eq!(
            out.render(),
            format!("Nothing more of P-0001 can be applied yet.\n\nD1 waits for Q-1\n{failed}")
        );

        let mut plan = plan;
        plan.replan_failed.clear();
        if let Some(q) = plan.stories[0].question.as_mut() {
            q.answer = Some("Twelve".into());
        }
        let out = PlanOut {
            created: false,
            plan: plan.clone(),
        };
        assert_eq!(
            out.render(),
            "P-0001 · 1 story in 1 decision · proposed, nothing is created yet\n\
             \nD1 new · held for Q-1\n   It waits.\n   1. Cap [next]\n      \
             Q-1? How many?\n        recommended: Ten\n        answered: Twelve\n\
             \nEvery question is answered: the daemon plans the held stories again, or run \
             hall plan again P-0001\n"
        );
        let out = ApplyOut {
            changed: false,
            plan,
        };
        assert_eq!(
            out.render(),
            "Nothing more of P-0001 can be applied yet.\n\n\
             D1 waits to be planned again with your answer to Q-1\n"
        );
    }

    #[test]
    fn paragraphs_are_requests() {
        assert_eq!(
            paragraphs("\u{feff}One\nstill one\r\n\r\n  \n\nTwo\n"),
            ["One\nstill one", "Two"]
        );
        assert!(paragraphs(" \n\n").is_empty());
    }
}
