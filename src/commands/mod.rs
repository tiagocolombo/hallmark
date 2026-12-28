//! One module per group of commands. Each returns a [`Response`] whose data
//! type is also registered in `meta::schema`.

pub mod apply;
pub mod ask;
pub mod budget;
pub mod config;
pub mod daemon;
pub mod doctor;
pub mod engines;
pub mod eval;
pub mod extensions;
pub mod fix;
pub mod flow;
pub mod gazette;
pub mod hud;
pub mod init;
pub mod library;
pub mod merge;
pub mod meta;
pub mod new;
pub mod next;
pub mod notify;
pub mod plan;
pub mod project;
pub mod ps;
pub mod queue;
pub mod record;
pub mod review;
pub mod setup;
pub mod spec;
pub mod start;
pub mod stats;
pub mod status;
pub mod threads;
pub mod trace;
pub mod update;
pub mod verify;
pub mod watch;
pub mod wizard;

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::Serialize;

use crate::event::short;
use crate::item::{Issue, Item, ItemId, State};
use crate::output::Render;

/// An item as commands report it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ItemView {
    pub id: ItemId,
    pub title: String,
    pub state: State,
    /// The room this state happens in.
    pub room: String,
    pub branch: String,
    /// Where the sweeper moved the branch once the item was over
    /// (`sweep_branches`, ADR 0091): `git branch <branch> <branch_ref>`
    /// brings it back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_ref: Option<String>,
    pub worktree: String,
    pub base: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<Issue>,
    pub round: u32,
    pub rejects: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hallmark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_reason: Option<String>,
    /// Waiting for the Delivery office to rebase it onto its base.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebase: Option<crate::item::RebaseRequest>,
    /// New PR comments waiting for the Delivery office's dev run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<crate::item::FeedbackRequest>,
    /// The PR's failing CI, waiting for the Delivery office's dev run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ci_fix: Option<crate::item::CiFixRequest>,
    /// How the shipped PR ended: merged or closed. `merged` too for work
    /// merged on this machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivered: Option<String>,
    /// When `delivered` was recorded: the merge or the close.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<Timestamp>,
    /// A person accepted the merged item (`hall accept`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted: Option<crate::item::Accepted>,
    /// A shipped PR the Delivery office still watches (open, top-level item).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub watched: bool,
    /// The reviewer's diagnosis from the verdict that escalated the item
    /// (ADR 0060).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escalation: Option<String>,
    /// The merged PR was reverted on its base (ADR 0061).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverted: Option<crate::item::Reverted>,
    /// The reviewer asked for a person's approval before the merge, and why
    /// (ADR 0063).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_person: Option<String>,
    /// now, next or later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// The Lead's estimate of the changed lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate_lines: Option<u64>,
    /// Its share of what planning cost, at list prices. Not in `usage`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planning_usd: Option<f64>,
    /// The items this one starts after.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<ItemId>,
    /// Of `after`, the ones not finished yet (`hall status` fills it in for
    /// a backlog item).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<ItemId>,
    pub created_at: Timestamp,
    pub state_since: Timestamp,
}

impl From<&Item> for ItemView {
    fn from(i: &Item) -> Self {
        ItemView {
            id: i.id,
            title: i.title.clone(),
            state: i.state,
            room: i.state.room().into(),
            branch: i.branch.clone(),
            branch_ref: i.branch_ref.clone(),
            worktree: i.worktree.clone(),
            base: i.base.clone(),
            issue: i.issue.clone(),
            round: i.round,
            rejects: i.rejects,
            sha: i.frozen_sha.clone(),
            hallmark: i.hallmark_sha.clone(),
            pr_url: i.pr_url.clone(),
            summary: i.summary.clone(),
            drop_reason: i.drop_reason.clone(),
            rebase: i.rebase.clone(),
            feedback: i.feedback.clone(),
            ci_fix: i.ci_fix.clone(),
            delivered: i.delivered.clone(),
            delivered_at: i.delivered_at,
            accepted: i.accepted.clone(),
            watched: crate::delivery::is_watched(i),
            escalation: i.escalation.clone(),
            reverted: i.reverted.clone(),
            needs_person: i.needs_person.clone(),
            priority: i.priority.clone(),
            estimate_lines: i.estimate_lines,
            planning_usd: i.planning_usd,
            after: i.after.clone(),
            waits_for: Vec::new(),
            created_at: i.created_at,
            state_since: i.state_since,
        }
    }
}

/// `H-0001, H-0002`.
pub fn id_list(ids: &[ItemId]) -> String {
    let v: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
    v.join(", ")
}

impl Render for ItemView {
    fn render(&self) -> String {
        let mut s = format!("{} · {}\n", self.id, self.title);
        s.push_str(&format!(
            "  state     {} ({})\n",
            self.state.label(),
            self.room
        ));
        if self.round > 0 {
            s.push_str(&format!(
                "  round     {} · rejected {}\n",
                self.round, self.rejects
            ));
        }
        if let Some(sha) = &self.sha {
            s.push_str(&format!("  commit    {}\n", short(sha)));
        }
        if let Some(h) = &self.hallmark {
            s.push_str(&format!("  hallmark  {}\n", short(h)));
        }
        if let Some(p) = &self.priority {
            s.push_str(&format!("  priority  {p}\n"));
        }
        if let Some(n) = self.estimate_lines {
            s.push_str(&format!("  estimate  {n} lines\n"));
        }
        if let Some(usd) = self.planning_usd {
            s.push_str(&format!("  planning  {}\n", crate::usage::fmt_usd(usd)));
        }
        if !self.after.is_empty() {
            s.push_str(&format!("  after     {}\n", id_list(&self.after)));
        }
        if !self.branch.is_empty() {
            s.push_str(&format!("  branch    {}\n", self.branch));
            s.push_str(&format!("  worktree  {}\n", self.worktree));
        }
        if let Some(i) = &self.issue {
            s.push_str(&format!("  issue     #{}\n", i.number));
        }
        if let Some(p) = &self.pr_url {
            s.push_str(&format!("  PR        {p}\n"));
        }
        if let Some(a) = &self.accepted {
            match &a.note {
                Some(n) => s.push_str(&format!("  accepted  \"{n}\"\n")),
                None => s.push_str("  accepted  yes\n"),
            }
        }
        if let Some(r) = &self.drop_reason {
            s.push_str(&format!("  dropped   \"{r}\"\n"));
        }
        s
    }
}

/// The `propose-ready` command for an item, as a hint. An item with
/// acceptance criteria needs `--tested` (ADR 0068), so the hint has it.
pub fn propose_ready_hint(item: &Item) -> String {
    let tested = if item.has_criteria {
        " --tested \"<how each criterion is met>\""
    } else {
        ""
    };
    format!(
        "hall propose-ready {} --summary \"<what was done>\" --why \"<why>\" --how \"<how>\"{tested}",
        item.id
    )
}

/// The commands that make sense for an item in its current state.
pub fn next_for(item: &Item) -> Vec<String> {
    let id = item.id;
    // A parallel part merges into its parent instead (ADR 0024).
    let child = merge::child_next(item);
    let mut n: Vec<String> = match item.state {
        _ if child.is_some() => child.unwrap_or_default(),
        State::Backlog => vec![
            format!("hall start {id}"),
            format!("hall plan prioritize {id} now|next|later"),
            format!("hall drop {id} --reason \"<why>\""),
        ],
        State::Development => vec![
            propose_ready_hint(item),
            format!("hall ready {id}"),
            format!("hall drop {id} --reason \"<why>\""),
        ],
        State::AwaitingYou => vec![format!("hall ready {id}"), format!("hall pull-back {id}")],
        State::Checks | State::Review | State::Fixing => {
            vec![format!("hall status {id}"), format!("hall pull-back {id}")]
        }
        State::Escalated => vec![
            format!("hall log {id} --kind verdict"),
            format!("hall retry {id} --reason \"<why>\""),
            format!("hall pull-back {id}"),
            format!("hall drop {id} --reason \"<why>\""),
        ],
        State::Hallmarked => vec![format!("hall status {id}")],
        // A shipped PR that is still open can come back for a rebase or a
        // conflict fix (ADR 0029).
        State::Closed => match &item.pr_url {
            Some(url) if item.parent.is_none() => {
                vec![format!("hall log {id}"), format!("hall adopt --pr {url}")]
            }
            _ => vec![format!("hall log {id}")],
        },
        State::Dropped => vec![format!("hall log {id}")],
    };
    n.push(format!("hall log {id}"));
    n.dedup();
    n
}

/// "12m", "3h 05m", "2d".
pub fn age(since: Timestamp) -> String {
    age_secs(Timestamp::now().duration_since(since).as_secs())
}

/// A duration in seconds, as `age` writes it.
pub fn age_secs(s: i64) -> String {
    match s.max(0) {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h {:02}m", s / 3600, (s % 3600) / 60),
        s => format!("{}d", s / 86_400),
    }
}

/// A lowercase slug for branch names: whole words, at most 40 characters.
pub fn slug(title: &str) -> String {
    let mut s = String::new();
    let words = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase);
    for w in words {
        let extra = if s.is_empty() { w.len() } else { w.len() + 1 };
        if s.len() + extra > 40 {
            if s.is_empty() {
                s = w[..40].to_string();
            }
            break;
        }
        if !s.is_empty() {
            s.push('-');
        }
        s.push_str(&w);
    }
    if s.is_empty() { "work".into() } else { s }
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs() {
        assert_eq!(
            super::slug("Retry failed webhook deliveries!"),
            "retry-failed-webhook-deliveries"
        );
        assert_eq!(super::slug("  Fix: émoji 🎉 bug  "), "fix-moji-bug");
        assert_eq!(
            super::slug("Retry failed webhook deliveries with backoff"),
            "retry-failed-webhook-deliveries-with"
        );
        assert_eq!(super::slug("???"), "work");
        assert!(super::slug(&"long words ".repeat(20)).len() <= 40);
    }
}
