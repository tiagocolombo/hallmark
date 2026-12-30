//! Seeing: `status`, `log`, `inbox`, `usage`, `reindex`.

use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use schemars::JsonSchema;
use serde::Serialize;

use super::{ItemView, age, next_for};
use crate::cli::{LogArgs, UsageArgs};
use crate::error::{ErrorCode, HallError, Result};
use crate::event::Event;
use crate::index::{InboxEntry, Index, UsageBy, UsageRow};
use crate::item::State;
use crate::output::{Render, Response, clip};
use crate::repo::Repo;
use crate::usage::fmt_tokens;

#[derive(Debug, Serialize, JsonSchema)]
pub struct StatusList {
    pub repo: String,
    pub items: Vec<ItemView>,
    /// Entries waiting in your inbox.
    pub inbox: usize,
}

impl Render for StatusList {
    fn render(&self) -> String {
        if self.items.is_empty() {
            return format!("{}: no open items. Inbox: {}.\n", self.repo, self.inbox);
        }
        let backlog = self
            .items
            .iter()
            .filter(|i| i.state == State::Backlog)
            .count();
        let mut s = format!(
            "{} · {} open{} · inbox {}\n\n",
            self.repo,
            self.items.len() - backlog,
            match backlog {
                0 => String::new(),
                n => format!(" · {n} in the backlog"),
            },
            self.inbox
        );
        for st in State::ALL {
            let rows: Vec<&ItemView> = self.items.iter().filter(|i| i.state == st).collect();
            if rows.is_empty() {
                continue;
            }
            s.push_str(&format!("{} ({})\n", st.label().to_uppercase(), rows.len()));
            for i in rows {
                let round = if st == State::Backlog {
                    let waits = match i.waits_for.as_slice() {
                        [] => String::new(),
                        ids => format!(" · waits for {}", super::id_list(ids)),
                    };
                    format!(" · {}{waits}", i.priority.as_deref().unwrap_or("next"))
                } else if i.round > 0 {
                    format!(" r{}", i.round)
                } else {
                    String::new()
                };
                let accepted = match &i.accepted {
                    Some(crate::item::Accepted { note: Some(n), .. }) => {
                        format!(" · accepted: \"{}\"", clip(n, 60))
                    }
                    Some(_) => " · accepted".into(),
                    None => String::new(),
                };
                s.push_str(&format!(
                    "  {} {}{}  {}{accepted}\n",
                    i.id,
                    clip(&i.title, 50),
                    round,
                    age(i.state_since)
                ));
            }
        }
        s
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StatusItem {
    #[serde(flatten)]
    pub item: ItemView,
    /// The original hold, independent of the PR's current mergeability.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<crate::item::Hold>,
    /// GitHub last reported a conflict on this held PR.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pr_conflicts: bool,
    /// Total tokens and cost recorded for this item.
    pub usage: UsageRow,
    /// The last few journal events, newest last.
    pub recent: Vec<Event>,
    /// What it is doing now, and what you can do.
    pub now: crate::now::Now,
}

impl Render for StatusItem {
    fn render(&self) -> String {
        let mut s = self.item.render();
        s.push_str(&format!(
            "  usage     {} tokens · {}\n",
            fmt_tokens(self.usage.tokens),
            crate::usage::fmt_usd(self.usage.cost_usd)
        ));
        s.push_str(&self.now.render());
        if !self.recent.is_empty() {
            s.push_str("\nrecent\n");
            for e in &self.recent {
                s.push_str(&format!(
                    "  {} {:8} {}\n",
                    e.t.strftime("%m-%d %H:%M"),
                    e.actor,
                    e.body.summary()
                ));
            }
        }
        s
    }
}

pub fn status(cwd: &Path, id: Option<&str>, all: bool, open: bool, bare: bool) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    let ix = repo.index()?;
    // In a worktree, `hall status` means this item. The main checkout can be
    // one too (`hall adopt`), so a caller that needs the list says so.
    let target = match id {
        Some(id) => Some(repo.resolve(Some(id))?),
        None if !all && !open => repo.current_item(),
        None => None,
    };
    if let Some(item) = target {
        let usage = ix
            .usage(UsageBy::Item, None, Some(item.id))?
            .into_iter()
            .next()
            .unwrap_or_default();
        let events = repo.hall.read_item(item.id)?;
        let recent = events[events.len().saturating_sub(5)..].to_vec();
        let live = ix.items(false)?;
        let now = crate::now::now(&repo, &item, &live, &events);
        let next: Vec<String> = now.actions.iter().map(|a| a.command.clone()).collect();
        let out = StatusItem {
            item: view(&ix, &item),
            hold: item.hold,
            pr_conflicts: item.pr_conflicts,
            usage,
            recent,
            now,
        };
        return Ok(Response::new(out, next));
    }
    let all_items = ix.items(all)?;
    // The backlog first, in the order it starts.
    let items: Vec<ItemView> = crate::backlog::ordered(&all_items)
        .into_iter()
        .chain(all_items.iter().filter(|i| i.state != State::Backlog))
        .map(|i| view(&ix, i))
        .collect();
    let inbox = ix.inbox()?.len();
    let mut next = vec!["hall new \"<request>\"".to_string(), "hall inbox".into()];
    if bare {
        next.push("hall help".into());
    }
    if let Some(i) = items.first() {
        next.push(format!("hall status {}", i.id));
    }
    Ok(Response::new(
        StatusList {
            repo: repo.name.clone(),
            items,
            inbox,
        },
        next,
    ))
}

/// The item, with what it still waits for when it is in the backlog.
fn view(ix: &Index, item: &crate::item::Item) -> ItemView {
    let mut v = ItemView::from(item);
    if item.state == State::Backlog {
        v.waits_for = crate::backlog::waits_for(ix, item);
    }
    v
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LogOut {
    pub id: String,
    pub events: Vec<Event>,
    /// Events in the journal before filtering.
    pub total: usize,
    /// The event kinds shown, when filtered. A headless run (`HALL_HEADLESS`)
    /// gets `verdict`, `fix_submitted` and `checks` unless it passes
    /// `--kind` (`all` for every event).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

impl Render for LogOut {
    fn render(&self) -> String {
        let mut s = format!(
            "{} · {} of {} events\n",
            self.id,
            self.events.len(),
            self.total
        );
        for e in &self.events {
            s.push_str(&format!(
                "  {} {:8} {}\n",
                e.t.strftime("%m-%d %H:%M:%S"),
                e.actor,
                e.body.summary()
            ));
        }
        s
    }
}

/// What `hall log` shows a headless run by default.
const HEADLESS_KINDS: [&str; 3] = ["verdict", "fix_submitted", "checks"];

pub fn log(cwd: &Path, a: LogArgs) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    let item = repo.resolve(a.id.as_deref())?;
    let all = repo.hall.read_item(item.id)?;
    let mut kinds: Vec<String> = a
        .kind
        .iter()
        .map(|k| match k.trim() {
            "review" | "reviews" => "verdict".to_string(),
            "check" => "checks".to_string(),
            "fix" | "fixes" | "fixed" => "fix_submitted".to_string(),
            k => k.to_string(),
        })
        .collect();
    if kinds.iter().any(|k| k == "all") {
        kinds.clear();
    } else if kinds.is_empty() && std::env::var_os("HALL_HEADLESS").is_some() {
        // A headless run reads the review history, not every prompt and
        // turn summary from development.
        kinds = HEADLESS_KINDS.iter().map(|k| k.to_string()).collect();
    }
    let mut events: Vec<Event> = all
        .iter()
        .filter(|e| kinds.is_empty() || kinds.iter().any(|k| k == e.body.name()))
        .cloned()
        .collect();
    if let Some(n) = a.limit {
        events = events.split_off(events.len().saturating_sub(n));
    }
    let out = LogOut {
        id: item.id.to_string(),
        total: all.len(),
        events,
        kinds,
    };
    Ok(Response::new(out, next_for(&item)))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct InboxOut {
    pub entries: Vec<InboxEntry>,
    /// Notices left out: what the loop is handling on its own, or news
    /// (`hall inbox --notices`). With `--notices`, the entries are notices.
    #[serde(skip_serializing_if = "is_zero")]
    pub notices: usize,
    #[serde(skip)]
    #[schemars(skip)]
    listing_notices: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Render for InboxOut {
    fn render(&self) -> String {
        if self.listing_notices {
            if self.entries.is_empty() {
                return "No notices.\n".into();
            }
            let mut s = format!(
                "{} notice{}: the loop is on it, or it's news\n\n",
                self.entries.len(),
                if self.entries.len() == 1 { "" } else { "s" }
            );
            for e in &self.entries {
                let who = e.item.map(|i| i.to_string()).unwrap_or_default();
                s.push_str(&format!(
                    "  {:15} {:7} {}  {}\n",
                    e.kind,
                    who,
                    clip(&e.text, 60),
                    age(e.since)
                ));
            }
            return s;
        }
        let more = match self.notices {
            0 => String::new(),
            1 => "1 notice: `hall inbox --notices`\n".into(),
            n => format!("{n} notices: `hall inbox --notices`\n"),
        };
        if self.entries.is_empty() {
            return format!("Nothing needs you.\n{more}");
        }
        let mut s = format!("⚑ {} waiting\n\n", self.entries.len());
        for e in &self.entries {
            let who = e.item.map(|i| i.to_string()).unwrap_or_default();
            let opts = if e.options.is_empty() {
                String::new()
            } else {
                let letters: Vec<String> = e
                    .options
                    .iter()
                    .enumerate()
                    .map(|(i, o)| format!("[{}] {o}", (b'a' + i as u8) as char))
                    .collect();
                format!("  {}", letters.join("  "))
            };
            let qid = e
                .qid
                .as_deref()
                .filter(|q| !e.text.starts_with(&format!("{q} ")))
                .map(|q| format!("{q} "))
                .unwrap_or_default();
            // A shipped hold can end with a conflict notice after a long
            // command error. Keep both visible.
            let width = match e.kind.as_str() {
                "merge_failed" | "lit" => usize::MAX,
                _ => 60,
            };
            s.push_str(&format!(
                "  {:15} {:7} {}{}{}  {}\n",
                e.kind,
                who,
                qid,
                clip(&e.text, width),
                opts,
                age(e.since)
            ));
        }
        s
    }
}

pub fn inbox(cwd: &Path, a: crate::cli::InboxArgs) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    let ix = repo.index()?;
    if a.notices {
        let entries = ix.notices()?;
        let next = entries
            .iter()
            .flat_map(|e| e.answer_with.first().cloned())
            .take(5)
            .chain(std::iter::once("hall inbox".to_string()))
            .collect::<Vec<_>>();
        return Ok(Response::new(
            InboxOut {
                entries,
                notices: 0,
                listing_notices: true,
            },
            next,
        ));
    }
    let entries = if a.all { ix.inbox_all()? } else { ix.inbox()? };
    if a.clear {
        return dismiss(&repo, entries);
    }
    if let Some(which) = &a.entry {
        if a.dismiss {
            return match find_entry(&entries, which) {
                Ok(pos) => dismiss(&repo, vec![entries[pos].clone()]),
                Err(e) => {
                    // Repeating a dismissal: the key is already hidden.
                    let all = ix.inbox_all()?;
                    match all.iter().find(|x| x.key() == which.trim()) {
                        Some(x) => dismiss(&repo, vec![x.clone()]),
                        None => Err(e),
                    }
                }
            };
        }
        return inbox_detail(&repo, &ix, entries, which);
    }
    let mut next: Vec<String> = Vec::new();
    if !entries.is_empty() {
        next.push("hall inbox 1".into());
    }
    next.extend(
        entries
            .iter()
            .flat_map(|e| e.answer_with.first().cloned())
            .take(5),
    );
    if !entries.is_empty() {
        next.push("hall inbox --clear".into());
    }
    let notices = ix.notices()?.len();
    if notices > 0 {
        next.push("hall inbox --notices".into());
    }
    Ok(Response::new(
        InboxOut {
            entries,
            notices,
            listing_notices: false,
        },
        next,
    ))
}

/// What `hall inbox --dismiss` and `--clear` did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DismissOut {
    /// The entries hidden by this run. Each comes back when it changes.
    pub dismissed: Vec<InboxEntry>,
    /// Entries still waiting.
    pub remaining: usize,
}

impl Render for DismissOut {
    fn render(&self) -> String {
        let mut s = match self.dismissed.len() {
            0 => "Nothing to dismiss.\n".to_string(),
            1 => "Dismissed 1 entry; it comes back if it changes.\n".to_string(),
            n => format!("Dismissed {n} entries; each comes back if it changes.\n"),
        };
        for e in &self.dismissed {
            let who = e.item.map(|i| format!(" {i}")).unwrap_or_default();
            s.push_str(&format!("  {}{who}  {}\n", e.kind, clip(&e.text, 60)));
        }
        s.push_str(&match self.remaining {
            0 => "Nothing else needs you.\n".to_string(),
            n => format!("{n} still waiting.\n"),
        });
        s
    }
}

/// Hides `entries` until they change. Nothing is answered, retried or
/// dropped, and repeating it changes nothing.
pub fn dismiss(repo: &Repo, entries: Vec<InboxEntry>) -> Result<Response> {
    let done = crate::journal::dismissed(&repo.hall.root);
    let keys: Vec<String> = entries
        .iter()
        .map(|e| e.key())
        .filter(|k| !done.contains(k))
        .collect();
    if !keys.is_empty() {
        repo.hall.append(
            &repo.hall.dismissed_events(),
            &crate::event::Event::new(
                crate::repo::actor(),
                None,
                crate::event::Body::InboxDismissed { keys: keys.clone() },
            ),
        )?;
    }
    let dismissed: Vec<InboxEntry> = entries
        .into_iter()
        .filter(|e| keys.contains(&e.key()))
        .collect();
    let remaining = repo.index()?.inbox()?.len();
    let next = if remaining > 0 {
        vec!["hall inbox".to_string(), "hall inbox --all".into()]
    } else {
        vec!["hall inbox --all".to_string()]
    };
    Ok(Response::new(
        DismissOut {
            dismissed,
            remaining,
        },
        next,
    ))
}

/// The entry `which` names: its number, a question ID or an item ID.
fn find_entry(entries: &[InboxEntry], which: &str) -> Result<usize> {
    let w = which.trim();
    entries
        .iter()
        .position(|e| e.key() == w)
        .or_else(|| {
            w.parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .filter(|n| *n < entries.len())
        })
        .or_else(|| {
            entries
                .iter()
                .position(|e| e.qid.as_deref().is_some_and(|q| q.eq_ignore_ascii_case(w)))
        })
        .or_else(|| {
            let id: crate::item::ItemId = w.parse().ok()?;
            entries.iter().position(|e| e.item == Some(id))
        })
        .ok_or_else(|| {
            HallError::new(
                ErrorCode::ItemNotFound,
                format!("nothing in the inbox matches {w}"),
            )
            .next(["hall inbox"])
        })
}

/// One inbox entry, explained.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InboxDetail {
    /// Its place in `hall inbox` (1 is the oldest).
    pub number: usize,
    #[serde(flatten)]
    pub entry: InboxEntry,
    /// Why it waits for you.
    pub why: String,
    /// What it rests on: the question and options, findings, failing checks.
    pub evidence: Vec<String>,
    /// What you can do, and what each does.
    pub actions: Vec<crate::now::Action>,
    /// The item's state now, when the entry is about an item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<crate::now::Now>,
}

impl Render for InboxDetail {
    fn render(&self) -> String {
        let who = self.entry.item.map(|i| format!(" {i}")).unwrap_or_default();
        let mut s = format!(
            "⚑ {}. {}{who} · waiting {}

{}

{}
",
            self.number,
            self.entry.kind,
            age(self.entry.since),
            self.entry.text,
            self.why
        );
        if !self.evidence.is_empty() {
            s.push('\n');
            for e in &self.evidence {
                s.push_str(&format!("  {e}\n"));
            }
        }
        s.push_str("\nWhat you can do:\n");
        for a in &self.actions {
            s.push_str(&format!("  {:44} {}\n", a.command, a.does));
        }
        s
    }
}

fn inbox_detail(
    repo: &Repo,
    ix: &Index,
    entries: Vec<InboxEntry>,
    which: &str,
) -> Result<Response> {
    let pos = find_entry(&entries, which)?;
    let out = explain(repo, ix, entries[pos].clone(), pos + 1)?;
    let actions = out.actions.clone();
    let next = actions.into_iter().map(|a| a.command).collect();
    Ok(Response::new(out, next))
}

/// One inbox entry explained: why it waits, the evidence, the actions.
/// `number` is its place in `hall inbox`.
pub fn explain(repo: &Repo, ix: &Index, entry: InboxEntry, number: usize) -> Result<InboxDetail> {
    let item = entry.item.and_then(|id| repo.hall.load_item(id).ok());
    let now = match &item {
        Some(i) => {
            let events = repo.hall.read_item(i.id)?;
            Some(crate::now::now(repo, i, &ix.items(false)?, &events))
        }
        None => None,
    };
    let act = |c: &str, d: &str| crate::now::Action {
        command: c.to_string(),
        does: d.to_string(),
    };
    let (why, mut evidence, actions): (String, Vec<String>, Vec<crate::now::Action>) = match entry
        .kind
        .as_str()
    {
        "question" => {
            let qid = entry.qid.clone().unwrap_or_default();
            let q = ix.question(&qid)?;
            let plan = crate::plans::asker(&repo.hall, &qid);
            let delivery = q.as_ref().map(|q| {
                let events = match q.item {
                    Some(id) => repo.hall.read_item(id).unwrap_or_default(),
                    None => repo.hall.read(&repo.hall.repo_events()).unwrap_or_default(),
                };
                let engine = crate::resume::origin(q, &events);
                (engine, crate::resume::delivery(repo, engine, item.as_ref()))
            });
            let then = match (&plan, &delivery) {
                (Some(_), _) => {
                    "its story is planned again once the plan's questions are answered".to_string()
                }
                (None, Some((_, crate::resume::Delivery::Resume)) | None) => {
                    "the asking agent resumes with it".to_string()
                }
                (None, Some((engine, crate::resume::Delivery::Restart(_)))) => {
                    format!("a new {} run starts with it", engine.label())
                }
                (None, Some((engine, crate::resume::Delivery::HandBack))) => {
                    format!(
                        "the answer is left in the inbox for your {} session",
                        engine.label()
                    )
                }
            };
            let mut ev = vec![format!("question: {}", entry.text)];
            let mut acts = Vec::new();
            for (i, o) in entry.options.iter().enumerate() {
                let letter = (b'a' + i as u8) as char;
                ev.push(format!("[{letter}] {o}"));
                acts.push(act(
                    &format!("hall answer {qid} {letter}"),
                    &format!("answer \"{o}\"; {then}"),
                ));
            }
            if acts.is_empty() {
                acts.push(act(
                    &format!("hall answer {qid} \"<answer>\""),
                    &format!("answer in your words; {then}"),
                ));
            }
            if let Some(d) = &entry.default {
                // Only a question with a deadline ever takes its default.
                ev.push(match q.as_ref().and_then(|q| q.deadline) {
                    Some(t) => format!(
                        "default: {d}, used if nobody answers at {}",
                        t.strftime("%H:%M UTC")
                    ),
                    None => format!("default: {d}, recommended; nothing is used until you answer"),
                });
            }
            let why = match (plan, delivery) {
                (Some((id, title)), _) => format!(
                    "The Product Manager asked before writing criteria: {id}'s story \"{title}\" \
                     waits for your answer, and so does what comes after it."
                ),
                (None, Some((_, crate::resume::Delivery::Resume)) | None) => {
                    "An agent asked you this and waits for the answer; its session resumes once you answer."
                        .into()
                }
                (None, Some((engine, crate::resume::Delivery::Restart(_)))) => format!(
                    "A {} session asked you this and waits for the answer; a new {} run starts \
                     with the request and your answer once you answer.",
                    engine.label(),
                    engine.label()
                ),
                (None, Some((engine, crate::resume::Delivery::HandBack))) => format!(
                    "A {} session asked you this and waits for the answer; no run starts \
                     automatically—pass the answer to your {} session once you answer.",
                    engine.label(),
                    engine.label()
                ),
            };
            (why, ev, acts)
        }
        "session_waiting" => (
            "A coding session waits for you: a permission prompt, or a reply.".into(),
            vec![],
            entry
                .answer_with
                .iter()
                .map(|c| {
                    act(
                        c,
                        "you run this yourself in a terminal to open that session; Claude can't",
                    )
                })
                .collect(),
        ),
        "daemon_stopped" => (
            "The daemon should run but has no fresh heartbeat, so nothing moves through the loop."
                .into(),
            vec![],
            vec![
                act("hall daemon start", "start it again"),
                act("hall daemon status", "see what it last did"),
            ],
        ),
        "paused" => (
            "A run hit Claude's usage or session limit, or the daily budget, so the daemon \
             paused its model workers until the reset. Nothing is held against any item: the \
             loop goes on by itself when the pause ends."
                .into(),
            vec![entry.text.clone()],
            {
                let mut acts = Vec::new();
                // A spent daily cap pauses again at once on resume: the
                // grant is the action that works (ADR 0028).
                if entry.text.contains(crate::budget::DAILY_SPENT) {
                    if entry.text.contains("hall budget --grant") {
                        acts.push(act(
                            "hall budget --grant",
                            "let the loop go on today: the daily cap stays as it is",
                        ));
                    } else {
                        acts.push(act(
                            "hall budget",
                            "see the dollar cap; raise `[budget] daily` to go on today",
                        ));
                    }
                } else {
                    acts.push(act(
                        "hall daemon resume",
                        "retry now: lift the pause before its time, once you topped up or the limit reset early",
                    ));
                }
                acts.push(act(
                    "hall daemon status",
                    "see the pause and what the daemon last did",
                ));
                acts
            },
        ),
        "replan_failed" => (
            "Your questions are answered, but planning the held stories again failed twice, so \
             the daemon stopped trying. The answers are kept."
                .into(),
            vec![entry.text.clone()],
            entry
                .answer_with
                .iter()
                .map(|c| act(c, "plan the held stories again now"))
                .collect(),
        ),
        "reverted" => {
            let mut ev = Vec::new();
            if let Some(r) = item.as_ref().and_then(|i| i.reverted.as_ref()) {
                ev.push(format!(
                    "{} landed as {} and was reverted by {} \"{}\"",
                    r.base,
                    crate::event::short(&r.sha),
                    crate::event::short(&r.revert_sha),
                    r.subject
                ));
            } else {
                ev.push(entry.text.clone());
            }
            let mut acts = Vec::new();
            for c in &entry.answer_with {
                let does = if c.starts_with("hall new --follow-up") {
                    "start the follow-up item that fixes what the revert undid; this entry clears"
                } else if c.starts_with("hall log") {
                    "read the item's history, to see which layer should have caught it"
                } else {
                    "export the item's record for the incident review"
                };
                acts.push(act(c, does));
            }
            (
                "The merged PR was reverted on its base: the loop missed something. Which layer \
                 should have caught it: the tests, the review, the gates or the request itself?"
                    .into(),
                ev,
                acts,
            )
        }
        kind => {
            let why = match kind {
                "ready" => {
                    "The agent says the work looks done. It goes to review only when you say so."
                }
                "escalated" => {
                    "The review rejected it too many times; the loop stopped and waits for your decision."
                }
                "budget" => "It reached its budget, so the loop stopped working on it.",
                "run_failed" => {
                    "A model run failed twice in a row, so the loop stopped working on it."
                }
                "ship_failed" => "The ship command failed, so it hasn't been pushed.",
                "dirty_base" => {
                    "It is approved, but the checkout of its base has uncommitted changes. It \
                     merges by itself once you commit or stash them."
                }
                "merge_failed" => {
                    "The merger's merge command failed, so its PR is still open. Read the \
                     merge log in its runs, fix the cause, then `hall retry` to let the merger \
                     try again, or merge it yourself."
                }
                "lit" => {
                    "Its PR is ready to merge, but a person has to: it touches a `[merge] lit` \
                     path, or it waits for people's approvals by risk tier (`one_approval`, \
                     `two_approvals`, or the reviewer's request), which the merger lifts when \
                     they arrive. Merge it yourself, or `hall retry` to let the merger merge \
                     this head (on a tier wait, your retry counts as one approval)."
                }
                "feedback" => {
                    "Its PR has new comments, and the Delivery office's dev run didn't change \
                     anything for them (questions, or it disagrees). Reply on the PR, or address \
                     them in a session and `hall ready`; `hall retry` lets the office try again."
                }
                "conflict" => {
                    "Its branch conflicts with its base, and the Delivery office's headless rebase \
                     couldn't resolve it. Resolve it in a session (rebase in its worktree), then \
                     `hall ready`; or `hall retry` to let the Delivery office try again."
                }
                "stuck" => "Nothing has happened to it for longer than `stuck_after`.",
                "ci_failed" => "The shipped PR's CI failed after the review approved it.",
                "checks" => {
                    "Its checks failed `max_check_failures` times in a row: the fixer's \
                     commits aren't turning the gates green. `hall pull-back` to fix it in a \
                     session, or `hall retry` to give the fixer more rounds."
                }
                _ => "It needs your decision.",
            };
            let acts = match &now {
                Some(n) => n.actions.clone(),
                None => entry
                    .answer_with
                    .iter()
                    .map(|c| act(c, "settle it"))
                    .collect(),
            };
            (why.into(), vec![], acts)
        }
    };
    if let Some(n) = &now {
        evidence.push(format!("now: {}", n.doing));
        evidence.extend(n.detail.iter().cloned());
    }
    // Always last, so the numbered actions above keep their places.
    let mut actions = actions;
    // By ID where one names it, since numbers shift as entries come and go.
    // The entry's own key: an item or question ID can match several entries.
    let target = entry.key();
    actions.push(act(
        &format!("hall inbox {target} --dismiss"),
        "dismiss it: hidden until it changes; nothing is answered or retried",
    ));
    Ok(InboxDetail {
        number,
        entry,
        why,
        evidence,
        actions,
        now,
    })
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UsageOut {
    pub by: UsageBy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    pub rows: Vec<UsageRow>,
    pub total: UsageRow,
    /// With `--item`: its share of what planning cost, which is in no row
    /// and not in `total`. The planners' own rows have no item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planning_usd: Option<f64>,
    /// Costs are API list-price equivalents, not a bill.
    pub cost_basis: String,
}

impl Render for UsageOut {
    fn render(&self) -> String {
        let mut s = format!(
            "{:<22} {:>8} {:>9} {:>9}\n",
            format!("{:?}", self.by).to_lowercase(),
            "runs",
            "tokens",
            "≈ $"
        );
        for r in self.rows.iter().chain(std::iter::once(&self.total)) {
            s.push_str(&format!(
                "{:<22} {:>8} {:>9} {:>9}\n",
                clip(&r.key, 22),
                r.records,
                fmt_tokens(r.tokens),
                crate::usage::fmt_usd(r.cost_usd).trim_start_matches('$')
            ));
        }
        if let Some(usd) = self.planning_usd {
            s.push_str(&format!(
                "\nPlanning it cost {} more, booked to the Front Desk.\n",
                crate::usage::fmt_usd(usd)
            ));
        }
        s.push_str("\nCosts are API list-price equivalents, not a bill.\n");
        s
    }
}

pub fn usage(cwd: &Path, a: UsageArgs) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    let since = match &a.since {
        Some(s) => {
            let secs = crate::config::parse_duration(s).ok_or_else(|| {
                HallError::new(
                    ErrorCode::Usage,
                    format!("--since {s}: use a duration like 7d or 24h"),
                )
            })?;
            Some(Timestamp::now() - SignedDuration::from_secs(secs))
        }
        None => None,
    };
    let item = a.item.as_deref().map(str::parse).transpose()?;
    let planning_usd = match (item, since) {
        (Some(id), None) => repo.hall.load_item(id).ok().and_then(|i| i.planning_usd),
        // Only what was booked in the window, like the rows.
        (Some(id), Some(since)) => repo
            .hall
            .read_item(id)?
            .iter()
            .filter(|e| e.t >= since)
            .filter_map(|e| match e.body {
                crate::event::Body::PlanningCost { cost_usd, .. } => Some(cost_usd),
                _ => None,
            })
            .reduce(|a, b| a + b),
        (None, _) => None,
    };
    let ix = repo.index()?;
    let rows = ix.usage(a.by, since, item)?;
    let mut total = UsageRow {
        key: "total".into(),
        ..Default::default()
    };
    for r in &rows {
        total.records += r.records;
        total.requests += r.requests;
        total.input_tokens += r.input_tokens;
        total.output_tokens += r.output_tokens;
        total.cache_read_tokens += r.cache_read_tokens;
        total.cache_write_tokens += r.cache_write_tokens;
        total.tokens += r.tokens;
        total.cost_usd += r.cost_usd;
    }
    let out = UsageOut {
        by: a.by,
        since,
        rows,
        total,
        planning_usd,
        cost_basis: "list".into(),
    };
    Ok(Response::new(
        out,
        vec![
            "hall usage --by item".into(),
            "hall usage --by model --since 7d".into(),
        ],
    ))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReindexOut {
    pub items: usize,
    pub events: u64,
    pub usage_records: u64,
    pub path: String,
    /// False when a newer hall owns the index and nothing was rebuilt.
    pub rebuilt: bool,
    /// Set when the rebuild was skipped: who owns the index, and since when.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

impl Render for ReindexOut {
    fn render(&self) -> String {
        if let Some(owner) = &self.owner {
            return format!(
                "Did not rebuild the index: {owner}. Run `hall reindex --force` to take it over.\n"
            );
        }
        format!(
            "Rebuilt the index from the journal: {} items, {} events, {} usage records.\n",
            self.items, self.events, self.usage_records
        )
    }
}

pub fn reindex(cwd: &Path, force: bool) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    let (ix, rebuilt) = Index::rebuild(&repo.hall, force)?;
    let path = crate::paths::display(&repo.hall.index_path());
    if !rebuilt {
        let owner = ix
            .writer()
            .map(|(fields, at)| {
                format!(
                    "a newer hall owns the index (item fields: {}; last synced {})",
                    fields.join(", "),
                    at.display_with_offset(jiff::tz::Offset::UTC)
                )
            })
            .unwrap_or_else(|| "a newer hall owns the index".into());
        let out = ReindexOut {
            items: 0,
            events: ix.event_count()?,
            usage_records: ix.usage_count()?,
            path,
            rebuilt: false,
            owner: Some(owner),
        };
        return Ok(Response::new(out, vec!["hall reindex --force".into()]));
    }
    let ids = repo.hall.item_ids()?;
    for id in &ids {
        repo.hall.refresh_item_json(*id)?;
    }
    let out = ReindexOut {
        items: ids.len(),
        events: ix.event_count()?,
        usage_records: ix.usage_count()?,
        path,
        rebuilt: true,
        owner: None,
    };
    Ok(Response::new(out, vec!["hall status --all".into()]))
}
