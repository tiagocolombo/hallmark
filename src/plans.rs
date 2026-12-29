//! Plans for a list of requests (ADR 0068): the Product Manager writes a
//! story for each one, the Lead decides how they get built against the open
//! items, and Hallmark checks the result before it is recorded.
//!
//! A plan (`P-0001`) is a journal of its own, `plans/P-0001/events.jsonl`,
//! append-only and folded like an item. Making one creates nothing else: no
//! item, branch or worktree.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{ErrorCode, HallError, Result};
use crate::intake::{self, Checks, Decision, RawPlan, Story};
use crate::item::ItemId;
use crate::journal::Hall;

/// `P-0003`. Numbered per repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlanId(pub u32);

impl fmt::Display for PlanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "P-{:04}", self.0)
    }
}

impl FromStr for PlanId {
    type Err = HallError;

    /// Accepts `P-0003`, `P-3` and `p3`. A bare number isn't one: it could be
    /// a request.
    fn from_str(s: &str) -> Result<Self> {
        let digits = s
            .trim()
            .strip_prefix(['P', 'p'])
            .map(|t| t.strip_prefix('-').unwrap_or(t));
        match digits
            .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|d| d.parse::<u32>().ok())
        {
            Some(n) if n > 0 => Ok(PlanId(n)),
            _ => Err(
                HallError::usage(format!("\"{s}\" is not a plan ID; IDs look like P-0003"))
                    .next(["hall plan --open"]),
            ),
        }
    }
}

impl Serialize for PlanId {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for PlanId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse()
            .map_err(|e: HallError| serde::de::Error::custom(e.message))
    }
}

impl JsonSchema for PlanId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PlanId".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^P-[0-9]{4,}$",
            "description": "A plan ID, such as P-0003"
        })
    }
}

/// Something a decision waits for: another decision of the same plan (`D2`)
/// or an open item (`H-0042`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum After {
    Decision(u32),
    Item(ItemId),
}

impl fmt::Display for After {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            After::Decision(n) => write!(f, "D{n}"),
            After::Item(id) => write!(f, "{id}"),
        }
    }
}

impl FromStr for After {
    type Err = HallError;

    fn from_str(s: &str) -> Result<Self> {
        let t = s.trim();
        if let Some(n) = t
            .strip_prefix(['D', 'd'])
            .and_then(|n| n.parse::<u32>().ok())
        {
            return Ok(After::Decision(n));
        }
        // A bare number would read as an item: it must be named as one.
        if !t.starts_with(['H', 'h']) {
            return Err(HallError::usage(format!(
                "\"{s}\" is neither a decision nor an item"
            )));
        }
        t.parse().map(After::Item)
    }
}

impl Serialize for After {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for After {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse()
            .map_err(|e: HallError| serde::de::Error::custom(e.message))
    }
}

impl JsonSchema for After {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "After".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^(D[0-9]+|H-[0-9]{4,})$",
            "description": "A decision of the same plan (D2) or an open item (H-0042)"
        })
    }
}

/// One request and the story the Product Manager wrote for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Planned {
    /// Its number in the plan, from 1.
    pub n: u32,
    pub request: String,
    /// What the person has to decide first. Until it is answered and the
    /// story planned again, nothing is made for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Asked>,
    #[serde(flatten)]
    pub story: Story,
}

/// A question the Product Manager asks before it writes criteria. It is in
/// the inbox under its ID, and `hall answer` settles it like any other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Asked {
    pub qid: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What the Product Manager recommends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Your answer, while the story still waits to be planned again. It is
    /// read from the inbox, not from the plan's journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

/// A decision that waits for answers: its own story's, or that of one it
/// comes after.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Held {
    pub decision: u32,
    /// The questions, such as `Q-3`.
    pub questions: Vec<String>,
}

/// How one or more stories get built.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    /// Its number in the plan, from 1: `D1` in `after`.
    pub n: u32,
    pub decision: Decision,
    /// The open item a merge, follow-up or duplicate names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ItemId>,
    /// The stories it covers, by number.
    pub stories: Vec<u32>,
    /// What must be done first.
    pub after: Vec<After>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Lines added plus removed. Absent when Hallmark took a group apart,
    /// which leaves no estimate for each story alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_lines: Option<u64>,
    /// The Lead's advice to whoever builds it: the simplest way in, what to
    /// reuse, the cost to avoid.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approach: String,
    /// The Lead's reason, or why Hallmark made it one new item.
    pub reason: String,
    /// Which part of its stories it builds, when they are too large for one
    /// review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice: Option<crate::slices::Slice>,
    /// A new project's foundation: its stack and what every other decision
    /// is built on, so each of them waits for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub foundation: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    /// Made and checked, and not applied, or not to the end.
    Proposed,
    /// Every decision was carried out (`hall plan apply`).
    Applied,
}

/// What applying one decision did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// A new backlog item.
    Created,
    /// Scope added to an open item.
    Merged,
    /// Nothing: the item covers it.
    Duplicate,
}

/// One decision, carried out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Applied {
    /// The decision's number: 2 for `D2`.
    pub decision: u32,
    pub outcome: Outcome,
    /// The item made, added to, or that covers it.
    pub item: ItemId,
    /// The Lead's reason, or why a merge became a new item.
    pub reason: String,
}

impl Applied {
    /// `created H-0007`, for the text replies.
    pub fn line(&self) -> String {
        match self.outcome {
            Outcome::Created => format!("created {}", self.item),
            Outcome::Merged => format!("added to {}", self.item),
            Outcome::Duplicate => format!("already covered by {}", self.item),
        }
    }
}

/// A plan, folded from its journal.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Plan {
    pub id: PlanId,
    pub state: PlanState,
    pub created_at: Timestamp,
    pub stories: Vec<Planned>,
    /// In the order to build them.
    pub decisions: Vec<Step>,
    /// What Hallmark's checks changed in the Lead's plan, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// What planning it cost at list prices, every run of it, failed ones
    /// too. Each item it makes or adds to is booked its decision's share: an
    /// equal one, and planning again splits what no applied decision has
    /// taken equally over the others.
    #[serde(skip_serializing_if = "is_zero")]
    pub cost_usd: f64,
    /// Each decision's share of it, by number.
    #[serde(skip)]
    pub(crate) shares: BTreeMap<u32, f64>,
    /// What applying it did, one entry per decision carried out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub applied: Vec<Applied>,
    /// The decisions that wait for your answers. `hall plan apply` leaves
    /// them out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<Held>,
    /// Why planning the answered stories again failed, one entry per try.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replan_failed: Vec<String>,
}

impl Plan {
    /// A decision's share of what planning cost.
    pub fn share_usd(&self, decision: u32) -> f64 {
        self.shares.get(&decision).copied().unwrap_or(0.0)
    }
}

/// Splits what planning has cost, less the shares of the applied decisions,
/// equally over the others: the shares always add up to the cost.
fn share_out(shares: &mut BTreeMap<u32, f64>, steps: &[Step], applied: &[Applied], cost_usd: f64) {
    let done = |n: u32| applied.iter().any(|a| a.decision == n);
    shares.retain(|n, _| done(*n));
    let left = cost_usd - shares.values().sum::<f64>();
    let open: Vec<u32> = steps.iter().map(|d| d.n).filter(|n| !done(*n)).collect();
    let share = left / open.len().max(1) as f64;
    shares.extend(open.into_iter().map(|n| (n, share)));
}

fn is_zero(usd: &f64) -> bool {
    *usd == 0.0
}

/// One line of a plan's journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlanEvent {
    /// Schema version of the line.
    pub v: u32,
    pub t: Timestamp,
    pub actor: String,
    pub plan: PlanId,
    #[serde(flatten)]
    pub body: PlanBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PlanBody {
    /// The requests, with the Product Manager's story for each.
    Stories { stories: Vec<Planned> },
    /// The Lead's decisions, after Hallmark's checks.
    Planned {
        decisions: Vec<Step>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<String>,
        /// What its runs cost, at list prices.
        #[serde(default, skip_serializing_if = "is_zero")]
        cost_usd: f64,
    },
    /// One decision was carried out.
    Applied(Applied),
    /// Every question was answered: these stories were planned again. They
    /// replace the ones with the same numbers, and the decisions on them.
    Replanned {
        stories: Vec<Planned>,
        decisions: Vec<Step>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<String>,
        #[serde(default, skip_serializing_if = "is_zero")]
        cost_usd: f64,
    },
    /// Planning them again failed.
    ReplanFailed { reason: String },
    /// What the runs of a try that gave no plan cost.
    Spent { cost_usd: f64 },
}

/// Folds a plan's journal. None until it holds both the stories and the
/// decisions.
pub fn fold(id: PlanId, events: &[PlanEvent]) -> Option<Plan> {
    let mut stories = None;
    let mut planned = None;
    let mut applied: Vec<Applied> = Vec::new();
    let mut replan_failed: Vec<String> = Vec::new();
    let mut cost_usd = 0.0;
    let mut shares = BTreeMap::new();
    for e in events {
        match &e.body {
            PlanBody::Stories { stories: s } => stories = Some((e.t, s.clone())),
            PlanBody::Planned {
                decisions,
                changed,
                cost_usd: usd,
            } => {
                planned = Some((decisions.clone(), changed.clone()));
                cost_usd += usd;
                share_out(&mut shares, decisions, &applied, cost_usd);
            }
            PlanBody::Applied(a) => applied.push(a.clone()),
            PlanBody::Replanned {
                stories: new,
                decisions,
                changed,
                cost_usd: usd,
            } => {
                cost_usd += usd;
                if let (Some((_, s)), Some((d, c))) = (&mut stories, &mut planned) {
                    let refused = replace(s, d, new, decisions, &applied);
                    c.extend(changed.iter().cloned());
                    c.extend(refused);
                    replan_failed.clear();
                    share_out(&mut shares, d, &applied, cost_usd);
                }
            }
            PlanBody::ReplanFailed { reason } => replan_failed.push(reason.clone()),
            PlanBody::Spent { cost_usd: usd } => {
                cost_usd += usd;
                if let Some((d, _)) = &planned {
                    share_out(&mut shares, d, &applied, cost_usd);
                }
            }
        }
    }
    let ((created_at, stories), (decisions, changed)) = (stories?, planned?);
    let done = |d: &Step| applied.iter().any(|a| a.decision == d.n);
    Some(Plan {
        id,
        state: if decisions.iter().all(done) {
            PlanState::Applied
        } else {
            PlanState::Proposed
        },
        created_at,
        held: held(&stories, &decisions),
        stories,
        decisions,
        changed,
        cost_usd,
        shares,
        applied,
        replan_failed,
    })
}

/// Puts stories that were planned again, and the decisions on them, in place
/// of the old ones. What waited for an old decision waits for the new ones
/// that hold its stories, and they still wait for what it waited for. A merge
/// that now closes a circle through its target becomes a new item, as in
/// [`check`]; returns what to say about each.
fn replace(
    stories: &mut [Planned],
    steps: &mut Vec<Step>,
    new: &[Planned],
    again: &[Step],
    applied: &[Applied],
) -> Vec<String> {
    for s in stories.iter_mut() {
        if let Some(n) = new.iter().find(|n| n.n == s.n) {
            *s = n.clone();
        }
    }
    let gone = |d: &Step| d.stories.iter().all(|s| new.iter().any(|n| n.n == *s));
    let old: Vec<Step> = steps.iter().filter(|d| gone(d)).cloned().collect();
    steps.retain(|d| !gone(d));
    let now = |after: &[After]| -> BTreeSet<After> {
        let mut out = BTreeSet::new();
        for a in after {
            match old.iter().find(|o| *a == After::Decision(o.n)) {
                Some(o) => out.extend(
                    again
                        .iter()
                        .filter(|d| d.stories.iter().any(|s| o.stories.contains(s)))
                        .map(|d| After::Decision(d.n)),
                ),
                None => {
                    out.insert(*a);
                }
            }
        }
        out
    };
    for step in steps.iter_mut() {
        step.after = now(&step.after).into_iter().collect();
    }
    let first = steps.len();
    steps.extend(again.iter().cloned());
    for i in first..steps.len() {
        let mine = steps[i].stories.clone();
        let theirs = old
            .iter()
            .filter(|o| o.stories.iter().any(|s| mine.contains(s)));
        let merged_into = steps[i]
            .target
            .filter(|_| steps[i].decision == Decision::Merge);
        for a in theirs.flat_map(|o| now(&o.after)) {
            // Stories grouped now may have waited for each other. A merge
            // has no need to wait for the item it joins.
            let circle = match a {
                After::Decision(n) => leads_to(steps, n, steps[i].n),
                After::Item(id) => merged_into == Some(id),
            };
            if !circle && !steps[i].after.contains(&a) {
                steps[i].after.push(a);
            }
        }
    }
    let changed = refuse_circles(steps, first, applied);
    wait_for_foundation(steps);
    changed
}

/// Puts a brief's foundation story in a decision of its own, which waits for
/// nothing, whatever the Lead made of it.
pub fn lay_foundation(raw: Vec<RawStep>) -> Vec<RawStep> {
    let mut raw = set_aside(raw, &[intake::FOUNDATION]);
    for r in &mut raw {
        if r.stories == [i64::from(intake::FOUNDATION)] {
            r.after.clear();
            r.reason = "Everything else is built on it.".into();
            // The Lead was told to leave it out.
            r.estimate_lines = 0;
        }
    }
    raw
}

/// Makes the decision on a brief's foundation the first one, marks it, and
/// makes every other new item wait for it.
pub fn foundation_first(steps: &mut Vec<Step>) {
    let Some(at) = steps.iter().position(|s| s.stories == [intake::FOUNDATION]) else {
        return;
    };
    let mut step = steps.remove(at);
    step.foundation = true;
    // The foundation waits for nothing, whatever the Lead made it wait for.
    step.after.clear();
    steps.insert(0, step);
    let now: BTreeMap<u32, u32> = steps.iter().map(|s| s.n).zip(1..).collect();
    for s in steps.iter_mut() {
        s.n = now[&s.n];
        for a in &mut s.after {
            if let After::Decision(n) = a {
                *n = now.get(n).copied().unwrap_or(*n);
            }
        }
        s.after.sort();
    }
    wait_for_foundation(steps);
}

/// In a plan with a foundation, every decision that makes an item comes after
/// it, directly or through another one.
fn wait_for_foundation(steps: &mut [Step]) {
    let Some(first) = steps.iter().find(|s| s.foundation).map(|s| s.n) else {
        return;
    };
    for i in 0..steps.len() {
        let s = &steps[i];
        if s.decision != Decision::Duplicate && !leads_to(steps, s.n, first) {
            steps[i].after.insert(0, After::Decision(first));
        }
    }
}

/// Turns each merge that waits for itself into a new item, the ones planned
/// again (from `first`) before the others. What was applied stays as it is.
fn refuse_circles(steps: &mut [Step], first: usize, applied: &[Applied]) -> Vec<String> {
    let mut changed = Vec::new();
    for i in (first..steps.len()).chain(0..first) {
        if steps[i].decision != Decision::Merge || applied.iter().any(|a| a.decision == steps[i].n)
        {
            continue;
        }
        // The graph goes by place, and the numbers have gaps by now.
        let place = |n: u32| steps.iter().position(|s| s.n == n);
        let after: Vec<Vec<After>> = steps
            .iter()
            .map(|s| {
                s.after
                    .iter()
                    .filter_map(|a| match a {
                        After::Decision(n) => place(*n).map(|j| After::Decision(j as u32 + 1)),
                        item => Some(*item),
                    })
                    .collect()
            })
            .collect();
        let targets = |d: Decision| -> Vec<Option<ItemId>> {
            steps
                .iter()
                .map(|s| s.target.filter(|_| s.decision == d))
                .collect()
        };
        let g = graph(
            &after,
            &targets(Decision::Merge),
            &targets(Decision::FollowUp),
        );
        if !reaches(&g, i, i) {
            continue;
        }
        let step = &mut steps[i];
        let Some(target) = step.target.take() else {
            continue;
        };
        let why = format!(
            "it waits for itself: it comes after what waits for {target}, which would take it"
        );
        changed.push(format!("D{} is a new item: {why}", step.n));
        step.decision = Decision::New;
        step.estimate_lines = None;
        step.approach = String::new();
        step.reason = format!("{why}; planned as one new item");
    }
    changed
}

/// Whether decision `from` is `to`, or comes after it through any others.
fn leads_to(steps: &[Step], from: u32, to: u32) -> bool {
    let mut seen = BTreeSet::from([from]);
    loop {
        let more: BTreeSet<u32> = steps
            .iter()
            .filter(|s| seen.contains(&s.n))
            .flat_map(|s| &s.after)
            .filter_map(|a| match a {
                After::Decision(n) => Some(*n),
                After::Item(_) => None,
            })
            .filter(|n| !seen.contains(n))
            .collect();
        if more.is_empty() {
            return seen.contains(&to);
        }
        seen.extend(more);
    }
}

/// The decisions on a story with a question, and those that come after them.
fn held(stories: &[Planned], steps: &[Step]) -> Vec<Held> {
    // The questions each decision waits for, spread until nothing changes.
    let mut waits: Vec<BTreeSet<&str>> = steps
        .iter()
        .map(|d| {
            stories
                .iter()
                .filter(|s| d.stories.contains(&s.n))
                .filter_map(|s| s.question.as_ref().map(|q| q.qid.as_str()))
                .collect()
        })
        .collect();
    loop {
        let before: usize = waits.iter().map(BTreeSet::len).sum();
        for (i, d) in steps.iter().enumerate() {
            for (j, on) in steps.iter().enumerate() {
                if d.after.contains(&After::Decision(on.n)) {
                    let theirs = waits[j].clone();
                    waits[i].extend(theirs);
                }
            }
        }
        if waits.iter().map(BTreeSet::len).sum::<usize>() == before {
            break;
        }
    }
    steps
        .iter()
        .zip(waits)
        .filter(|(_, w)| !w.is_empty())
        .map(|(d, w)| Held {
            decision: d.n,
            questions: w.into_iter().map(String::from).collect(),
        })
        .collect()
}

/// Puts each held story alone in a `new` decision, whatever the Lead made of
/// it: its answer may change everything. What waited for the decision it was
/// in waits for it too.
pub fn set_aside(mut raw: Vec<RawStep>, held: &[u32]) -> Vec<RawStep> {
    for &n in held {
        let is = |s: &i64| *s == i64::from(n);
        let from = raw.iter().position(|r| r.stories.iter().any(is));
        let mut own = RawStep {
            stories: vec![n.into()],
            decision: Decision::New.as_str().into(),
            reason: "It waits for your answer.".into(),
            ..Default::default()
        };
        match from {
            Some(i) if raw[i].stories.len() == 1 => {
                own.after = std::mem::take(&mut raw[i].after);
                own.estimate_lines = raw[i].estimate_lines;
                raw[i] = own;
            }
            Some(i) => {
                own.after = raw[i].after.clone();
                raw[i].stories.retain(|s| !is(s));
                let (was, now) = (format!("D{}", i + 1), format!("D{}", raw.len() + 1));
                for r in &mut raw {
                    if r.after.iter().any(|a| a.trim().eq_ignore_ascii_case(&was)) {
                        r.after.push(now.clone());
                    }
                }
                raw.push(own);
            }
            None => raw.push(own),
        }
    }
    raw
}

fn dir(hall: &Hall, id: PlanId) -> PathBuf {
    hall.plans_dir().join(id.to_string())
}

fn journal(hall: &Hall, id: PlanId) -> PathBuf {
    dir(hall, id).join("events.jsonl")
}

fn ids(hall: &Hall) -> Vec<PlanId> {
    let mut v: Vec<PlanId> = hall
        .plans_dir()
        .read_dir()
        .map(|rd| {
            rd.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Records a new plan under the next free ID, and keeps the model runs it
/// came from beside its journal.
pub fn record(hall: &Hall, actor: &str, made: intake::ListOutcome) -> Result<Plan> {
    let intake::ListOutcome {
        mut stories,
        decisions,
        changed,
        // `changed` already says why a decision stayed whole.
        unsliced: _,
        raw: runs,
        cost_usd,
        model: _,
    } = made;
    hall.with_repo_lock(|| {
        let id = PlanId(ids(hall).last().map_or(0, |p| p.0) + 1);
        // Asked first: a plan never names a question that isn't in the inbox.
        for s in &mut stories {
            if let Some(q) = &mut s.question {
                q.qid = hall.next_question_id_locked()?;
                let text = format!("{id} \"{}\": {}", s.story.title, q.text);
                let e = crate::event::Body::Question {
                    qid: q.qid.clone(),
                    text,
                    options: q.options.clone(),
                    default: q.default.clone(),
                    wait: None,
                    deadline: None,
                };
                hall.append(&hall.repo_events(), &crate::journal::ev(actor, None, e))?;
            }
        }
        let asks = stories.iter().any(|s| s.question.is_some());
        let events = [
            event(actor, id, PlanBody::Stories { stories }),
            event(
                actor,
                id,
                PlanBody::Planned {
                    decisions,
                    changed,
                    cost_usd,
                },
            ),
        ];
        for e in &events {
            hall.append(&journal(hall, id), e)?;
        }
        if asks {
            std::fs::write(waiting(hall, id), "")?;
        }
        save_runs(hall, id, &runs);
        fold(id, &events).ok_or_else(|| HallError::internal("a new plan doesn't fold"))
    })
}

fn event(actor: &str, id: PlanId, body: PlanBody) -> PlanEvent {
    PlanEvent {
        v: crate::event::EVENT_VERSION,
        t: Timestamp::now(),
        actor: actor.to_string(),
        plan: id,
        body,
    }
}

fn save_runs(hall: &Hall, id: PlanId, runs: &[(String, String)]) {
    let dir = dir(hall, id).join("runs");
    if std::fs::create_dir_all(&dir).is_ok() {
        // A plan can run a role twice (ADR 0068's slices): each run claims
        // a name of its own.
        for (role, text) in runs {
            if let Some(file) = crate::runner::claim_stream(&dir, role) {
                let _ = std::fs::write(file, text);
            }
        }
    }
}

/// Marks a plan that waits for answers, so an idle daemon looks for a file
/// instead of reading every plan's journal.
fn waiting(hall: &Hall, id: PlanId) -> PathBuf {
    dir(hall, id).join("waiting")
}

/// The plans marked as waiting for answers.
pub fn asking(hall: &Hall) -> Vec<PlanId> {
    let mut v = ids(hall);
    v.retain(|id| waiting(hall, *id).is_file());
    v
}

/// The plan and the story's title, when a waiting plan asked this question.
pub fn asker(hall: &Hall, qid: &str) -> Option<(PlanId, String)> {
    let is = |s: &&Planned| s.question.as_ref().is_some_and(|q| q.qid == qid);
    asking(hall)
        .into_iter()
        .filter_map(|id| load(hall, id).ok())
        .find_map(|p| {
            let title = p.stories.iter().find(is)?.story.title.clone();
            Some((p.id, title))
        })
}

/// Fills in the answers given to a plan's questions so far.
pub fn with_answers(ix: &crate::index::Index, mut plan: Plan) -> Result<Plan> {
    for q in plan.stories.iter_mut().filter_map(|s| s.question.as_mut()) {
        q.answer = ix.question(&q.qid)?.and_then(|row| row.answer);
    }
    Ok(plan)
}

/// Says why the daemon stopped trying to plan the answered stories again.
fn gave_up_file(root: &Path, id: PlanId) -> PathBuf {
    root.join("plans").join(id.to_string()).join("gave-up")
}

/// The daemon won't try this plan again: the inbox says so.
pub fn give_up(hall: &Hall, id: PlanId, reason: &str) -> Result<()> {
    std::fs::write(gave_up_file(&hall.root, id), reason)?;
    stop_waiting(hall, id);
    Ok(())
}

/// The plans the daemon gave up on, with the reason and when. `root` is the
/// hallmark dir.
pub fn gave_up(root: &Path) -> Vec<(PlanId, String, Timestamp)> {
    let Ok(plans) = root.join("plans").read_dir() else {
        return Vec::new();
    };
    let mut v: Vec<_> = plans
        .filter_map(|e| {
            let id: PlanId = e.ok()?.file_name().to_str()?.parse().ok()?;
            let file = gave_up_file(root, id);
            let reason = std::fs::read_to_string(&file).ok()?;
            let at = file.metadata().and_then(|m| m.modified()).ok()?;
            Some((id, reason, Timestamp::try_from(at).ok()?))
        })
        .collect();
    v.sort();
    v
}

/// The daemon looks at this plan no more.
pub fn stop_waiting(hall: &Hall, id: PlanId) {
    let _ = std::fs::remove_file(waiting(hall, id));
}

/// Nothing is left to plan again: the daemon doesn't look, and the inbox no
/// longer says it gave up.
pub fn settled(hall: &Hall, id: PlanId) {
    stop_waiting(hall, id);
    let _ = std::fs::remove_file(gave_up_file(&hall.root, id));
}

/// Records the held stories planned again. `stories` and `decisions` are
/// numbered from 1 among themselves; `held` has the stories' own numbers.
/// False when the plan holds none of them any more: another run was first.
pub fn record_again(
    hall: &Hall,
    actor: &str,
    id: PlanId,
    held: &[u32],
    made: intake::ListOutcome,
) -> Result<bool> {
    hall.with_repo_lock(|| {
        let plan = load(hall, id)?;
        let asks = |n: &u32| {
            plan.stories
                .iter()
                .any(|s| s.n == *n && s.question.is_some())
        };
        if held.is_empty() || !held.iter().all(asks) {
            if plan.held.is_empty() {
                stop_waiting(hall, id);
            }
            return Ok(false);
        }
        let own = |n: u32| held.get(n as usize - 1).copied().unwrap_or(n);
        let last = plan.decisions.iter().map(|d| d.n).max().unwrap_or(0);
        let mut stories = made.stories;
        for s in &mut stories {
            s.n = own(s.n);
        }
        let mut decisions = made.decisions;
        for d in &mut decisions {
            d.n += last;
            for s in &mut d.stories {
                *s = own(*s);
            }
            for a in &mut d.after {
                if let After::Decision(n) = a {
                    *n += last;
                }
            }
        }
        // They number the stories and decisions of that run alone.
        let changed = made
            .changed
            .into_iter()
            .map(|c| format!("planned again: {c}"))
            .collect();
        let body = PlanBody::Replanned {
            stories,
            decisions,
            changed,
            cost_usd: made.cost_usd,
        };
        hall.append(&journal(hall, id), &event(actor, id, body))?;
        save_runs(hall, id, &made.raw);
        settled(hall, id);
        Ok(true)
    })
}

/// Records that planning the answered stories again failed, unless another
/// run has planned them meanwhile.
pub fn record_replan_failed(hall: &Hall, actor: &str, id: PlanId, reason: &str) -> Result<()> {
    hall.with_repo_lock(|| {
        if load(hall, id)?.held.is_empty() {
            return Ok(());
        }
        let body = PlanBody::ReplanFailed {
            reason: reason.into(),
        };
        hall.append(&journal(hall, id), &event(actor, id, body))
    })
}

/// Records what a try at planning again cost when it gave no plan.
pub fn record_spent(hall: &Hall, actor: &str, id: PlanId, cost_usd: f64) -> Result<()> {
    if cost_usd <= 0.0 {
        return Ok(());
    }
    let body = PlanBody::Spent { cost_usd };
    hall.append(&journal(hall, id), &event(actor, id, body))
}

/// Claims the planning of a plan's held stories until the file is dropped.
/// None when another run has it. A reader probes it for a moment, so it is
/// asked for more than once.
pub fn claim(hall: &Hall, id: PlanId) -> Result<Option<std::fs::File>> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir(hall, id).join("planning"))?;
    // Up to a second: far longer than a probe lasts, even on a busy machine.
    for _ in 0..100 {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(std::fs::TryLockError::WouldBlock) => {
                crate::daemon::nap(std::time::Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    Ok(None)
}

/// Whether a run holds [`claim`] on this plan right now.
pub fn is_planning(hall: &Hall, id: PlanId) -> bool {
    let Ok(lock) = std::fs::File::open(dir(hall, id).join("planning")) else {
        return false;
    };
    matches!(
        lock.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    )
}

/// Claims the planning of the project's brief, as [`claim`] does a plan's.
pub fn claim_brief(hall: &Hall) -> Result<Option<std::fs::File>> {
    std::fs::create_dir_all(hall.plans_dir())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(hall.plans_dir().join("brief"))?;
    Ok(lock.try_lock().is_ok().then_some(lock))
}

/// Records that one decision was carried out.
pub fn record_applied(hall: &Hall, actor: &str, id: PlanId, a: &Applied) -> Result<()> {
    let body = PlanBody::Applied(a.clone());
    hall.append(&journal(hall, id), &event(actor, id, body))
}

pub fn load(hall: &Hall, id: PlanId) -> Result<Plan> {
    let text = crate::journal::read_locked(&journal(hall, id), 0)?;
    // A line a newer hall wrote is skipped, as in an item's journal.
    let events: Vec<PlanEvent> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    fold(id, &events).ok_or_else(|| {
        HallError::new(
            ErrorCode::PlanNotFound,
            format!("no plan {id} in this repository"),
        )
        .next(["hall plan --open"])
    })
}

/// Every plan that can be read, oldest first.
pub fn all(hall: &Hall) -> Vec<Plan> {
    ids(hall)
        .into_iter()
        .filter_map(|id| load(hall, id).ok())
        .collect()
}

/// One of the Lead's decisions, as returned (`plugin/schemas/decisions.json`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawStep {
    #[serde(default)]
    pub stories: Vec<i64>,
    #[serde(default)]
    pub decision: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub estimate_lines: u64,
    #[serde(default)]
    pub approach: String,
    #[serde(default)]
    pub reason: String,
}

/// Stories by their titles, for what `changed` says: a decision's number in
/// one run isn't its number in the plan.
pub fn named<'a>(titles: impl Iterator<Item = &'a str>) -> String {
    let quoted: Vec<String> = titles
        .map(|t| format!("\"{}\"", crate::output::clip(t.trim(), 72)))
        .collect();
    quoted.join(" and ")
}

/// Checks the Lead's plan for the stories with these `titles`, in order
/// (ADR 0068): Hallmark checks the plan, not the model. A decision that
/// breaks a rule becomes one new item per story, and so does a story no
/// decision covers. Returns the decisions, renumbered, and what was changed.
pub fn check(raw: Vec<RawStep>, titles: &[&str], c: &Checks) -> (Vec<Step>, Vec<String>) {
    let count = titles.len() as u32;
    let mut changed = Vec::new();
    // Why each of the Lead's decisions fails, if it does.
    let mut bad: Vec<Option<String>> = vec![None; raw.len()];

    // Every story in exactly one decision.
    let mut holders: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    let mut stories: Vec<Vec<u32>> = Vec::new();
    for (i, r) in raw.iter().enumerate() {
        let mut mine = BTreeSet::new();
        for s in &r.stories {
            match u32::try_from(*s) {
                Ok(n) if (1..=count).contains(&n) => {
                    mine.insert(n);
                }
                _ => bad[i] = Some(format!("it names story {s}, which doesn't exist")),
            }
        }
        for n in &mine {
            holders.entry(*n).or_default().push(i);
        }
        if mine.is_empty() {
            bad[i] = Some("it covers no story".into());
        }
        stories.push(mine.into_iter().collect());
    }
    for (n, by) in &holders {
        if by.len() > 1 {
            for i in by {
                bad[*i] = Some(format!("story {n} is in more than one decision"));
            }
        }
    }

    // What each one waits for: decisions of this plan, or open items.
    let mut after: Vec<Vec<After>> = Vec::new();
    for (i, r) in raw.iter().enumerate() {
        let mut mine = BTreeSet::new();
        for a in &r.after {
            let known = match a.parse::<After>() {
                Ok(After::Decision(n)) if (1..=raw.len() as u32).contains(&n) => {
                    Some(After::Decision(n))
                }
                Ok(After::Item(id)) if c.board.iter().any(|k| k.id == id) => Some(After::Item(id)),
                _ => None,
            };
            match known {
                Some(k) => {
                    mine.insert(k);
                }
                None => {
                    bad[i].get_or_insert(format!(
                        "it waits for \"{}\", which is neither a decision of this plan nor an \
                         open item",
                        a.trim()
                    ));
                }
            }
        }
        after.push(mine.into_iter().collect());
    }

    // An item waits for what merges into it, so a merge can close a circle
    // through its target. Such a merge is refused, and its waits stay: as a
    // new item it holds nothing up.
    let by_itself: Vec<Option<(Decision, Option<ItemId>)>> =
        raw.iter().map(|r| intake::check(&one(r), c).ok()).collect();
    let built_on: Vec<Option<ItemId>> = by_itself
        .iter()
        .map(|k| match k {
            Some((Decision::FollowUp, target)) => *target,
            _ => None,
        })
        .collect();
    let mut merges: Vec<Option<ItemId>> = by_itself
        .iter()
        .zip(&bad)
        .map(|(k, bad)| match k {
            Some((Decision::Merge, target)) if bad.is_none() => *target,
            _ => None,
        })
        .collect();
    loop {
        let g = graph(&after, &merges, &built_on);
        let Some(i) = (0..raw.len()).find(|&i| merges[i].is_some() && reaches(&g, i, i)) else {
            break;
        };
        if let Some(target) = merges[i].take() {
            bad[i] = Some(format!(
                "it waits for itself: it comes after what waits for {target}, which would take it"
            ));
        }
    }
    // Circles among the decisions themselves. Only the waits that lead back go.
    let none = vec![None; raw.len()];
    let g = graph(&after, &none, &none);
    for i in 0..raw.len() {
        if reaches(&g, i, i) {
            bad[i].get_or_insert("it waits for itself, through what it comes after".into());
            // Kept, the circle would come back between the new items.
            after[i].retain(|a| match a {
                After::Decision(d) => {
                    let d = *d as usize - 1;
                    d != i && !reaches(&g, d, i)
                }
                After::Item(_) => true,
            });
        }
    }

    // Each decision by the rules one request goes by. What merges into the
    // same item adds up, counting only the merges that stand.
    let mut board = c.board.to_vec();
    for (i, r) in raw.iter().enumerate() {
        if bad[i].is_some() {
            continue;
        }
        let checks = Checks {
            board: &board,
            ..*c
        };
        match intake::check(&one(r), &checks) {
            Err(why) => bad[i] = Some(why),
            Ok((Decision::Merge, target)) => {
                if let Some(card) = board.iter_mut().find(|k| Some(k.id) == target) {
                    card.lines += r.estimate_lines;
                }
            }
            Ok((Decision::New | Decision::FollowUp, _)) if stories[i].len() > 1 => {
                if r.estimate_lines > c.max_lines {
                    bad[i] = Some(format!(
                        "its stories together are an estimated {} lines, over \
                         intake.max_item_lines ({})",
                        r.estimate_lines, c.max_lines
                    ));
                } else if intake::mixes_security(c.security, &r.paths) {
                    bad[i] = Some(
                        "its stories would mix a security_review path with paths outside them"
                            .into(),
                    );
                }
            }
            Ok(_) => {}
        }
    }

    // Number what is left.
    let mut steps: Vec<Step> = Vec::new();
    let mut placed = BTreeSet::new();
    for (i, r) in raw.iter().enumerate() {
        let Some(why) = &bad[i] else {
            let n = steps.len() as u32 + 1;
            placed.extend(stories[i].iter().copied());
            let decision = Decision::parse(&r.decision).unwrap_or(Decision::New);
            steps.push(Step {
                n,
                decision,
                target: match decision {
                    Decision::New => None,
                    _ => r.target.parse().ok(),
                },
                stories: stories[i].clone(),
                after: after[i].clone(),
                paths: r.paths.clone(),
                estimate_lines: (r.estimate_lines > 0).then_some(r.estimate_lines),
                approach: r.approach.trim().to_string(),
                reason: r.reason.trim().to_string(),
                slice: None,
                foundation: false,
            });
            continue;
        };
        let own: Vec<u32> = stories[i]
            .iter()
            .copied()
            .filter(|s| !placed.contains(s))
            .collect();
        changed.push(format!(
            "the Lead's decision {} ({}) was replaced: {why}",
            i + 1,
            if stories[i].is_empty() {
                "no story".to_string()
            } else {
                format!("stories {}", list(&stories[i]))
            },
        ));
        // One story keeps its estimate; a group's says nothing of each.
        let lines = (stories[i].len() == 1 && r.estimate_lines > 0).then_some(r.estimate_lines);
        for s in own {
            let n = steps.len() as u32 + 1;
            placed.insert(s);
            steps.push(Step {
                estimate_lines: lines,
                ..alone(n, s, after[i].clone(), why)
            });
        }
    }
    for s in 1..=count {
        if placed.insert(s) {
            let why = "the Lead left it out";
            changed.push(format!("story {s} is one new item: {why}"));
            steps.push(alone(steps.len() as u32 + 1, s, Vec::new(), why));
        }
    }
    // Waiting for one of the Lead's decisions is waiting for every step that
    // holds one of its stories now.
    let holds: Vec<(u32, Vec<u32>)> = steps.iter().map(|s| (s.n, s.stories.clone())).collect();
    for step in &mut steps {
        let mut mine = BTreeSet::new();
        for a in &step.after {
            match a {
                After::Decision(d) => {
                    let theirs = &stories[*d as usize - 1];
                    mine.extend(
                        holds
                            .iter()
                            .filter(|(n, s)| *n != step.n && s.iter().any(|x| theirs.contains(x)))
                            .map(|(n, _)| After::Decision(*n)),
                    );
                }
                item => {
                    mine.insert(*item);
                }
            }
        }
        step.after = mine.into_iter().collect();
    }
    // A story that moved between decisions can close a new circle.
    let targets = |d: Decision| -> Vec<Option<ItemId>> {
        steps
            .iter()
            .map(|s| s.target.filter(|_| s.decision == d))
            .collect()
    };
    let (merges, built_on) = (targets(Decision::Merge), targets(Decision::FollowUp));
    for i in 0..steps.len() {
        let after: Vec<Vec<After>> = steps.iter().map(|s| s.after.clone()).collect();
        let g = graph(&after, &merges, &built_on);
        if !reaches(&g, i, i) {
            continue;
        }
        let before = steps[i].after.len();
        steps[i].after.retain(|a| {
            let next = match a {
                After::Decision(d) => vec![*d as usize - 1],
                After::Item(id) => merging(&merges, *id),
            };
            !next.into_iter().any(|j| j == i || reaches(&g, j, i))
        });
        if steps[i].after.len() < before {
            changed.push(format!(
                "{} no longer waits for some of what it came after: it would wait for itself",
                named(steps[i].stories.iter().map(|s| titles[*s as usize - 1]))
            ));
        }
    }
    (steps, changed)
}

/// The Lead's decision as a single request's, for [`intake::check`].
fn one(r: &RawStep) -> RawPlan {
    RawPlan {
        decision: r.decision.clone(),
        target: r.target.clone(),
        reason: r.reason.clone(),
        paths: r.paths.clone(),
        estimate_lines: r.estimate_lines,
        ..Default::default()
    }
}

/// Story `s` as one new item of its own.
fn alone(n: u32, s: u32, after: Vec<After>, why: &str) -> Step {
    Step {
        n,
        decision: Decision::New,
        target: None,
        stories: vec![s],
        after,
        paths: Vec::new(),
        estimate_lines: None,
        // The advice was for the decision as a whole.
        approach: String::new(),
        reason: format!("{why}; planned as one new item"),
        slice: None,
        foundation: false,
    }
}

/// The decisions that merge into `item`, by index.
fn merging(merges: &[Option<ItemId>], item: ItemId) -> Vec<usize> {
    (0..merges.len())
        .filter(|&j| merges[j] == Some(item))
        .collect()
}

/// The decisions each decision (from 0) waits for: those it names, and those
/// that merge into an open item it comes after or follows up (`built_on`).
fn graph(
    after: &[Vec<After>],
    merges: &[Option<ItemId>],
    built_on: &[Option<ItemId>],
) -> Vec<Vec<usize>> {
    after
        .iter()
        .zip(built_on)
        .map(|(mine, on)| {
            let mut next: Vec<usize> = on.iter().flat_map(|id| merging(merges, *id)).collect();
            for a in mine {
                match a {
                    After::Decision(d) => next.push(*d as usize - 1),
                    After::Item(id) => next.extend(merging(merges, *id)),
                }
            }
            next
        })
        .collect()
}

/// Whether `from` waits for `to`, directly or through others.
fn reaches(graph: &[Vec<usize>], from: usize, to: usize) -> bool {
    let mut seen = BTreeSet::new();
    let mut todo = vec![from];
    while let Some(i) = todo.pop() {
        for &d in &graph[i] {
            if d == to {
                return true;
            }
            if seen.insert(d) {
                todo.push(d);
            }
        }
    }
    false
}

pub fn list(ns: &[u32]) -> String {
    ns.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Card, Changed};
    use crate::item::State;

    /// Stories 1 and 3 were held, 3 after 2 after 1. Planned again as one
    /// decision, they can't wait for 2, which waits for them.
    #[test]
    fn stories_grouped_when_planned_again_make_no_circle() {
        let step = |n, stories: &[u32], after: &[u32]| Step {
            n,
            decision: Decision::New,
            target: None,
            stories: stories.to_vec(),
            after: after.iter().map(|d| After::Decision(*d)).collect(),
            paths: vec![],
            estimate_lines: None,
            approach: String::new(),
            reason: String::new(),
            slice: None,
            foundation: false,
        };
        let story = |n| Planned {
            n,
            request: String::new(),
            question: None,
            story: Story {
                title: String::new(),
                criteria: vec![],
                priority: "next".into(),
                reason: String::new(),
                duplicate_of: None,
            },
        };
        let mut stories = [story(1), story(2), story(3)];
        let mut steps = vec![step(1, &[1], &[]), step(2, &[2], &[1]), step(3, &[3], &[2])];
        let again = [step(4, &[1, 3], &[])];
        replace(&mut stories, &mut steps, &[story(1), story(3)], &again, &[]);
        assert_eq!(steps, [step(2, &[2], &[4]), step(4, &[1, 3], &[])]);
    }

    fn planned(n: u32, qid: Option<&str>) -> Planned {
        Planned {
            n,
            request: String::new(),
            question: qid.map(|q| Asked {
                qid: q.into(),
                text: "Per what?".into(),
                options: vec![],
                default: None,
                answer: None,
            }),
            story: Story {
                title: "Cap".into(),
                criteria: vec![],
                priority: "next".into(),
                reason: String::new(),
                duplicate_of: None,
            },
        }
    }

    /// D1 comes after H-0001 and was applied; the held story, after D1, is
    /// planned again as a merge into H-0001.
    #[test]
    fn a_merge_planned_again_cannot_wait_for_what_waits_for_its_target() {
        let target: ItemId = "H-0001".parse().unwrap();
        let mut stories = [planned(1, None), planned(2, Some("Q-1"))];
        let mut steps = vec![
            alone(1, 1, vec![After::Item(target)], "x"),
            alone(2, 2, vec![After::Decision(1)], "x"),
        ];
        let mut merge = alone(3, 2, vec![], "x");
        merge.decision = Decision::Merge;
        merge.target = Some(target);
        let applied = [Applied {
            decision: 1,
            outcome: Outcome::Created,
            item: "H-0002".parse().unwrap(),
            reason: String::new(),
        }];
        let changed = replace(
            &mut stories,
            &mut steps,
            &[planned(2, None)],
            &[merge],
            &applied,
        );
        assert_eq!(steps[1].decision, Decision::New);
        assert_eq!(steps[1].target, None);
        assert_eq!(steps[1].after, [After::Decision(1)]);
        assert!(changed[0].contains("waits for itself"), "{changed:?}");
    }

    #[test]
    fn a_merge_planned_again_drops_an_old_wait_for_its_target() {
        let target: ItemId = "H-0001".parse().unwrap();
        let mut stories = [planned(1, Some("Q-1"))];
        let mut steps = vec![alone(1, 1, vec![After::Item(target)], "x")];
        let mut merge = alone(2, 1, vec![], "x");
        merge.decision = Decision::Merge;
        merge.target = Some(target);
        let changed = replace(
            &mut stories,
            &mut steps,
            &[planned(1, None)],
            std::slice::from_ref(&merge),
            &[],
        );
        assert_eq!(steps, [merge]);
        assert!(changed.is_empty(), "{changed:?}");
    }

    /// D2 merges into H-0001 after the held D1, which is planned again as a
    /// follow-up of H-0001: the older merge would now wait for itself.
    #[test]
    fn an_older_merge_cannot_wait_for_a_follow_up_of_its_target() {
        let target: ItemId = "H-0001".parse().unwrap();
        let mut stories = [planned(1, Some("Q-1")), planned(2, None)];
        let mut merge = alone(2, 2, vec![After::Decision(1)], "x");
        merge.decision = Decision::Merge;
        merge.target = Some(target);
        let mut steps = vec![alone(1, 1, vec![], "x"), merge];
        let mut follow = alone(3, 1, vec![], "x");
        follow.decision = Decision::FollowUp;
        follow.target = Some(target);
        let changed = replace(
            &mut stories,
            &mut steps,
            &[planned(1, None)],
            &[follow],
            &[],
        );
        assert_eq!(steps[0].decision, Decision::New);
        assert_eq!(steps[0].target, None);
        assert_eq!(steps[0].after, [After::Decision(3)]);
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert!(changed[0].starts_with("D2 is a new item"), "{changed:?}");
    }

    #[test]
    fn a_claim_outlasts_a_readers_probe() {
        let tmp = tempfile::tempdir().unwrap();
        let hall = Hall {
            root: tmp.path().join("hallmark"),
        };
        let id = PlanId(1);
        std::fs::create_dir_all(dir(&hall, id)).unwrap();
        let probe = std::fs::File::create(dir(&hall, id).join("planning")).unwrap();
        probe.lock_shared().unwrap();
        std::thread::scope(|s| {
            s.spawn(move || {
                crate::daemon::nap(std::time::Duration::from_millis(100));
                drop(probe);
            });
            assert!(claim(&hall, id).unwrap().is_some());
        });
    }

    #[test]
    fn a_second_result_for_the_same_stories_is_thrown_away() {
        let tmp = tempfile::tempdir().unwrap();
        let hall = Hall {
            root: tmp.path().join("hallmark"),
        };
        let plan = record(
            &hall,
            "you",
            intake::ListOutcome {
                stories: vec![planned(1, Some(""))],
                decisions: vec![alone(1, 1, vec![], "x")],
                changed: vec![],
                unsliced: None,
                raw: vec![],
                cost_usd: 0.0,
                model: None,
            },
        )
        .unwrap();
        let made = || intake::ListOutcome {
            stories: vec![planned(1, None)],
            decisions: vec![alone(1, 1, vec![], "x")],
            changed: vec![],
            unsliced: None,
            raw: vec![],
            cost_usd: 0.0,
            model: None,
        };
        assert!(record_again(&hall, "you", plan.id, &[1], made()).unwrap());
        let len = || std::fs::metadata(journal(&hall, plan.id)).unwrap().len();
        let before = len();
        assert!(!record_again(&hall, "you", plan.id, &[1], made()).unwrap());
        record_replan_failed(&hall, "you", plan.id, "too late").unwrap();
        assert_eq!(len(), before);
    }

    fn card(id: &str, state: State, lines: u64) -> Card {
        Card {
            id: id.parse().unwrap(),
            title: "Open".into(),
            state,
            parent: None,
            request: None,
            criteria: vec![],
            summary: None,
            pr_url: None,
            changed: vec![Changed {
                path: "src/a.rs".into(),
                lines,
            }],
            lines,
        }
    }

    fn raw(stories: &[i64], decision: &str, target: &str, after: &[&str], est: u64) -> RawStep {
        RawStep {
            stories: stories.to_vec(),
            decision: decision.into(),
            target: target.into(),
            after: after.iter().map(|s| s.to_string()).collect(),
            paths: vec!["src/a.rs".into()],
            estimate_lines: est,
            approach: "Reuse the queue.".into(),
            reason: "because".into(),
        }
    }

    fn run(raws: Vec<RawStep>, count: u32) -> (Vec<Step>, Vec<String>) {
        run_with(raws, count, &[])
    }

    fn run_with(raws: Vec<RawStep>, count: u32, security: &[String]) -> (Vec<Step>, Vec<String>) {
        let board = [
            card("H-0001", State::Development, 200),
            card("H-0002", State::Review, 10),
        ];
        let titles: Vec<String> = (1..=count).map(|n| format!("S{n}")).collect();
        check(
            raws,
            &titles.iter().map(String::as_str).collect::<Vec<_>>(),
            &Checks {
                board: &board,
                max_lines: 400,
                security,
                no_merge: false,
                exists: &|_| false,
            },
        )
    }

    /// `D1 new [1, 2] after D2` for each step.
    fn shape(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .map(|s| {
                let mut t = format!("D{} {} {:?}", s.n, s.decision.as_str(), s.stories);
                if let Some(id) = s.target {
                    t.push_str(&format!(" {id}"));
                }
                for a in &s.after {
                    t.push_str(&format!(" after {a}"));
                }
                t
            })
            .collect()
    }

    #[test]
    fn a_good_plan_stands_as_it_is() {
        let (steps, changed) = run(
            vec![
                raw(&[1, 3], "new", "", &[], 120),
                raw(&[2], "merge", "H-0001", &[], 100),
                raw(&[4], "follow_up", "H-2", &["D1", "H-0002"], 500),
            ],
            4,
        );
        assert_eq!(
            shape(&steps),
            [
                "D1 new [1, 3]",
                "D2 merge [2] H-0001",
                "D3 follow_up [4] H-0002 after D1 after H-0002",
            ]
        );
        assert!(changed.is_empty(), "{changed:?}");
        assert_eq!(steps[0].estimate_lines, Some(120));
        assert_eq!(steps[0].approach, "Reuse the queue.");
    }

    #[test]
    fn every_story_ends_in_exactly_one_decision() {
        let (steps, changed) = run(
            vec![
                raw(&[1, 2], "new", "", &[], 50),
                raw(&[2, 3], "new", "", &["D1"], 50),
                raw(&[9], "new", "", &[], 50),
                raw(&[], "new", "", &[], 50),
            ],
            4,
        );
        assert_eq!(
            shape(&steps),
            [
                "D1 new [1]",
                "D2 new [2]",
                "D3 new [3] after D1 after D2",
                "D4 new [4]",
            ]
        );
        assert_eq!(changed.len(), 5, "{changed:?}");
        assert!(changed[0].contains("story 2 is in more than one decision"));
        assert!(changed[2].contains("no story"), "{changed:?}");
        assert!(changed[4].contains("story 4 is one new item: the Lead left it out"));
        assert_eq!(steps[0].estimate_lines, None);
        assert_eq!(steps[0].approach, "");
    }

    #[test]
    fn a_decision_that_breaks_a_rule_is_one_new_item_per_story() {
        // Past development; over the limit together; a group too big; a
        // target that isn't open; a word that isn't a decision.
        for (r, why) in [
            (raw(&[1, 2], "merge", "H-0002", &[], 10), "past development"),
            (raw(&[1, 2], "merge", "H-0001", &[], 201), "max_item_lines"),
            (raw(&[1, 2], "new", "", &[], 401), "max_item_lines"),
            (raw(&[1, 2], "duplicate", "H-0009", &[], 0), "doesn't exist"),
            (raw(&[1, 2], "slices", "", &[], 10), "unknown"),
        ] {
            let (steps, changed) = run(vec![r], 2);
            assert_eq!(shape(&steps), ["D1 new [1]", "D2 new [2]"], "{why}");
            assert!(changed[0].contains(why), "{changed:?}");
            assert!(steps[0].reason.contains(why), "{}", steps[0].reason);
        }
        // Exactly at the limit stands, and one big story can't be cut here.
        assert!(run(vec![raw(&[1, 2], "new", "", &[], 400)], 2).1.is_empty());
        assert!(run(vec![raw(&[1], "new", "", &[], 900)], 1).1.is_empty());
    }

    #[test]
    fn merges_into_one_item_add_up() {
        let (steps, changed) = run(
            vec![
                raw(&[1], "merge", "H-0001", &[], 150),
                raw(&[2], "merge", "H-0001", &[], 100),
            ],
            2,
        );
        assert_eq!(shape(&steps), ["D1 merge [1] H-0001", "D2 new [2]"]);
        assert!(changed[0].contains("350 changed lines"), "{changed:?}");
    }

    #[test]
    fn a_group_never_mixes_security_paths_with_others() {
        let sec = ["src/auth/**".to_string()];
        let on = |paths: &[&str]| RawStep {
            paths: paths.iter().map(|s| s.to_string()).collect(),
            ..raw(&[1, 2], "new", "", &[], 10)
        };
        for (paths, ok) in [
            (&["src/auth/a.rs", "src/auth/b.rs"][..], true),
            (&["src/a.rs", "docs"], true),
            (&["src/auth/a.rs", "src/a.rs"], false),
            (&["src"], false),
            (&[], false),
        ] {
            let (_, changed) = run_with(vec![on(paths)], 2, &sec);
            assert_eq!(changed.is_empty(), ok, "{paths:?}: {changed:?}");
        }
    }

    #[test]
    fn a_circle_is_broken_and_what_is_outside_it_still_waits() {
        let (steps, changed) = run(
            vec![
                raw(&[1], "new", "", &["D2", "H-0001"], 10),
                raw(&[2], "new", "", &["D1"], 10),
                raw(&[3], "new", "", &["D2"], 10),
                raw(&[4], "new", "", &["D4"], 10),
            ],
            4,
        );
        assert_eq!(
            shape(&steps),
            [
                "D1 new [1] after H-0001",
                "D2 new [2]",
                "D3 new [3] after D2",
                "D4 new [4]"
            ]
        );
        assert_eq!(changed.len(), 3, "{changed:?}");
        assert!(changed[0].contains("waits for itself"));
    }

    #[test]
    fn breaking_a_circle_keeps_the_waits_outside_it() {
        let (steps, changed) = run(
            vec![
                raw(&[1], "new", "", &["D2", "D3"], 10),
                raw(&[2], "new", "", &["D1"], 10),
                raw(&[3], "new", "", &[], 10),
            ],
            3,
        );
        assert_eq!(
            shape(&steps),
            ["D1 new [1] after D3", "D2 new [2]", "D3 new [3]"]
        );
        assert_eq!(changed.len(), 2, "{changed:?}");
    }

    #[test]
    fn a_circle_through_a_merges_target_refuses_the_merge() {
        // Directly, through another decision, and through a follow-up, which
        // builds on the target without saying so.
        let (steps, changed) = run(vec![raw(&[1], "merge", "H-0001", &["H-0001"], 10)], 1);
        assert_eq!(shape(&steps), ["D1 new [1] after H-0001"]);
        assert!(changed[0].contains("waits for itself"), "{changed:?}");
        for (decision, target, after) in
            [("new", "", &["H-0001"][..]), ("follow_up", "H-0001", &[])]
        {
            let (steps, changed) = run(
                vec![
                    raw(&[1], "merge", "H-0001", &["D2"], 10),
                    raw(&[2], decision, target, after, 10),
                ],
                2,
            );
            assert_eq!(steps[0].decision, Decision::New, "{:?}", shape(&steps));
            assert_eq!(steps[0].after, [After::Decision(2)]);
            assert_eq!(steps[1].decision.as_str(), decision);
            assert_eq!(steps[1].after.len(), after.len());
            assert_eq!(changed.len(), 1, "{changed:?}");
        }
        // Waiting for the merge's target alone is no circle.
        let (_, changed) = run(
            vec![
                raw(&[1], "merge", "H-0001", &[], 10),
                raw(&[2], "new", "", &["H-0001", "D1"], 10),
            ],
            2,
        );
        assert!(changed.is_empty(), "{changed:?}");
    }

    #[test]
    fn a_refused_merge_uses_none_of_its_targets_lines() {
        let (steps, changed) = run(
            vec![
                raw(&[1], "merge", "H-0001", &["D9"], 150),
                raw(&[2], "merge", "H-0001", &[], 100),
            ],
            2,
        );
        assert_eq!(shape(&steps), ["D1 new [1]", "D2 merge [2] H-0001"]);
        assert_eq!(changed.len(), 1, "{changed:?}");
    }

    #[test]
    fn a_circle_closed_by_a_moved_story_is_broken_too() {
        // Story 1 is in D1 and D2, so D2's other story holds both apart; D3
        // waits for D2, and D1 for D3.
        let (steps, changed) = run(
            vec![
                raw(&[1], "new", "", &["D3"], 10),
                raw(&[1, 2], "new", "", &[], 10),
                raw(&[3], "new", "", &["D2"], 10),
            ],
            3,
        );
        assert_eq!(
            shape(&steps),
            ["D1 new [1]", "D2 new [2]", "D3 new [3] after D1 after D2"]
        );
        let last = changed.last().unwrap();
        assert!(last.starts_with("\"S1\" no longer waits"), "{changed:?}");
        assert!(last.contains("would wait for itself"), "{changed:?}");
    }

    #[test]
    fn waiting_for_something_unknown_fails_the_decision() {
        for a in ["D7", "D0", "H-0099", "1", "the login"] {
            let (steps, changed) = run(vec![raw(&[1], "merge", "H-0001", &[a], 10)], 1);
            assert_eq!(shape(&steps), ["D1 new [1]"], "{a}");
            assert!(changed[0].contains(a), "{changed:?}");
        }
    }

    #[test]
    fn plan_ids() {
        for s in ["P-0003", "P-3", "p3", " p-3 "] {
            assert_eq!(s.parse::<PlanId>().unwrap(), PlanId(3), "{s}");
        }
        assert_eq!(PlanId(3).to_string(), "P-0003");
        for s in [
            "3",
            "P-0",
            "P",
            "P-",
            "P-+3",
            "P3 retries",
            "Plan",
            "H-0003",
        ] {
            assert!(s.parse::<PlanId>().is_err(), "{s}");
        }
    }
}
