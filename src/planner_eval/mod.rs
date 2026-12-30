//! `hall eval --role pm`: scores the planners, the Product Manager and the
//! Lead, on a fixed set of labelled requests (ADR 0087).
//!
//! The set (`planner.json`) is embedded: a small made-up project, and
//! requests of every type (ADR 0076), each with the items open at the time
//! and labels saying what a good plan keeps. Every case is planned with
//! today's prompts and the repository's models, exactly as `hall new` would,
//! but against that project, so a score means the same in any repository.
//! Code compares the answer with the labels; no model judges another.
//! With `--list` they are planned as `hall plan` would, where the planners
//! may ask or slice, and the method they used (ADR 0092) is scored too.
//! Nothing is created, and the runs are booked to the repository as `eval`.
//!
//! `desk.json` holds the labelled messages for the desk (ADR 0076), which
//! isn't built yet: they are checked by a test and not run.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::board::{Card, Changed};
use crate::cli::EvalArgs;
use crate::config::Config;
use crate::error::{HallError, Result};
use crate::intake::{self, Against, Decision, Opts, Outcome};
use crate::item::{ItemId, State};
use crate::output::{Render, Response, clip};
use crate::repo::Repo;

/// How many cases run at once when `--jobs` isn't given.
const JOBS: usize = 4;

/// The embedded set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Set {
    /// The made-up project's files, by path.
    pub project: std::collections::BTreeMap<String, String>,
    pub cases: Vec<Case>,
}

/// One labelled request.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    /// The request's type (ADR 0076).
    #[serde(rename = "type")]
    pub kind: String,
    /// The planning method it calls for (ADR 0092).
    pub method: String,
    pub request: String,
    /// The items open when it is planned.
    pub board: Vec<Open>,
    /// The priorities that fit; empty when it isn't scored.
    pub priority: Vec<String>,
    /// The open item that covers it already, or empty; absent when it
    /// isn't scored.
    pub duplicate_of: Option<String>,
    /// The Lead's decisions that fit; empty when it isn't scored.
    pub decision: Vec<String>,
    /// The item those decisions name, or empty.
    pub target: String,
    /// What the title and criteria must keep: any one wording of each.
    pub details: Vec<Vec<String>>,
    /// Too unclear for any criterion; absent when it isn't scored.
    pub unclear: Option<bool>,
}

/// An open item of a case's board.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub id: ItemId,
    pub title: String,
    pub state: State,
    pub request: String,
    pub criteria: Vec<String>,
    pub changed: Vec<OpenChange>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenChange {
    pub path: String,
    pub lines: u64,
}

impl Open {
    fn card(&self) -> Card {
        Card {
            id: self.id,
            title: self.title.clone(),
            state: self.state,
            parent: None,
            request: Some(self.request.clone()),
            criteria: self.criteria.clone(),
            summary: None,
            pr_url: None,
            changed: self
                .changed
                .iter()
                .map(|c| Changed {
                    path: c.path.clone(),
                    lines: c.lines,
                })
                .collect(),
            lines: self.changed.iter().map(|c| c.lines).sum(),
        }
    }
}

/// The embedded set of labelled requests.
pub fn set() -> Result<Set> {
    serde_json::from_str(include_str!("planner.json"))
        .map_err(|e| HallError::internal(format!("the planner's eval set doesn't parse: {e}")))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlannerOut {
    /// Always `pm`: which eval this is.
    pub role: String,
    /// Nothing ran: the cases are listed as they would run.
    pub dry_run: bool,
    pub cases: Vec<CaseOut>,
    pub totals: PlannerTotals,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CaseOut {
    pub name: String,
    pub request: String,
    /// The labelled type and method. The type is never scored, and the
    /// method only with `--list`: see `not_answered` in the totals.
    #[serde(rename = "type")]
    pub kind: String,
    pub method: String,
    /// The scores, when the planners ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<Score>,
    /// What the planners answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    /// Why there is no score.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

/// The planners' answer, as far as it is scored.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Answer {
    pub title: String,
    pub criteria: Vec<String>,
    pub priority: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<ItemId>,
    pub decision: Decision,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<ItemId>,
    /// The Lead's reason, or why Hallmark's checks turned its decision into
    /// a new item.
    pub reason: String,
    /// How it was planned, with `--list`: `direct`, `questions` or `slices`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// What the Product Manager asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
}

/// The planning methods there are. A case that calls for another isn't
/// scored on its method.
const BUILT: [&str; 3] = ["direct", "questions", "slices"];

/// An answer against its labels. A check the case doesn't label is absent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct Score {
    /// The Product Manager named the right duplicate, or rightly none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicate: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<bool>,
    /// The request's details the title and criteria keep.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Tally>,
    /// The details that were lost.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<String>,
    /// No criteria for a request too unclear to have any, and some for one
    /// that is clear.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unclear: Option<bool>,
    /// The Lead's decision, after Hallmark's checks, and its target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<bool>,
    /// The planning method.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<bool>,
}

/// `right` of `of`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Tally {
    pub right: u32,
    pub of: u32,
}

impl Tally {
    fn add(&mut self, ok: Option<bool>) {
        if let Some(ok) = ok {
            self.of += 1;
            self.right += u32::from(ok);
        }
    }
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct PlannerTotals {
    pub cases: u32,
    pub ran: u32,
    pub duplicate: Tally,
    pub priority: Tally,
    pub details: Tally,
    pub unclear: Tally,
    pub decision: Tally,
    /// Only with `--list`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<Tally>,
    /// Labelled, but the planners don't return it yet.
    pub not_answered: Vec<String>,
    pub cost_usd: f64,
}

/// Compares an answer with the case's labels.
pub fn score(case: &Case, a: &Answer) -> Score {
    let method = a
        .method
        .as_ref()
        .filter(|_| BUILT.contains(&case.method.as_str()))
        .map(|m| *m == case.method);
    let duplicate = case
        .duplicate_of
        .as_ref()
        .map(|d| a.duplicate_of == d.parse().ok());
    let priority = (!case.priority.is_empty()).then(|| case.priority.contains(&a.priority));
    // What waits for an answer has no criteria and no plan to score yet.
    if a.question.is_some() {
        return Score {
            duplicate,
            priority,
            method,
            ..Default::default()
        };
    }
    let text = plain(&format!("{}\n{}", a.title, a.criteria.join("\n")));
    let lost: Vec<String> = case
        .details
        .iter()
        .filter(|any| !any.iter().any(|w| text.contains(&plain(w))))
        .map(|any| any.join(" | "))
        .collect();
    let of = case.details.len() as u32;
    Score {
        duplicate,
        priority,
        method,
        details: (of > 0).then(|| Tally {
            right: of - lost.len() as u32,
            of,
        }),
        lost,
        unclear: case.unclear.map(|u| a.criteria.is_empty() == u),
        decision: (!case.decision.is_empty()).then(|| {
            // The label's target belongs to the decisions that name an item.
            let target = match a.decision {
                Decision::New => None,
                _ => case.target.parse().ok(),
            };
            case.decision.iter().any(|d| d == a.decision.as_str()) && a.target == target
        }),
    }
}

/// Lower case, without backticks, with runs of whitespace as one space.
pub(crate) fn plain(s: &str) -> String {
    s.to_lowercase()
        .replace('`', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A folder in the temp dir, such as the made-up project's, removed when
/// dropped.
pub(crate) struct Project(pub(crate) PathBuf);

impl Project {
    pub(crate) fn empty(kind: &str) -> Result<Project> {
        use std::sync::atomic::{AtomicU32, Ordering};
        // Two threads can read the same microsecond.
        static MADE: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "hallmark-{kind}-{}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_microsecond(),
            MADE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root)?;
        Ok(Project(crate::paths::normalize(&root)))
    }

    fn create(files: &std::collections::BTreeMap<String, String>) -> Result<Project> {
        let p = Project::empty("eval")?;
        for (rel, text) in files {
            let f = p.0.join(rel);
            if let Some(d) = f.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(f, text)?;
        }
        // The planners' map lists the tracked files; nothing needs a commit.
        crate::git::run(&p.0, &["init", "--quiet"])?;
        crate::git::run(&p.0, &["add", "--all"])?;
        Ok(p)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn eval(cwd: &Path, a: EvalArgs) -> Result<Response> {
    if a.since.is_some() {
        return Err(HallError::usage(
            "--since goes with the reviewer's eval; name the cases instead",
        )
        .next(["hall eval --role pm --dry-run"]));
    }
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    let set = set()?;
    let mut cases = Vec::new();
    if a.ids.is_empty() {
        cases = set.cases;
    } else {
        for name in &a.ids {
            let c = set.cases.iter().find(|c| c.name == *name).ok_or_else(|| {
                HallError::usage(format!("there is no case {name}"))
                    .next(["hall eval --role pm --dry-run"])
            })?;
            cases.push(c.clone());
        }
    }
    cases.truncate(a.limit.unwrap_or(usize::MAX));

    let mut outs: Vec<CaseOut> = cases.iter().map(blank).collect();
    if !a.dry_run {
        let project = Project::create(&set.project)?;
        let jobs = a.jobs.unwrap_or(JOBS);
        run(&repo, &project.0, &cases, &mut outs, jobs, a.list);
    }
    let totals = totals(&outs, a.list);
    let next = if a.dry_run {
        vec![format!(
            "hall eval --role pm{}",
            if a.list { " --list" } else { "" }
        )]
    } else {
        vec![
            "hall eval --role pm --dry-run".to_string(),
            "hall usage --by role".into(),
        ]
    };
    Ok(Response::new(
        PlannerOut {
            role: "pm".into(),
            dry_run: a.dry_run,
            cases: outs,
            totals,
        },
        next,
    ))
}

fn blank(c: &Case) -> CaseOut {
    CaseOut {
        name: c.name.clone(),
        request: c.request.clone(),
        kind: c.kind.clone(),
        method: c.method.clone(),
        score: None,
        answer: None,
        skipped: None,
        model: None,
        cost_usd: None,
    }
}

/// Plans the cases, `jobs` at a time. Once the budget or Claude's limit
/// stops one, the rest aren't started.
fn run(repo: &Repo, project: &Path, cases: &[Case], outs: &mut [CaseOut], jobs: usize, list: bool) {
    let next = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let done = Mutex::new(outs);
    std::thread::scope(|s| {
        for _ in 0..jobs.clamp(1, cases.len().max(1)) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(case) = cases.get(i) else { return };
                    let mut out = blank(case);
                    if stopped.load(Ordering::Relaxed) {
                        out.skipped = Some("not run: an earlier case was stopped".into());
                    } else {
                        if plan(repo, project, case, list, &mut out) {
                            stopped.store(true, Ordering::Relaxed);
                        }
                    }
                    if let Ok(mut d) = done.lock() {
                        d[i] = out;
                    }
                }
            });
        }
    });
}

/// Plans one case as `hall new` would, or `hall plan` with `list`, against
/// the made-up project, and scores it. The limits are the defaults, not the
/// repository's: the labels rely on them. True when no other case can run.
fn plan(repo: &Repo, project: &Path, case: &Case, list: bool, out: &mut CaseOut) -> bool {
    let board: Vec<Card> = case.board.iter().map(Open::card).collect();
    let known = |id: ItemId| case.board.iter().any(|o| o.id == id);
    let on = Against {
        root: project,
        rev: &repo.config.base,
        project: "acme-orders",
        max_lines: Config::default().intake.max_item_lines as u64,
        security: &[],
        exists: &known,
        board,
        book_to: Some(crate::commands::eval::ROLE),
    };
    if list {
        let requests = std::slice::from_ref(&case.request);
        return match intake::list_against(repo, requests, intake::Source::Requests, &on) {
            Ok(made) => fill_list(out, case, made),
            Err(stop) => {
                out.cost_usd = (stop.cost_usd > 0.0).then_some(stop.cost_usd);
                out.skipped = Some(stop.why);
                stop.limited
            }
        };
    }
    let o = intake::plan_against(repo, &case.request, Opts::default(), &on);
    let stopped = o.stopped;
    fill(out, case, o);
    stopped
}

/// The answer of a list of one request. True when no other case can run.
fn fill_list(out: &mut CaseOut, case: &Case, made: intake::ListOutcome) -> bool {
    out.model = made.model;
    out.cost_usd = (made.cost_usd > 0.0).then_some(made.cost_usd);
    // Without the slicing run's answer there is no method to score.
    if let Some(u) = made.unsliced {
        out.skipped = Some(u.why);
        return u.limited;
    }
    let (Some(planned), Some(step)) = (made.stories.into_iter().next(), made.decisions.first())
    else {
        out.skipped = Some("the planners returned no plan".into());
        return false;
    };
    let method = if planned.question.is_some() {
        "questions"
    } else if step.slice.is_some() {
        "slices"
    } else {
        "direct"
    };
    let answer = Answer {
        title: planned.story.title,
        criteria: planned.story.criteria,
        priority: planned.story.priority,
        duplicate_of: planned.story.duplicate_of,
        decision: step.decision,
        target: step.target,
        reason: step.reason.clone(),
        method: Some(method.into()),
        question: planned.question.map(|q| q.text),
    };
    out.score = Some(score(case, &answer));
    out.answer = Some(answer);
    false
}

fn fill(out: &mut CaseOut, case: &Case, o: Outcome) {
    out.model = o.model;
    out.cost_usd = (o.cost_usd > 0.0).then_some(o.cost_usd);
    if let Some(why) = o.failed {
        out.skipped = Some(why);
        return;
    }
    let Some(story) = o.plan.story else {
        out.skipped = Some("the Product Manager returned no story".into());
        return;
    };
    let answer = Answer {
        title: story.title,
        criteria: story.criteria,
        priority: story.priority,
        duplicate_of: story.duplicate_of,
        decision: o.plan.decision,
        target: o.plan.target,
        reason: o.plan.reason,
        method: None,
        question: None,
    };
    out.score = Some(score(case, &answer));
    out.answer = Some(answer);
}

fn totals(cases: &[CaseOut], list: bool) -> PlannerTotals {
    let mut method = Tally::default();
    let mut t = PlannerTotals {
        cases: cases.len() as u32,
        not_answered: if list {
            vec!["type".into()]
        } else {
            vec!["type".into(), "method".into()]
        },
        ..Default::default()
    };
    for c in cases {
        t.cost_usd += c.cost_usd.unwrap_or(0.0);
        let Some(s) = &c.score else { continue };
        t.ran += 1;
        t.duplicate.add(s.duplicate);
        t.priority.add(s.priority);
        t.unclear.add(s.unclear);
        t.decision.add(s.decision);
        method.add(s.method);
        if let Some(d) = s.details {
            t.details.right += d.right;
            t.details.of += d.of;
        }
    }
    t.method = list.then_some(method);
    t
}

impl Render for PlannerOut {
    fn render(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{} case{}{}\n",
            self.cases.len(),
            if self.cases.len() == 1 { "" } else { "s" },
            if self.dry_run { " (dry run)" } else { "" }
        );
        for c in &self.cases {
            let _ = writeln!(s, "{}  · {} · {}", c.name, c.kind, c.method);
            match (&c.score, &c.skipped) {
                (Some(r), _) => {
                    let wrong = wrong(r);
                    let _ = writeln!(
                        s,
                        "  {}",
                        if wrong.is_empty() {
                            "all right".to_string()
                        } else {
                            format!("wrong: {}", wrong.join(", "))
                        }
                    );
                }
                (None, Some(why)) => {
                    let _ = writeln!(s, "  {why}");
                }
                (None, None) => {
                    let _ = writeln!(s, "  {}", clip(&c.request, 90));
                }
            }
        }
        let t = &self.totals;
        if t.ran > 0 {
            let _ = writeln!(s);
            for (name, x) in [
                ("duplicate", t.duplicate),
                ("priority", t.priority),
                ("details kept", t.details),
                ("unclear", t.unclear),
                ("decision", t.decision),
            ]
            .into_iter()
            .chain(t.method.map(|m| ("method", m)))
            {
                let _ = writeln!(s, "{name:<14}{} of {}", x.right, x.of);
            }
            let _ = writeln!(s, "not answered  {}", t.not_answered.join(", "));
            let _ = writeln!(s, "ran {} of {} · ${:.2}", t.ran, t.cases, t.cost_usd);
        }
        s
    }
}

/// The checks an answer failed, in words.
fn wrong(s: &Score) -> Vec<String> {
    let mut v = Vec::new();
    for (name, ok) in [
        ("duplicate", s.duplicate),
        ("priority", s.priority),
        ("unclear", s.unclear),
        ("decision", s.decision),
        ("method", s.method),
    ] {
        if ok == Some(false) {
            v.push(name.to_string());
        }
    }
    if !s.lost.is_empty() {
        v.push(format!("lost {}", s.lost.join("; ")));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const TYPES: [&str; 8] = [
        "feature", "bug", "question", "research", "design", "docs", "chore", "ops",
    ];
    const METHODS: [&str; 8] = [
        "direct",
        "questions",
        "map",
        "prototype",
        "research",
        "whole",
        "slices",
        "expand_contract",
    ];

    fn case(name: &str) -> Case {
        let set = set().unwrap();
        set.cases.into_iter().find(|c| c.name == name).unwrap()
    }

    fn answer(criteria: &[&str], priority: &str, decision: Decision, id: Option<&str>) -> Answer {
        Answer {
            title: "A title".into(),
            criteria: criteria.iter().map(|s| s.to_string()).collect(),
            priority: priority.into(),
            duplicate_of: None,
            decision,
            target: id.map(|i| i.parse().unwrap()),
            reason: String::new(),
            method: None,
            question: None,
        }
    }

    #[test]
    fn the_set_is_labelled_consistently() {
        let set = set().unwrap();
        assert!(set.cases.len() >= 40, "{}", set.cases.len());
        let names: BTreeSet<&str> = set.cases.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names.len(), set.cases.len(), "names are unique");
        let kinds: BTreeSet<&str> = set.cases.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, BTreeSet::from(TYPES), "every type has a case");
        for c in &set.cases {
            let n = &c.name;
            assert!(METHODS.contains(&c.method.as_str()), "{n}: {}", c.method);
            for p in &c.priority {
                assert!(["now", "next", "later"].contains(&p.as_str()), "{n}: {p}");
            }
            for d in &c.decision {
                assert!(
                    ["new", "merge", "follow_up", "duplicate"].contains(&d.as_str()),
                    "{n}: {d}"
                );
            }
            // Every item a label names is on the board, and a decision that
            // names an item says which.
            for id in c.duplicate_of.iter().chain([&c.target]) {
                assert!(
                    id.is_empty() || c.board.iter().any(|o| o.id.to_string() == *id),
                    "{n}: {id} isn't on its board"
                );
            }
            let names_one = c.decision.iter().any(|d| d != "new");
            assert!(!names_one || !c.target.is_empty(), "{n}: no target");
            assert!(
                c.details.iter().all(|any| !any.is_empty()),
                "{n}: a detail with no wording"
            );
        }
    }

    #[test]
    fn the_desk_messages_are_labelled_consistently() {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Desk {
            messages: Vec<Message>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Message {
            name: String,
            state: String,
            item: String,
            message: String,
            accept: Vec<String>,
            why: String,
        }
        // The desk's decisions (ADR 0076).
        const DECISIONS: [&str; 12] = [
            "answer",
            "ask_back",
            "amend",
            "reprioritize",
            "note",
            "pull_back",
            "follow_up",
            "new",
            "split",
            "hold",
            "release",
            "propose_drop",
        ];
        let desk: Desk = serde_json::from_str(include_str!("desk.json")).unwrap();
        let names: BTreeSet<&str> = desk.messages.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names.len(), desk.messages.len(), "names are unique");
        let mut seen = BTreeSet::new();
        for m in &desk.messages {
            // `triage` and `backlog` arrive with ADR 0068's steps; `project`
            // is a message about no item.
            assert!(
                ["triage", "backlog", "project"].contains(&m.state.as_str())
                    || serde_json::from_value::<State>(m.state.clone().into()).is_ok(),
                "{}: state {}",
                m.name,
                m.state
            );
            assert_eq!(m.item.is_empty(), m.state == "project", "{}", m.name);
            assert!(!m.message.is_empty() && !m.why.is_empty(), "{}", m.name);
            assert!(!m.accept.is_empty(), "{}", m.name);
            for d in &m.accept {
                assert!(DECISIONS.contains(&d.as_str()), "{}: {d}", m.name);
                seen.insert(d.as_str());
            }
        }
        assert_eq!(seen, BTreeSet::from(DECISIONS), "every decision has a case");
    }

    #[test]
    fn a_right_answer_scores_on_every_label() {
        let s = score(
            &case("bug-overlap-not-duplicate"),
            &answer(
                &["A webhook that answers 410 is REMOVED\n at once"],
                "next",
                Decision::Merge,
                Some("H-0041"),
            ),
        );
        assert_eq!(
            s,
            Score {
                duplicate: Some(true),
                priority: Some(true),
                details: Some(Tally { right: 2, of: 2 }),
                lost: vec![],
                unclear: Some(true),
                decision: Some(true),
                method: None,
            }
        );
    }

    #[test]
    fn a_wrong_answer_says_what_is_wrong() {
        let c = case("bug-overlap-not-duplicate");
        // The right decision on the wrong item, a lost detail, a priority
        // that doesn't fit, and a duplicate that isn't one.
        let mut a = answer(
            &["The webhook is removed"],
            "later",
            Decision::Merge,
            Some("H-0042"),
        );
        a.duplicate_of = Some("H-0041".parse().unwrap());
        let s = score(&c, &a);
        assert_eq!(s.duplicate, Some(false));
        assert_eq!(s.priority, Some(false));
        assert_eq!(s.details, Some(Tally { right: 1, of: 2 }));
        assert_eq!(s.lost, ["410"]);
        assert_eq!(s.decision, Some(false));
        assert_eq!(wrong(&s), ["duplicate", "priority", "decision", "lost 410"]);
        // No criteria at all, for a request that is clear.
        let s = score(&c, &answer(&[], "next", Decision::New, None));
        assert_eq!(s.unclear, Some(false));
    }

    #[test]
    fn a_lost_detail_is_not_kept_by_an_unrelated_word() {
        let lost = |name: &str, criterion: &str| {
            let a = answer(&[criterion], "next", Decision::New, None);
            score(&case(name), &a).lost.len()
        };
        for (name, criterion) in [
            (
                "feature-unrelated-board",
                "The orders page shows each order's customer",
            ),
            (
                "feature-too-big-to-fold",
                "A 10 percent or fixed discount, rounded to the cent",
            ),
            (
                "feature-export-date-range",
                "Rows from the export are inclusive; else 400; see docs",
            ),
            (
                "ops-secret",
                "Deliveries are signed with a new key above a threshold",
            ),
            ("chore-two-independent", "Many an aria-label of any type"),
            (
                "feature-follow-up-login",
                "The link is sent at once and lasts 1 hour",
            ),
        ] {
            assert_eq!(lost(name, criterion), 1, "{name}");
        }
        // Code quoting doesn't hide a wording.
        let quoted = "Percent and fixed, rounded; then the total is `0`";
        assert_eq!(lost("feature-too-big-to-fold", quoted), 0);
    }

    #[test]
    fn an_unclear_request_is_right_with_no_criteria_and_unlabelled_checks_are_absent() {
        let c = case("bug-too-vague");
        let s = score(&c, &answer(&[], "next", Decision::New, None));
        assert_eq!(s.unclear, Some(true));
        assert_eq!((s.priority, s.details, s.decision), (None, None, None));
        let s = score(&c, &answer(&["It works"], "next", Decision::New, None));
        assert_eq!(s.unclear, Some(false));
        let s = score(
            &case("question-retry"),
            &answer(&[], "next", Decision::New, None),
        );
        assert_eq!(s.unclear, None);
    }
}
