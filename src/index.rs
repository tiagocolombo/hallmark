//! A SQLite index derived from the journal. It is a cache: it catches up by
//! reading each journal from the last indexed byte, and `hall reindex`
//! rebuilds it from nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jiff::tz::{Offset, TimeZone};
use jiff::{SignedDuration, Timestamp, Zoned};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;

use crate::error::Result;
use crate::event::{Body, Event};
use crate::findings::PriorStatus;
use crate::item::{Item, ItemId, State};
use crate::journal::{self, Hall};

const SCHEMA_VERSION: i64 = 4;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS files (path TEXT PRIMARY KEY, offset INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS items (
  id TEXT PRIMARY KEY, num INTEGER NOT NULL, state TEXT NOT NULL, branch TEXT, worktree TEXT,
  updated_at TEXT, state_since TEXT, json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY AUTOINCREMENT, item TEXT, t TEXT NOT NULL, actor TEXT, event TEXT NOT NULL,
  session TEXT, json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_item ON events(item, event);
CREATE TABLE IF NOT EXISTS usage (
  item TEXT, t TEXT NOT NULL, day TEXT NOT NULL, source TEXT, room TEXT, role TEXT, model TEXT,
  input INTEGER, output INTEGER, cache_read INTEGER, cache_write INTEGER, cost_usd REAL,
  requests INTEGER, turns INTEGER, duration_ms INTEGER
);
CREATE TABLE IF NOT EXISTS questions (
  qid TEXT PRIMARY KEY, item TEXT, text TEXT NOT NULL, options TEXT NOT NULL, dflt TEXT,
  wait TEXT, deadline TEXT, asked_at TEXT NOT NULL, asked_by TEXT, session TEXT,
  answer TEXT, answered_at TEXT, answered_by TEXT
);
CREATE TABLE IF NOT EXISTS notifications (
  item TEXT, session TEXT, t TEXT NOT NULL, message TEXT, kind TEXT, engine TEXT, resolved_at TEXT
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS folds (
  id TEXT PRIMARY KEY, offset INTEGER NOT NULL, events INTEGER NOT NULL, complete INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS findings (
  item TEXT NOT NULL, id TEXT NOT NULL, round INTEGER NOT NULL, t TEXT NOT NULL, sha TEXT,
  lens TEXT NOT NULL, severity TEXT NOT NULL, file TEXT, line INTEGER, title TEXT, scenario TEXT,
  fix TEXT, status TEXT NOT NULL, claimed_by TEXT, dispute TEXT, settled_round INTEGER,
  pre_existing INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (item, id)
);
"#;

pub struct Index {
    conn: Connection,
    /// The hallmark dir, for what lives beside the index (the Library).
    root: std::path::PathBuf,
}

/// Something waiting for you, or a notice about what the loop is doing.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InboxEntry {
    /// Escalations: question, escalated, ready, budget, run_failed,
    /// ship_failed, dirty_base, conflict, feedback, checks, ci_failed (after the Delivery
    /// office's fixes), merge_failed, lit, ci_down, base_red, reverted (a merged PR undone on its base), paused
    /// (Claude's limit), daemon_stopped, replan_failed (a plan's answered
    /// stories couldn't be planned again).
    /// Notices: stuck, session_waiting, ci_failed (merged, or being fixed),
    /// learnings.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qid: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub since: Timestamp,
    /// The command that settles it.
    pub answer_with: Vec<String>,
    /// A notice, not an escalation: the loop is handling it, or it is news.
    /// Notices never reach your office (`hall inbox --notices` lists them).
    #[serde(skip)]
    #[schemars(skip)]
    pub notice: bool,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct QuestionRow {
    pub qid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    pub text: String,
    pub options: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<Timestamp>,
    pub asked_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<Timestamp>,
}

impl InboxEntry {
    /// What a dismissal hides: the entry as it is now. When anything about
    /// it changes (a new hold, a new failure, a new message), the key
    /// changes and the entry comes back.
    pub fn key(&self) -> String {
        let who = self
            .qid
            .clone()
            .or_else(|| self.item.map(|i| i.to_string()))
            .or_else(|| self.session.clone())
            .unwrap_or_else(|| "-".into());
        // FNV-1a: stable across builds, unlike the std hasher.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.text.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!(
            "{}:{who}:{}:{h:016x}",
            self.kind,
            self.since.as_millisecond()
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct UsageRow {
    pub key: String,
    pub records: u64,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub tokens: u64,
    pub cost_usd: f64,
}

impl UsageRow {
    /// Tokens weighted by price (cache reads 0.1, cache writes 1.25), what
    /// the token caps count.
    pub fn weighted_tokens(&self) -> u64 {
        (self.input_tokens as f64
            + self.output_tokens as f64
            + self.cache_read_tokens as f64 * 0.1
            + self.cache_write_tokens as f64 * 1.25)
            .round() as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UsageBy {
    Item,
    Room,
    Role,
    Model,
    Day,
    Source,
}

/// A finding as indexed, for history and the terminal app.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FindingRow {
    pub item: ItemId,
    pub id: String,
    pub round: u32,
    pub t: Timestamp,
    pub lens: String,
    pub severity: String,
    pub file: String,
    pub line: u32,
    pub title: String,
    pub scenario: String,
    pub fix: String,
    /// open, fixed, withdrawn
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claimed_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispute: Option<String>,
    /// Not introduced by the change (ADR 0059).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pre_existing: bool,
}

impl Index {
    /// The connection, for modules that keep their own derived tables (the
    /// Library's search index). Such tables must be rebuildable.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Findings, newest first: optionally one item's, one lens's, or only
    /// those raised since `since`.
    pub fn findings(
        &self,
        item: Option<ItemId>,
        lens: Option<&str>,
        since: Option<Timestamp>,
    ) -> Result<Vec<FindingRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT item, id, round, t, lens, severity, file, line, title, scenario, fix, status,
                    claimed_by, dispute, pre_existing
             FROM findings WHERE (?1 IS NULL OR item = ?1) AND (?2 IS NULL OR lens = ?2)
               AND (?3 IS NULL OR t >= ?3)
             ORDER BY t DESC, item, CAST(SUBSTR(id, 2) AS INTEGER)",
        )?;
        let rows = stmt.query_map(
            params![item.map(|i| i.to_string()), lens, since.map(rfc3339)],
            |r| {
                Ok(FindingRow {
                    item: r.get::<_, String>(0)?.parse().unwrap_or(ItemId(0)),
                    id: r.get(1)?,
                    round: r.get(2)?,
                    t: parse_time(&r.get::<_, String>(3)?),
                    lens: r.get(4)?,
                    severity: r.get(5)?,
                    file: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    line: r.get::<_, Option<u32>>(7)?.unwrap_or(0),
                    title: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    scenario: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    fix: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                    status: r.get(11)?,
                    claimed_by: r.get(12)?,
                    dispute: r.get(13)?,
                    pre_existing: r.get::<_, i64>(14)? != 0,
                })
            },
        )?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn open(hall: &Hall) -> Result<Index> {
        let path = hall.index_path();
        let conn = open_conn(&path)?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let conn = if v != SCHEMA_VERSION && v != 0 {
            drop(conn);
            remove_db(&path)?;
            open_conn(&path)?
        } else {
            conn
        };
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
        Ok(Index {
            conn,
            root: hall.root.clone(),
        })
    }

    /// Opens the index and catches up with the journal.
    pub fn synced(hall: &Hall) -> Result<Index> {
        let mut ix = Index::open(hall)?;
        ix.sync(hall)?;
        Ok(ix)
    }

    /// Empties the index and rebuilds it from the journal. Returns false,
    /// leaving the index alone, when a newer hall owns it and `force` is not
    /// set. `force` takes the ownership.
    pub fn rebuild(hall: &Hall, force: bool) -> Result<(Index, bool)> {
        let mut ix = Index::open(hall)?;
        if force {
            ix.conn.execute(
                "DELETE FROM meta WHERE key IN ('item_fields', 'item_fields_at', 'items_stale')",
                [],
            )?;
        } else if ix.owned_by_newer() {
            return Ok((ix, false));
        }
        ix.clear()?;
        ix.sync(hall)?;
        Ok((ix, true))
    }

    fn clear(&mut self) -> Result<()> {
        clear_tables(&self.conn)
    }

    pub fn sync(&mut self, hall: &Hall) -> Result<()> {
        if !hall.exists() {
            return Ok(());
        }
        self.sync_rows(hall)
    }

    /// A newer hall (one whose items have fields this build doesn't know)
    /// synced this index in the last hour. After an hour without it (a
    /// downgrade), this one takes over.
    pub fn owned_by_newer(&self) -> bool {
        owned_by_newer(&self.conn)
    }

    /// The item fields of the newest hall that synced this index, and when
    /// it last did.
    pub fn writer(&self) -> Option<(Vec<String>, Timestamp)> {
        writer(&self.conn)
    }

    /// Records `fields` as this index's item format. Written at most every
    /// five minutes.
    #[doc(hidden)]
    pub fn mark_writer(&self, fields: &[String], now: Timestamp) -> Result<()> {
        mark_writer(&self.conn, fields, now)
    }

    fn sync_rows(&mut self, hall: &Hall) -> Result<()> {
        let files = hall.journal_files()?;
        // The ownership check and the writes share one write lock, so an older
        // build can't pass the check just before a newer one syncs.
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mine = item_fields();
        let owned = owned_by_newer(&tx);
        if !owned {
            // The last writer was older (or unknown), or skipped item rows it
            // couldn't fold: rows it wrote lack fields this build knows, and
            // the offsets are already past those events. Fold them all again.
            let stale = match writer(&tx) {
                Some((fields, _)) => mine.iter().any(|f| !fields.contains(f)),
                None => true,
            } || meta_get(&tx, "items_stale").is_some();
            if stale {
                clear_tables(&tx)?;
            }
        }
        // Items whose journal this sync read, or whose row another writer
        // changed since this build folded it: fold and write them.
        let mut touched: BTreeSet<ItemId> = BTreeSet::new();
        // Items a build folded without reading every line: fold them, and
        // write only a fold that read every line.
        let mut partial: BTreeSet<ItemId> = BTreeSet::new();
        let mut offsets: BTreeMap<ItemId, u64> = BTreeMap::new();
        let mut rebuild = false;
        for (item, path) in &files {
            let key = path.to_string_lossy().to_string();
            let mut offset: u64 = tx
                .query_row("SELECT offset FROM files WHERE path = ?1", [&key], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()?
                .unwrap_or(0) as u64;
            let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if len < offset {
                rebuild = true;
                break;
            }
            let mut read = false;
            if len > offset {
                let text = journal::read_locked(path, offset)?;
                if !text.is_empty() {
                    for e in journal::parse_lines(&text) {
                        index_event(&tx, *item, &e)?;
                    }
                    offset += text.len() as u64;
                    tx.execute(
                        "INSERT INTO files(path, offset) VALUES (?1, ?2)
                         ON CONFLICT(path) DO UPDATE SET offset = excluded.offset",
                        params![key, offset as i64],
                    )?;
                    read = true;
                }
            }
            let Some(id) = item else { continue };
            offsets.insert(*id, offset);
            match if read {
                Fold::Foreign
            } else {
                fold_mark(&tx, *id, offset)?
            } {
                Fold::Current => {}
                Fold::Foreign => {
                    touched.insert(*id);
                }
                Fold::Partial => {
                    partial.insert(*id);
                }
            }
        }
        if rebuild {
            // A journal shrank, which only happens if someone edited it.
            drop(tx);
            self.clear()?;
            return self.sync_rows(hall);
        }
        let mut wrote = false;
        for (id, complete_only) in touched
            .iter()
            .map(|id| (*id, false))
            .chain(partial.iter().map(|id| (*id, true)))
        {
            let Ok((item, complete)) = hall.fold_item(id) else {
                continue;
            };
            if complete_only && !complete {
                continue;
            }
            if owned {
                // A newer hall owns the item format: this one folds items
                // without the fields it doesn't know. Update the rows (so
                // state is never stale) but keep the unknown fields already
                // in each row's JSON (ADR 0032). The owner re-folds
                // everything on its next sync.
                upsert_item_merged(&tx, &item, &mine)?;
            } else {
                upsert_item(&tx, &item)?;
            }
            mark_fold(&tx, &item, offsets[&id], complete)?;
            wrote = true;
        }
        if owned {
            if wrote {
                tx.execute(
                    "INSERT INTO meta(key, value) VALUES ('items_stale', '1')
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    [],
                )?;
            }
        } else {
            tx.execute("DELETE FROM meta WHERE key = 'items_stale'", [])?;
            mark_writer(&tx, &mine, Timestamp::now())?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn items(&self, include_closed: bool) -> Result<Vec<Item>> {
        let mut stmt = self.conn.prepare("SELECT json FROM items ORDER BY num")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            if let Ok(item) = serde_json::from_str::<Item>(&r?)
                && (include_closed || !item.state.is_terminal())
            {
                out.push(item);
            }
        }
        Ok(out)
    }

    /// One item, whatever its state.
    pub fn item(&self, id: ItemId) -> Result<Option<Item>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM items WHERE id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }

    pub fn counts(&self) -> Result<Vec<(String, u64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT state, COUNT(*) FROM items GROUP BY state ORDER BY state")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn question(&self, qid: &str) -> Result<Option<QuestionRow>> {
        let qid = qid.trim().to_ascii_uppercase();
        let qid = if qid.starts_with("Q-") {
            qid
        } else {
            format!("Q-{qid}")
        };
        self.conn
            .query_row(
                "SELECT qid, item, text, options, dflt, wait, deadline, asked_at, session, answer, answered_at
                 FROM questions WHERE qid = ?1",
                [qid],
                question_row,
            )
            .optional()
            .map_err(Into::into)
    }

    /// An unanswered question with the same text for the same item.
    pub fn open_question_like(
        &self,
        item: Option<ItemId>,
        text: &str,
    ) -> Result<Option<QuestionRow>> {
        let item = item.map(|i| i.to_string());
        self.conn
            .query_row(
                "SELECT qid, item, text, options, dflt, wait, deadline, asked_at, session, answer, answered_at
                 FROM questions WHERE item IS ?1 AND text = ?2 AND answer IS NULL",
                params![item, text],
                question_row,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Everything waiting for you, oldest first, without what you
    /// dismissed (`hall inbox --dismiss`, `--clear`). Only escalations: what
    /// the loop gave up on, or what only a person can decide.
    pub fn inbox(&self) -> Result<Vec<InboxEntry>> {
        let dismissed = crate::journal::dismissed(&self.root);
        let mut out = self.inbox_all()?;
        out.retain(|e| !dismissed.contains(&e.key()));
        Ok(out)
    }

    /// Every escalation, dismissed ones included.
    pub fn inbox_all(&self) -> Result<Vec<InboxEntry>> {
        let mut out = self.entries()?;
        out.retain(|e| !e.notice);
        Ok(out)
    }

    /// What the loop is handling on its own, or news: never in your office,
    /// never notified.
    pub fn notices(&self) -> Result<Vec<InboxEntry>> {
        let mut out = self.entries()?;
        out.retain(|e| e.notice);
        Ok(out)
    }

    /// Escalations and notices, oldest first.
    fn entries(&self) -> Result<Vec<InboxEntry>> {
        let mut out = Vec::new();
        // A question about a closed or dropped item waits for nobody.
        let mut stmt = self.conn.prepare(
            "SELECT qid, item, text, options, dflt, wait, deadline, asked_at, session, answer, answered_at
             FROM questions q WHERE answer IS NULL
               AND NOT EXISTS (SELECT 1 FROM items i
                               WHERE i.id = q.item AND i.state IN ('closed', 'dropped'))",
        )?;
        for q in stmt.query_map([], question_row)? {
            let q = q?;
            out.push(InboxEntry {
                kind: "question".into(),
                item: q.item,
                answer_with: vec![format!(
                    "hall answer {} {}",
                    q.qid,
                    q.default
                        .as_deref()
                        .map_or_else(|| "<answer>".into(), crate::commands::new::shell_quote)
                )],
                qid: Some(q.qid),
                text: q.text,
                options: q.options,
                default: q.default,
                session: q.session,
                since: q.asked_at,
                notice: false,
            });
        }
        for (id, reason, since) in crate::plans::gave_up(&self.root) {
            out.push(InboxEntry {
                kind: "replan_failed".into(),
                item: None,
                qid: None,
                text: format!("{id} couldn't be planned again with your answers: {reason}"),
                options: Vec::new(),
                default: None,
                session: None,
                since,
                answer_with: vec![format!("hall plan again {id}")],
                notice: false,
            });
        }
        for item in self.items(false)? {
            let (kind, text, cmds) = match item.state {
                State::AwaitingYou => (
                    "ready",
                    format!(
                        "{} looks done: {}",
                        item.title,
                        item.summary.clone().unwrap_or_else(|| "no summary".into())
                    ),
                    vec![
                        format!("hall ready {}", item.id),
                        format!("hall pull-back {}", item.id),
                    ],
                ),
                State::Escalated => (
                    "escalated",
                    match &item.escalation {
                        Some(d) => format!(
                            "{}: rejected {} times. The reviewer: {}",
                            item.title,
                            item.rejects,
                            d.trim()
                        ),
                        None => format!("{}: rejected {} times", item.title, item.rejects),
                    },
                    vec![
                        format!("hall log {} --kind verdict", item.id),
                        format!("hall retry {} --reason \"<why>\"", item.id),
                        format!("hall pull-back {}", item.id),
                        format!("hall drop {} --reason \"<why>\"", item.id),
                    ],
                ),
                _ => {
                    // Held by the loop (budget, failed runs) or flagged stuck.
                    if let Some(h) = &item.hold {
                        out.push(InboxEntry {
                            kind: h.kind.as_str().into(),
                            item: Some(item.id),
                            qid: None,
                            text: format!("{}: {}", item.title, h.reason),
                            options: vec![],
                            default: None,
                            session: None,
                            since: h.since,
                            answer_with: {
                                let mut a = vec![
                                    format!("hall retry {} --reason \"<why>\"", item.id),
                                    format!("hall log {}", item.id),
                                ];
                                // Not started: nothing to pull back.
                                if item.state == State::Backlog {
                                    a.push(format!("hall start {}", item.id));
                                    a.push(format!("hall drop {} --reason \"<why>\"", item.id));
                                } else {
                                    a.push(format!("hall pull-back {}", item.id));
                                }
                                if let Some(c) = crate::architect::consent_command(&h.reason) {
                                    a.insert(0, c.to_string());
                                }
                                a
                            },
                            notice: false,
                        });
                    } else if let Some(since) = item.stuck_since {
                        out.push(InboxEntry {
                            kind: "stuck".into(),
                            item: Some(item.id),
                            qid: None,
                            text: format!(
                                "{}: no progress in {} since {}",
                                item.title,
                                item.state,
                                item.updated_at.strftime("%H:%M")
                            ),
                            options: vec![],
                            default: None,
                            session: None,
                            since,
                            answer_with: vec![
                                format!("hall status {}", item.id),
                                "hall daemon status".into(),
                            ],
                            // The watchman's flag: news, not a decision.
                            notice: true,
                        });
                    }
                    continue;
                }
            };
            out.push(InboxEntry {
                kind: kind.into(),
                item: Some(item.id),
                qid: None,
                text,
                options: vec![],
                default: None,
                session: None,
                since: item.state_since,
                answer_with: cmds,
                notice: false,
            });
        }
        // One entry per waiting session: its latest unresolved notification,
        // and one for each answer left for you to pass on.
        let mut stmt = self.conn.prepare(
            "SELECT item, session, MAX(t), message, kind, engine FROM notifications
             WHERE resolved_at IS NULL
             GROUP BY session, CASE WHEN kind = ?1 THEN message END",
        )?;
        let rows = stmt.query_map([crate::resume::HANDED_BACK], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })?;
        for row in rows {
            let (item, session, t, message, kind, engine) = row?;
            // Only Claude Code's sessions have a command that opens them.
            let other = engine
                .and_then(|h| serde_json::from_value::<crate::harness::Harness>(h.into()).ok())
                .filter(|h| *h != crate::harness::Harness::Claude);
            let tool = other.unwrap_or(crate::harness::Harness::Claude).label();
            let item = item.and_then(|s| s.parse().ok());
            let qid = (kind.as_deref() == Some(crate::resume::HANDED_BACK))
                .then(|| {
                    message
                        .as_deref()?
                        .split_once(' ')
                        .map(|(q, _)| q.to_string())
                })
                .flatten();
            out.push(InboxEntry {
                kind: "session_waiting".into(),
                item,
                qid,
                text: message.unwrap_or_else(|| format!("A {tool} session is waiting for you")),
                options: vec![],
                default: None,
                answer_with: vec![match &session {
                    Some(s) if other.is_none() => format!("claude --resume {s}"),
                    Some(s) => format!("return to your {tool} session {s}"),
                    None => format!("open the waiting {tool} session"),
                }],
                session,
                since: parse_time(&t),
                // Your own Claude Code session tells you itself; only an
                // answer the loop couldn't deliver to it escalates.
                notice: !matches!(
                    kind.as_deref(),
                    Some(crate::resume::GAVE_UP | crate::resume::HANDED_BACK)
                ),
            });
        }
        // A shipped PR whose CI failed, until a follow-up item takes it on.
        // On an open PR the Delivery office fixes it; it reaches you only
        // when its fixes didn't turn CI green. CI that never ran (billing,
        // runners) is one entry for every PR, since only you can fix it.
        let all = self.items(true)?;
        // A shipped PR the merger held (a failed merge, a `lit` path): it
        // waits for you until you retry it or the PR merges or closes.
        for item in all
            .iter()
            .filter(|i| i.state == State::Closed && i.delivered.is_none())
        {
            let Some(h) = &item.hold else { continue };
            out.push(InboxEntry {
                kind: h.kind.as_str().into(),
                item: Some(item.id),
                qid: None,
                text: format!("{}: {}{}", item.title, h.reason, item.conflict_notice()),
                options: vec![],
                default: None,
                session: None,
                since: h.since,
                answer_with: vec![
                    format!("hall retry {} --reason \"<why>\"", item.id),
                    format!("hall log {}", item.id),
                ],
                notice: false,
            });
        }
        // A merged PR that was reverted (ADR 0061): the loop missed
        // something, and only you can say which layer should have caught
        // it. Dismiss it once you have, or start the follow-up.
        for item in &all {
            let (State::Closed, Some(r), Some(url)) = (item.state, &item.reverted, &item.pr_url)
            else {
                continue;
            };
            if all.iter().any(|f| {
                f.follow_up.as_deref() == Some(url.as_str())
                    && f.state != State::Dropped
                    && f.created_at >= r.at
            }) {
                continue;
            }
            out.push(InboxEntry {
                kind: "reverted".into(),
                item: Some(item.id),
                qid: None,
                text: crate::reverts::inbox_text(item, r),
                options: vec![],
                default: None,
                session: None,
                since: r.at,
                answer_with: vec![
                    format!("hall new --follow-up {url}"),
                    format!("hall log {}", item.id),
                    format!("hall export {}", item.id),
                ],
                notice: false,
            });
        }
        let mut down: Vec<(&Item, &str)> = Vec::new();
        for item in &all {
            let (Some(ci), Some(url)) = (&item.ci, &item.pr_url) else {
                continue;
            };
            let followed = all
                .iter()
                .any(|f| f.follow_up.as_deref() == Some(url.as_str()) && f.state != State::Dropped);
            // A PR closed unmerged has nothing left to fix; one merged with
            // red checks is a failure on the base branch.
            // The delivery watch may see the end before the CI watch does.
            let ended = ci.ended.is_some() || item.delivered.is_some();
            let closed = ci.ended.as_deref() == Some("closed")
                || (ci.ended.is_none() && item.delivered.as_deref() == Some("closed"));
            if ci.passed || followed || closed {
                continue;
            }
            if let Some(why) = &ci.not_started {
                if !ended {
                    down.push((item, why));
                }
                continue;
            }
            // A check that ran for several events (push, pull_request) once.
            let mut failing: Vec<&str> = Vec::new();
            for f in &ci.failing {
                if !failing.contains(&f.as_str()) {
                    failing.push(f);
                }
            }
            let open = !ended && item.state == State::Closed;
            let declined = open.then_some(item.ci_declined.as_deref()).flatten();
            let gave_up =
                open && (item.ci_fixes >= crate::delivery::CI_FIXES || declined.is_some());
            let text = if let Some(why) = declined {
                format!(
                    "{}: CI failed on {url}: {}; the Delivery office won't fix it ({why})",
                    item.title,
                    failing.join(", ")
                )
            } else if gave_up {
                format!(
                    "{}: CI still fails on {url} after {} fixes: {}",
                    item.title,
                    item.ci_fixes,
                    failing.join(", ")
                )
            } else if open {
                format!(
                    "{}: CI failed on {url}: {}; the Delivery office fixes it",
                    item.title,
                    failing.join(", ")
                )
            } else {
                format!("{}: CI failed on {url}: {}", item.title, failing.join(", "))
            };
            out.push(InboxEntry {
                kind: "ci_failed".into(),
                item: Some(item.id),
                qid: None,
                text,
                options: vec![],
                default: None,
                session: None,
                since: ci.t,
                answer_with: if declined.is_some() {
                    vec![
                        format!("hall adopt --pr {url}"),
                        format!("hall new --follow-up {url}"),
                    ]
                } else {
                    vec![format!("hall new --follow-up {url}")]
                },
                notice: !gave_up,
            });
        }
        if let Some(since) = down
            .iter()
            .filter_map(|(i, _)| i.ci.as_ref())
            .map(|c| c.t)
            .min()
        {
            let why = down[0].1;
            let prs: Vec<String> = down
                .iter()
                .filter_map(|(i, _)| i.pr_url.as_deref())
                .map(|u| {
                    u.rsplit('/')
                        .next()
                        .map(|n| format!("#{n}"))
                        .unwrap_or_default()
                })
                .collect();
            out.push(InboxEntry {
                kind: "ci_down".into(),
                item: None,
                qid: None,
                text: format!("CI never ran on {}: {why}", prs.join(", ")),
                options: vec![],
                default: None,
                session: None,
                since,
                answer_with: down
                    .iter()
                    .filter_map(|(i, _)| i.pr_url.as_deref())
                    .map(|u| format!("gh pr checks {u}"))
                    .collect(),
                notice: false,
            });
        }
        // A base whose own CI failed: the merger stopped merging into it
        // (ADR 0051). It leaves once the base is green.
        for (base, red) in crate::merger::red_bases(&self.root) {
            out.push(InboxEntry {
                kind: "base_red".into(),
                item: None,
                qid: None,
                text: format!(
                    "{base} is red at {}: {} failed. The merger stopped merging into {base} \
                     until its CI is green again: fix it, or re-run a flaky check. A PR that \
                     fixes it can't pass the queue: merge it by hand ({})",
                    crate::event::short(&red.sha),
                    red.failing.join(", "),
                    if red.by_hand.is_empty() {
                        "with your own merge command".to_string()
                    } else {
                        red.by_hand.clone()
                    }
                ),
                options: vec![],
                default: None,
                session: None,
                since: red.since,
                answer_with: vec![
                    format!("gh run list --branch {base} --limit 5"),
                    "hall queue".into(),
                ],
                notice: false,
            });
        }
        // Proposed learnings in the local Library (ADR 0027): one entry.
        let (n, since) = crate::library::store::Store::at(&self.root).proposed();
        if n > 0 {
            out.push(InboxEntry {
                kind: "learnings".into(),
                item: None,
                qid: None,
                text: if n == 1 {
                    "1 proposed learning to review".into()
                } else {
                    format!("{n} proposed learnings to review")
                },
                options: vec![],
                default: None,
                session: None,
                since: since.unwrap_or_else(Timestamp::now),
                answer_with: vec!["hall library review".into()],
                // The Library never waits for you (ADR 0027).
                notice: true,
            });
        }
        let now = Timestamp::now();
        if let Some(st) = crate::daemon::state::load()
            && let Some(since) = st.stopped_unexpectedly(now)
        {
            out.push(InboxEntry {
                kind: "daemon_stopped".into(),
                item: None,
                qid: None,
                text: "The Hallmark daemon stopped; the review loop isn't running".into(),
                options: vec![],
                default: None,
                session: None,
                since,
                answer_with: vec!["hall daemon start".into(), "hall daemon status".into()],
                notice: false,
            });
        }
        // A pause (Claude's usage or session limit, the daily budget): the
        // loop resumes by itself, and `hall daemon resume` retries now.
        if let Some(st) = crate::daemon::state::load()
            && let Some(p) = st.pause_at(now)
        {
            let until = p
                .until
                .map(|u| {
                    let u = u.to_zoned(TimeZone::system());
                    // A pause past today (a weekly limit) names its day.
                    let fmt = if u.date() == Zoned::now().date() {
                        "%H:%M"
                    } else {
                        "%a %b %-d %H:%M"
                    };
                    format!(", until {}", u.strftime(fmt))
                })
                .unwrap_or_default();
            // A spent daily cap pauses again at once on resume: the grant
            // (a token cap) or a raised cap is what works (ADR 0028).
            let answer_with = if p.reason.contains(crate::budget::DAILY_SPENT) {
                let first = if p.reason.contains("hall budget --grant") {
                    "hall budget --grant"
                } else {
                    "hall budget"
                };
                vec![first.into(), "hall daemon status".into()]
            } else {
                vec!["hall daemon resume".into(), "hall daemon status".into()]
            };
            out.push(InboxEntry {
                kind: "paused".into(),
                item: None,
                qid: None,
                text: format!("The loop is paused: {}{until}", p.reason),
                options: vec![],
                default: None,
                session: None,
                since: p.since,
                answer_with,
                notice: false,
            });
        }
        // Knowledge items left by ADR 0021 never wait for you: only what
        // blocks development lands here.
        let knowledge: Vec<ItemId> = all
            .iter()
            .filter(|i| crate::library::librarian::is_knowledge(i))
            .map(|i| i.id)
            .collect();
        out.retain(|e| e.item.is_none_or(|id| !knowledge.contains(&id)));
        out.sort_by_key(|e| e.since);
        Ok(out)
    }

    pub fn usage(
        &self,
        by: UsageBy,
        since: Option<Timestamp>,
        item: Option<ItemId>,
    ) -> Result<Vec<UsageRow>> {
        let key = match by {
            UsageBy::Item => "COALESCE(item, '(no item)')",
            UsageBy::Room => "room",
            UsageBy::Role => "role",
            UsageBy::Model => "model",
            UsageBy::Day => "day",
            UsageBy::Source => "source",
        };
        let sql = format!(
            "SELECT {key}, COUNT(*), SUM(requests), SUM(input), SUM(output), SUM(cache_read),
                    SUM(cache_write), SUM(cost_usd)
             FROM usage WHERE (?1 IS NULL OR t >= ?1) AND (?2 IS NULL OR item = ?2)
             GROUP BY 1 ORDER BY SUM(cost_usd) DESC, 1"
        );
        let since = since.map(rfc3339);
        let item = item.map(|i| i.to_string());
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![since, item], |r| {
            let g = |i: usize| r.get::<_, Option<i64>>(i).map(|v| v.unwrap_or(0) as u64);
            let input = g(3)?;
            let output = g(4)?;
            let cr = g(5)?;
            let cw = g(6)?;
            Ok(UsageRow {
                key: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                records: g(1)?,
                requests: g(2)?,
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cr,
                cache_write_tokens: cw,
                tokens: input + output + cr + cw,
                cost_usd: r.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn event_count(&self) -> Result<u64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))?
            as u64)
    }

    pub fn usage_count(&self) -> Result<u64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM usage", [], |r| r.get::<_, i64>(0))? as u64)
    }
}

fn open_conn(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    Ok(conn)
}

fn remove_db(path: &Path) -> Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let p = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn rfc3339(t: Timestamp) -> String {
    t.display_with_offset(Offset::UTC).to_string()
}

fn parse_time(s: &str) -> Timestamp {
    s.parse::<Timestamp>().unwrap_or_default()
}

fn question_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<QuestionRow> {
    let opt_time = |i: usize| -> rusqlite::Result<Option<Timestamp>> {
        Ok(r.get::<_, Option<String>>(i)?.map(|s| parse_time(&s)))
    };
    Ok(QuestionRow {
        qid: r.get(0)?,
        item: r.get::<_, Option<String>>(1)?.and_then(|s| s.parse().ok()),
        text: r.get(2)?,
        options: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        default: r.get(4)?,
        wait: r.get(5)?,
        deadline: opt_time(6)?,
        asked_at: parse_time(&r.get::<_, String>(7)?),
        session: r.get(8)?,
        answer: r.get(9)?,
        answered_at: opt_time(10)?,
    })
}

fn clear_tables(c: &Connection) -> Result<()> {
    c.execute_batch(
        "DELETE FROM files; DELETE FROM items; DELETE FROM events; DELETE FROM usage;
         DELETE FROM questions; DELETE FROM notifications; DELETE FROM findings;
         DELETE FROM folds;",
    )?;
    Ok(())
}

fn meta_get(c: &Connection, k: &str) -> Option<String> {
    c.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| {
        r.get::<_, String>(0)
    })
    .ok()
}

fn writer(c: &Connection) -> Option<(Vec<String>, Timestamp)> {
    let fields = serde_json::from_str(&meta_get(c, "item_fields")?).ok()?;
    let at = meta_get(c, "item_fields_at")?.parse::<Timestamp>().ok()?;
    Some((fields, at))
}

fn owned_by_newer(c: &Connection) -> bool {
    let mine = item_fields();
    writer(c).is_some_and(|(fields, at)| {
        fields.iter().any(|f| !mine.contains(f))
            && Timestamp::now().duration_since(at) < SignedDuration::from_hours(1)
    })
}

fn mark_writer(c: &Connection, fields: &[String], now: Timestamp) -> Result<()> {
    if let Some((known, at)) = writer(c)
        && known == fields
        && at <= now
        && now.duration_since(at) < SignedDuration::from_mins(5)
    {
        return Ok(());
    }
    c.execute(
        "INSERT INTO meta(key, value) VALUES ('item_fields', ?1), ('item_fields_at', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![serde_json::to_string(fields)?, rfc3339(now)],
    )?;
    Ok(())
}

/// How an item's row stands against its journal (ADR 0035).
enum Fold {
    /// This build, or one like it, folded the row from every line up to the
    /// indexed offset.
    Current,
    /// Someone else wrote the row or moved the offset: a hall from before
    /// fold marks, which folds and advances the offset without recording it.
    Foreign,
    /// A build folded it without reading every line.
    Partial,
}

/// Compares an item's row with the mark left by the build that folded it:
/// the journal offset, the event count it wrote, and whether every line
/// parsed. An offset alone can't vouch for a row: an older hall advances it
/// past events it can't parse.
fn fold_mark(tx: &rusqlite::Transaction<'_>, id: ItemId, offset: u64) -> Result<Fold> {
    let mark = tx
        .query_row(
            "SELECT f.offset, f.events, f.complete, json_extract(i.json, '$.events')
             FROM folds f LEFT JOIN items i ON i.id = f.id WHERE f.id = ?1",
            [id.to_string()],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()?;
    Ok(match mark {
        Some((at, events, complete, Some(row))) if at as u64 == offset && events == row => {
            if complete {
                Fold::Current
            } else {
                Fold::Partial
            }
        }
        _ => Fold::Foreign,
    })
}

fn mark_fold(
    tx: &rusqlite::Transaction<'_>,
    item: &Item,
    offset: u64,
    complete: bool,
) -> Result<()> {
    tx.execute(
        "INSERT INTO folds(id, offset, events, complete) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET offset = excluded.offset, events = excluded.events,
           complete = excluded.complete",
        params![item.id.to_string(), offset as i64, item.events, complete],
    )?;
    Ok(())
}

/// Like `upsert_item`, but keeps the fields of the existing row's JSON that
/// this build doesn't know (`mine` lists the ones it does).
fn upsert_item_merged(tx: &rusqlite::Transaction<'_>, item: &Item, mine: &[String]) -> Result<()> {
    let old: Option<serde_json::Value> = tx
        .query_row(
            "SELECT json FROM items WHERE id = ?1",
            [item.id.to_string()],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|s| serde_json::from_str(&s).ok());
    if let Some(serde_json::Value::Object(mut merged)) = old {
        merged.retain(|k, _| !mine.contains(k));
        if let serde_json::Value::Object(new) = serde_json::to_value(item)? {
            merged.extend(new);
        }
        let json = serde_json::Value::Object(merged);
        tx.execute(
            "INSERT INTO items(id, num, state, branch, worktree, updated_at, state_since, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET state = excluded.state, branch = excluded.branch,
               worktree = excluded.worktree, updated_at = excluded.updated_at,
               state_since = excluded.state_since, json = excluded.json",
            params![
                item.id.to_string(),
                item.id.0,
                item.state.as_str(),
                item.branch,
                item.worktree,
                item.updated_at
                    .display_with_offset(jiff::tz::Offset::UTC)
                    .to_string(),
                item.state_since
                    .display_with_offset(jiff::tz::Offset::UTC)
                    .to_string(),
                serde_json::to_string(&json)?,
            ],
        )?;
        return Ok(());
    }
    upsert_item(tx, item)
}

fn upsert_item(tx: &rusqlite::Transaction<'_>, item: &Item) -> Result<()> {
    tx.execute(
        "INSERT INTO items(id, num, state, branch, worktree, updated_at, state_since, json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET state = excluded.state, branch = excluded.branch,
           worktree = excluded.worktree, updated_at = excluded.updated_at,
           state_since = excluded.state_since, json = excluded.json",
        params![
            item.id.to_string(),
            item.id.0,
            item.state.as_str(),
            item.branch,
            item.worktree,
            rfc3339(item.updated_at),
            rfc3339(item.state_since),
            serde_json::to_string(item)?,
        ],
    )?;
    Ok(())
}

fn index_event(tx: &rusqlite::Transaction<'_>, file_item: Option<ItemId>, e: &Event) -> Result<()> {
    let item = e.item.or(file_item).map(|i| i.to_string());
    let t = rfc3339(e.t);
    tx.execute(
        "INSERT INTO events(item, t, actor, event, session, json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            item,
            t,
            e.actor,
            e.body.name(),
            e.session,
            serde_json::to_string(e)?
        ],
    )?;
    match &e.body {
        Body::Usage(u) => {
            tx.execute(
                "INSERT INTO usage(item, t, day, source, room, role, model, input, output, cache_read,
                   cache_write, cost_usd, requests, turns, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    item,
                    t,
                    e.t.strftime("%Y-%m-%d").to_string(),
                    u.source,
                    u.room,
                    u.role,
                    u.model,
                    u.input_tokens as i64,
                    u.output_tokens as i64,
                    u.cache_read_tokens as i64,
                    u.cache_write_tokens as i64,
                    u.cost_usd,
                    u.requests,
                    u.turns,
                    u.duration_ms.map(|d| d as i64),
                ],
            )?;
        }
        Body::Question {
            qid,
            text,
            options,
            default,
            wait,
            deadline,
        } => {
            tx.execute(
                "INSERT OR IGNORE INTO questions(qid, item, text, options, dflt, wait, deadline, asked_at,
                   asked_by, session)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    qid,
                    item,
                    text,
                    serde_json::to_string(options)?,
                    default,
                    wait,
                    deadline.map(rfc3339),
                    t,
                    e.actor,
                    e.session,
                ],
            )?;
        }
        Body::Answer { qid, answer, .. } => {
            tx.execute(
                "UPDATE questions SET answer = ?2, answered_at = ?3, answered_by = ?4
                 WHERE qid = ?1 AND answer IS NULL",
                params![qid, answer, t, e.actor],
            )?;
        }
        Body::QuestionSession { qid, .. } => {
            tx.execute(
                "UPDATE questions SET session = ?2 WHERE qid = ?1",
                params![qid, e.session],
            )?;
        }
        Body::Notification {
            message,
            engine,
            notification_type,
        } => {
            let engine = engine.and_then(|h| serde_json::to_value(h).ok());
            let engine = engine.as_ref().and_then(|v| v.as_str());
            tx.execute(
                "INSERT INTO notifications(item, session, t, message, kind, engine)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![item, e.session, t, message, notification_type, engine],
            )?;
        }
        Body::Verdict {
            sha,
            round,
            findings,
            prior,
            ..
        } => {
            for p in prior {
                let status = match p.status {
                    PriorStatus::Fixed => "fixed",
                    PriorStatus::Open => "open",
                    PriorStatus::Withdrawn => "withdrawn",
                };
                tx.execute(
                    "UPDATE findings SET status = ?3,
                       settled_round = CASE WHEN ?3 = 'open' THEN NULL ELSE ?4 END
                     WHERE item = ?1 AND id = ?2",
                    params![item, p.id, status, round],
                )?;
            }
            for f in findings {
                tx.execute(
                    "INSERT OR IGNORE INTO findings(item, id, round, t, sha, lens, severity, file, line,
                       title, scenario, fix, status, pre_existing)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'open', ?13)",
                    params![
                        item,
                        f.id,
                        f.round,
                        t,
                        sha,
                        f.lens.as_str(),
                        f.severity.as_str(),
                        f.file,
                        f.line,
                        f.title,
                        f.scenario,
                        f.fix,
                        i64::from(f.pre_existing)
                    ],
                )?;
            }
        }
        Body::FixSubmitted {
            sha,
            fixes,
            disputes,
        } => {
            for id in fixes {
                tx.execute(
                    "UPDATE findings SET claimed_by = ?3 WHERE item = ?1 AND id = ?2",
                    params![item, id, sha],
                )?;
            }
            for d in disputes {
                tx.execute(
                    "UPDATE findings SET dispute = ?3 WHERE item = ?1 AND id = ?2",
                    params![item, d.id, d.reason],
                )?;
            }
        }
        // You answered the session: whatever it was waiting for is settled,
        // except handed-back answers, which you dismiss once passed on.
        Body::Prompt { .. } | Body::SessionStarted { .. } if e.session.is_some() => {
            tx.execute(
                "UPDATE notifications SET resolved_at = ?2
                 WHERE session = ?1 AND resolved_at IS NULL AND COALESCE(kind, '') != ?3",
                params![e.session, t, crate::resume::HANDED_BACK],
            )?;
        }
        _ => {}
    }
    Ok(())
}

/// The fields of `Item` this build knows, from its JSON Schema: a newer
/// build that adds one has a field list this one doesn't contain.
pub fn item_fields() -> Vec<String> {
    let schema = schemars::schema_for!(Item);
    let mut out: Vec<String> = schema
        .get("properties")
        .and_then(|p| p.as_object())
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_sqlite_has_fts5() {
        // The Library's built-in search depends on it.
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE VIRTUAL TABLE t USING fts5(body);
             INSERT INTO t(body) VALUES ('retry webhooks with jitter');",
        )
        .unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM t WHERE t MATCH 'webhook*'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(n, 1);
    }
}
