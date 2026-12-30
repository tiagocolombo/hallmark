//! `.hallmark.toml`: optional, and every key has a default.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, HallError, Result};

pub const FILE_NAME: &str = ".hallmark.toml";

/// `update` as `hall init` wrote it before the review moved to its own
/// comment (ADR 0039). Read as today's default.
const OLD_UPDATE: &str = "git push --force-with-lease={branch}:{pr_head} origin {branch} && gh pr edit {pr} --base {base} && gh pr comment {pr} --body-file {body_file}";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Config {
    /// The branch reviews compare against and the reviewer reads its rules from.
    pub base: String,
    /// Creates an item's worktree. Placeholders: {repo} {id} {branch} {slug} {base}.
    pub worktree: String,
    /// Where the Assay Office keeps its checkouts: the check slots
    /// (`<repo>-assay`, `<repo>-assay-2`, …) and each review's checkout
    /// (`<repo>-review-<id>`). A directory: relative to the main checkout,
    /// absolute, or starting with `~/`; not inside the git directory.
    /// Placeholder: {repo}. The default, "..", puts them next to the main
    /// checkout (ADR 0090).
    pub assay_dir: String,
    /// The item's branch name. Placeholders: {id} {slug}.
    pub branch: String,
    /// Ships a hallmarked commit. Placeholders: {branch} {id} {base}
    /// {title} {body_file} (the PR description the shipper writes: What,
    /// Why, How, Testing, How to revert and Risk) {review_file} (the review, which `review_comment` posts)
    /// {issue}.
    pub ship: String,
    /// Updates the open PR of an item that already has one (an adopted PR,
    /// or a shipped item reopened for a rebase or a conflict fix), instead
    /// of `ship`. Placeholders: those of `ship`, plus {pr} (the PR's URL)
    /// and {pr_head} (the commit the push replaces: the PR's head when the
    /// item took it over or last shipped, or the branch's head on origin when
    /// this item hallmarked that commit, as after an update that pushed and
    /// then failed; ADR 0042).
    pub update: String,
    /// Posts the review on the PR as a comment, after `ship` opens it and
    /// after every `update`: the description keeps only What, Why, How, Testing, How to revert and Risk.
    /// Runs when the PR's URL is known. Placeholders: {pr} (the PR's URL)
    /// {review_file} {branch} {id} {base}. Empty: no comment.
    pub review_comment: String,
    /// The repo's checks, run in order at the frozen commit: a command, or
    /// `{ cmd = "cargo test", timeout = "40m" }` for one with its own time
    /// limit.
    pub gates: Vec<Gate>,
    /// Gates whose results are never cached, such as tests that reach the
    /// network: they run on every check, even on a tree that passed before.
    pub gates_no_cache: Vec<String>,
    /// How long each gate may run before it is killed ("20m").
    /// A gate's own `timeout` overrides it.
    pub gates_timeout: String,
    /// Commands the headless dev runs (the fixer, the Delivery office) may
    /// run besides the gates, as prefixes: a narrower test run, or what
    /// regenerates generated files (snapshots) after a conflict.
    pub dev_commands: Vec<String>,
    /// The fix engine: `claude -p` (the fixer agent), or another command run
    /// in the item's worktree, such as Ralph Orchestrator. Placeholders:
    /// {id} {worktree} {findings_file} (JSON from `hall findings`).
    pub fixer: String,
    /// The Builder (ADR 0084): the daemon develops an item in development
    /// that no session works on, with a headless run. `false`: only your
    /// sessions build.
    pub builder: bool,
    /// Extra arguments for every headless `claude -p` run. Flags that would
    /// loosen a run's permissions or sandbox are refused (ADR 0053).
    pub claude_args: Vec<String>,
    /// What every headless `claude -p` run is confined to (ADR 0053).
    pub sandbox: Sandbox,
    /// Rejected reviews before the item is escalated to you.
    pub max_rejects: u32,
    /// Nits a review may record: the reviewer is told the cap, and Hallmark
    /// keeps only the first this many nits of each verdict (ADR 0058).
    pub max_nits: u32,
    /// The verifier (ADR 0062): a model ("sonnet", "haiku", …) that tries
    /// to refute the reviewer's blocking findings before the fixer sees
    /// them, under the review budget. "off" (the default) skips it.
    pub verify: String,
    /// Executable verifier mode (ADR 0098): when `true` and `verify` is on,
    /// the verifier may run targeted read-only verification commands (the
    /// repo's gates/`dev_commands`, `hall spec check`, `hall verify`) inside
    /// `[sandbox]` to empirically confirm or refute blocking findings. Never
    /// grants file edit tools.
    pub verify_exec: bool,
    /// Optional live-app verification command run by `hall verify` (e.g.
    /// `"./scripts/smoke.sh"` or `"npx playwright test --grep @smoke"`).
    /// Empty: `hall verify` reports `.hallmark/skills/verify/SKILL.md` status.
    pub verify_command: String,
    /// Failed checks in a row before the item is held for you (kind
    /// `checks`), so a fix that never turns the gates green can't loop.
    /// 0: never.
    pub max_check_failures: u32,
    /// `hall propose-ready` sends the item straight to review when nothing
    /// is left to confirm (no open question, a clean worktree, no open
    /// parts). `false`: it always waits for your call.
    pub auto_ready: bool,
    /// The watchman flags items with no event for this long.
    pub stuck_after: String,
    /// The sweeper moves the branch of each item that is over (merged,
    /// closed, dropped) out of `git branch`, to `refs/hallmark/items/<id>`,
    /// so its commits stay (ADR 0091). Only branches Hallmark made, and never
    /// one a worktree has checked out or an open item uses.
    pub sweep_branches: bool,
    /// "all", or a list of lens names.
    pub lenses: Lenses,
    /// Paths whose changes get a second, security-only review pass at
    /// full effort, whose findings join the verdict (ADR 0064). Globs;
    /// empty for none.
    pub security_review: Vec<String>,
    /// Files the repo-rules lens reads.
    pub rules: Vec<String>,
    pub capture: Capture,
    pub budget: Budget,
    /// Multi-provider engines, vendor profiles, API providers, and custom CLIs (ADR 0078).
    pub engines: Engines,
    /// Per-role engine, model, tier, budget, timeout, and fallback overrides (ADR 0078).
    pub roles: Roles,
    /// Custom list-price overrides in USD per million tokens, keyed by model prefix.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prices: BTreeMap<String, PriceOverride>,
    /// How the Front Desk plans a request.
    pub intake: Intake,
    /// The backlog.
    pub plan: Plan,
    /// How many items each phase works on at once, per repo.
    pub parallel: Parallel,
    /// The merger: whether shipped PRs merge without you, and how.
    pub merge: Merge,
    /// Notification channels. Usually set in the user config
    /// (`<user data dir>/hallmark/config.toml`), which this overrides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify: Option<Notify>,
    pub library: Library,
    /// Skill packs by other authors, and the roles that follow them
    /// (`hall extensions`).
    pub extensions: Extensions,
    /// Built-in TLA+ formal specifications and trace conformance (ADR 0097).
    pub specs: Specs,
    /// Locked verification contracts (specs, E2E suites) that agents cannot
    /// silently weaken without human merge approval (ADR 0097).
    pub contracts: Contracts,
}

impl Config {
    /// What a headless dev run may run: the gates, then `dev_commands`.
    pub fn run_commands(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let gates = self.gates.iter().map(Gate::cmd);
        for c in gates.chain(self.dev_commands.iter().map(String::as_str)) {
            let c = c.trim();
            if !c.is_empty() && !out.iter().any(|o| o == c) {
                out.push(c.to_string());
            }
        }
        out
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            base: "main".into(),
            worktree: "git worktree add ../{repo}-{id} -b {branch}".into(),
            assay_dir: "..".into(),
            branch: "hm/{id}-{slug}".into(),
            ship: "git push -u origin {branch} && gh pr create --base {base} --head {branch} --title {title} --body-file {body_file}".into(),
            update: "git push --force-with-lease={branch}:{pr_head} origin {branch} && gh pr edit {pr} --base {base}".into(),
            review_comment: "gh pr comment {pr} --body-file {review_file}".into(),
            gates: Vec::new(),
            gates_no_cache: Vec::new(),
            gates_timeout: "20m".into(),
            dev_commands: Vec::new(),
            fixer: "claude -p".into(),
            builder: false,
            claude_args: Vec::new(),
            sandbox: Sandbox::default(),
            max_rejects: 3,
            max_nits: 3,
            max_check_failures: 3,
            auto_ready: true,
            verify: "off".into(),
            verify_exec: false,
            verify_command: String::new(),
            stuck_after: "30m".into(),
            sweep_branches: false,
            lenses: Lenses::All("all".into()),
            security_review: Vec::new(),
            rules: vec!["CLAUDE.md".into(), "AGENTS.md".into()],
            capture: Capture::default(),
            budget: Budget::default(),
            engines: Engines::default(),
            roles: Roles::default(),
            prices: BTreeMap::new(),
            intake: Intake::default(),
            plan: Plan::default(),
            parallel: Parallel::default(),
            merge: Merge::default(),
            notify: None,
            library: Library::default(),
            extensions: Extensions::default(),
            specs: Specs::default(),
            contracts: Contracts::default(),
        }
    }
}

/// A gate: its command, or a table with the command and its own time limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Gate {
    /// A command, run with `gates_timeout`.
    Cmd(String),
    /// `{ cmd = "cargo test", timeout = "40m" }`.
    Timed(TimedGate),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimedGate {
    /// The command.
    pub cmd: String,
    /// How long it may run ("40m"). Default: `gates_timeout`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
}

impl Gate {
    pub fn cmd(&self) -> &str {
        match self {
            Gate::Cmd(c) => c,
            Gate::Timed(t) => &t.cmd,
        }
    }

    /// The gate's own time limit, as written.
    pub fn timeout(&self) -> Option<&str> {
        match self {
            Gate::Cmd(_) => None,
            Gate::Timed(t) => t.timeout.as_deref(),
        }
    }
}

impl std::fmt::Display for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.cmd())
    }
}

impl From<&str> for Gate {
    fn from(c: &str) -> Self {
        Gate::Cmd(c.into())
    }
}

impl Config {
    /// The gates' commands, in order.
    pub fn gate_commands(&self) -> Vec<String> {
        self.gates.iter().map(|g| g.cmd().to_string()).collect()
    }

    /// How long `gate` may run, in seconds: its own
    /// `timeout`, else `gates_timeout`, else 20 minutes. Never the
    /// reviewer's limit: a slow test suite isn't a slow review.
    pub fn gate_timeout_secs(&self, gate: &Gate) -> u64 {
        gate.timeout()
            .and_then(parse_duration)
            .or_else(|| parse_duration(&self.gates_timeout))
            .unwrap_or(1200)
            .max(0) as u64
    }

    /// The longest any gate may run, in seconds (0: no gates, or none has a
    /// limit). A lease held while the gates run must outlast it.
    pub fn longest_gate_secs(&self) -> u64 {
        self.gates
            .iter()
            .map(|g| self.gate_timeout_secs(g))
            .max()
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Lenses {
    All(String),
    List(Vec<String>),
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// Edits outside an item's worktree are denied with instructions.
    #[default]
    Gate,
    /// Claude Code asks you before such an edit.
    Ask,
    /// Only `/hallmark` starts items.
    Off,
}

impl CaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CaptureMode::Gate => "gate",
            CaptureMode::Ask => "ask",
            CaptureMode::Off => "off",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Capture {
    pub mode: CaptureMode,
    /// Paths that need no item: edits and commits that touch only these are
    /// never gated. Globs relative to the repo root. By default, docs and
    /// Markdown: questions, documents, architecture and requirements aren't
    /// development work, so they don't become items.
    pub free: Vec<String>,
    /// How the push gate treats commands it can't read. `strict`: inside an
    /// item's worktree, it also denies those that may push or write a note
    /// (scripts such as `make push`, unknown git subcommands, `gh` commands
    /// that change GitHub). `parse`: only what it reads as a push.
    pub push_guard: PushGuard,
    /// Commands the strict push guard lets through, as prefixes
    /// (`make release`). A command the gate reads as a push is still gated.
    pub push_allow: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushGuard {
    /// Inside an item's worktree, deny what may push but can't be read too.
    #[default]
    Strict,
    /// Deny only what the gate reads as a push or a note write.
    Parse,
}

impl Default for Capture {
    fn default() -> Self {
        Capture {
            mode: CaptureMode::default(),
            free: vec!["docs/".into(), "*.md".into()],
            push_guard: PushGuard::default(),
            push_allow: Vec::new(),
        }
    }
}

impl Capture {
    /// `push_allow` as word prefixes, for the gate.
    pub fn push_allow_prefixes(&self) -> Vec<Vec<String>> {
        self.push_allow
            .iter()
            .map(|c| crate::gate::words(c))
            .filter(|w| !w.is_empty())
            .collect()
    }

    /// Whether `rel` (a path relative to the repo root, `/`-separated) matches
    /// `free`. Use [`Config::is_free`], which also protects review inputs.
    pub fn matches_free(&self, rel: &str) -> bool {
        crate::assayer::base::globset(&self.free).is_match(rel)
    }
}

impl Config {
    /// Whether `rel` (a path relative to the repo root, `/`-separated) is
    /// inside `[specs] dir`.
    pub fn is_spec_path(&self, rel: &str) -> bool {
        let dir = self
            .specs
            .dir
            .trim()
            .trim_start_matches("./")
            .trim_end_matches('/');
        if dir.is_empty() {
            return false;
        }
        rel == dir || rel.starts_with(&format!("{dir}/"))
    }

    /// Whether `rel` (a path relative to the repo root, `/`-separated) needs
    /// no item. Review inputs, formal specs and locked contracts never do:
    /// changing them steers the reviewer or verification gates, so it is
    /// development work.
    pub fn is_free(&self, rel: &str) -> bool {
        let rel = rel.trim_start_matches("./");
        if rel == FILE_NAME
            || rel.starts_with(".hallmark/")
            || self.is_spec_path(rel)
            || self.contracts.is_locked(rel)
            || self.rules.iter().any(|r| {
                let r = r.split('#').next().unwrap_or(r);
                r.trim_start_matches("./") == rel
            })
        {
            return false;
        }
        self.capture.matches_free(rel)
    }

    /// Paths in `files` that force a person to merge (`[merge] lit`, plus
    /// `[contracts] locked` when `contracts.require_approval == "lit"`).
    pub fn merge_lit_paths(&self, files: &[String]) -> Vec<String> {
        let lit = crate::assayer::base::globset(&self.merge.lit);
        let mut out: Vec<String> = files
            .iter()
            .filter(|f| {
                lit.is_match(f)
                    || (self.contracts.require_approval == ContractApproval::Lit
                        && self.contracts.is_locked(f))
            })
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// People's approvals needed before the merger merges a PR touching
    /// `files`: combines `[merge]` tiers (ADR 0063) with `[contracts] locked`
    /// (ADR 0097). Returns `(required, merge_tiered_paths, locked_paths)`.
    pub fn effective_approvals_needed(&self, files: &[String]) -> (u32, Vec<String>, Vec<String>) {
        let (from_merge, tiered) = self.merge.approvals_needed(files);
        let locked_touched = self.contracts.locked_in(files);
        let from_contracts = if locked_touched.is_empty() {
            0
        } else {
            self.contracts.require_approval.min_approvals()
        };
        (from_merge.max(from_contracts), tiered, locked_touched)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Budget {
    /// Daily cap for the whole review loop, in tokens or dollars ("4M",
    /// "$15"). Default "4M"; "none" for no cap.
    #[serde(deserialize_with = "cap_or_none", serialize_with = "cap_or_none_str")]
    pub daily: Option<String>,
    /// Cap per item, in tokens or dollars ("800k", "$5"). Default "800k";
    /// "none" for no cap.
    #[serde(deserialize_with = "cap_or_none", serialize_with = "cap_or_none_str")]
    pub per_item: Option<String>,
    pub review_model: String,
    pub fix_model: String,
    /// The Product Manager and the Lead that plan a request (ADR 0068), and
    /// the Architect that picks a new project's stack (ADR 0100).
    pub intake_model: String,
    /// Their model on the fast path: nothing else is open, so there is no
    /// board to plan against. A `[budget.intake] model` still wins over it.
    pub intake_fast_model: String,
    pub librarian_model: String,
    /// The Builder's (ADR 0084).
    pub build_model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<RoleBudget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<RoleBudget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intake: Option<RoleBudget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub librarian: Option<RoleBudget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<RoleBudget>,
}

/// `[budget] daily` when the repo doesn't set it.
pub const DEFAULT_DAILY: &str = "4M";
/// `[budget] per_item` when the repo doesn't set it.
pub const DEFAULT_PER_ITEM: &str = "800k";

/// Whether a cap's value turns the cap off.
pub fn is_no_cap(s: &str) -> bool {
    s.trim().eq_ignore_ascii_case("none")
}

/// A cap as written: `"none"` (any case) is no cap.
fn cap_or_none<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    let s: Option<String> = Option::deserialize(d)?;
    Ok(s.filter(|s| !is_no_cap(s)))
}

/// No cap is written `"none"`: a missing key means the default cap.
fn cap_or_none_str<S: serde::Serializer>(
    v: &Option<String>,
    s: S,
) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_str(v.as_deref().unwrap_or("none"))
}

/// The budgeted model roles, and the room each one works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Reviewer,
    Fixer,
    Intake,
    Librarian,
    Builder,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Reviewer => "reviewer",
            Role::Fixer => "fixer",
            Role::Intake => "intake",
            Role::Librarian => "librarian",
            Role::Builder => "builder",
        }
    }

    /// The per-run cap in USD when `max_usd` is unset. A run that needs
    /// more than this is rare; real reviews of sensitive changes at max
    /// effort cost over $5.
    pub fn default_max_usd(self) -> f64 {
        match self {
            Role::Reviewer => 6.0,
            Role::Fixer => 2.0,
            Role::Intake => 0.50,
            Role::Librarian => 0.20,
            Role::Builder => 5.0,
        }
    }

    /// The room usage is booked to.
    pub fn room(self) -> &'static str {
        match self {
            Role::Reviewer => "assay",
            Role::Fixer => "repair",
            Role::Intake => "front",
            Role::Librarian => "library",
            Role::Builder => "build",
        }
    }
}

impl Budget {
    pub fn role(&self, r: Role) -> Option<&RoleBudget> {
        match r {
            Role::Reviewer => self.review.as_ref(),
            Role::Fixer => self.fix.as_ref(),
            Role::Intake => self.intake.as_ref(),
            Role::Librarian => self.librarian.as_ref(),
            Role::Builder => self.build.as_ref(),
        }
    }

    /// `[budget.review] model`, else `review_model`, and so on.
    pub fn model(&self, r: Role) -> String {
        if let Some(m) = self.role(r).and_then(|b| b.model.clone()) {
            return m;
        }
        match r {
            Role::Reviewer => self.review_model.clone(),
            Role::Fixer => self.fix_model.clone(),
            Role::Intake => self.intake_model.clone(),
            Role::Librarian => self.librarian_model.clone(),
            Role::Builder => self.build_model.clone(),
        }
    }

    /// The per-run cap passed as `--max-budget-usd`: `[budget.<role>]
    /// max_usd`, else the role's default; `"none"` means no cap.
    pub fn max_usd(&self, r: Role) -> Option<f64> {
        match self.role(r).and_then(|b| b.max_usd) {
            Some(MaxUsd::Usd(u)) => Some(u),
            Some(MaxUsd::None) => None,
            None => Some(r.default_max_usd()),
        }
    }

    /// The model to use when the role's model is unavailable or overloaded.
    pub fn fallback(&self, r: Role) -> Option<String> {
        self.role(r).and_then(|b| b.fallback.clone())
    }

    pub fn effort(&self, r: Role) -> Option<String> {
        self.role(r).and_then(|b| b.effort.clone())
    }

    /// The per-run time limit in seconds (default 20 minutes; intake 3, the
    /// Builder 60).
    pub fn timeout_secs(&self, r: Role) -> i64 {
        self.role(r)
            .and_then(|b| b.timeout.as_deref())
            .and_then(parse_duration)
            .unwrap_or(match r {
                Role::Intake => 180,
                Role::Builder => 3600,
                _ => 1200,
            })
    }
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            daily: Some(DEFAULT_DAILY.into()),
            per_item: Some(DEFAULT_PER_ITEM.into()),
            review_model: "opus".into(),
            fix_model: "sonnet".into(),
            intake_model: "sonnet".into(),
            intake_fast_model: "haiku".into(),
            librarian_model: "haiku".into(),
            build_model: "sonnet".into(),
            review: None,
            fix: None,
            intake: None,
            librarian: None,
            build: None,
        }
    }
}

/// `[parallel]`: how many items each phase works on at once, per repo
/// (ADR 0026). Checks share build caches and sometimes ports, so each check
/// slot has its own assay worktree; set `checks = 1` when tests can't run
/// side by side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Parallel {
    pub checks: u32,
    pub review: u32,
    pub fix: u32,
    pub ship: u32,
}

impl Default for Parallel {
    fn default() -> Self {
        Parallel {
            checks: 2,
            review: 4,
            fix: 4,
            ship: 2,
        }
    }
}

impl Parallel {
    /// Slots for a daemon worker: the assayer covers checks and review.
    pub fn slots(&self, worker: &str) -> u32 {
        match worker {
            "assayer" => self.checks.max(1) + self.review.max(1),
            "fixer" => self.fix.max(1),
            "shipper" => self.ship.max(1),
            _ => 1,
        }
    }
}

/// Whether the merger merges shipped PRs: the loop's light/dark switch
/// (ADR 0048).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeMode {
    /// A person merges every PR. `hall queue` still shows the order.
    #[default]
    Off,
    /// The merger merges each ready PR, one at a time per base, in order.
    Auto,
}

impl MergeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeMode::Off => "off",
            MergeMode::Auto => "auto",
        }
    }
}

/// When the merger brings a PR up to date before it merges (ADR 0051).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeUpdate {
    /// Whenever the base moved on a file the PR touches: CI tests exactly
    /// what lands, one PR after another on shared files.
    #[default]
    Files,
    /// Only when GitHub says it conflicts: a clean PR with green CI merges
    /// as it is, and the base's own CI catches a bad combination.
    Conflicts,
}

impl MergeUpdate {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeUpdate::Files => "files",
            MergeUpdate::Conflicts => "conflicts",
        }
    }
}

/// What the reviewer's `needs_person` does to an automatic merge (ADR 0072).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NeedsPerson {
    /// The PR waits for one person's approval (ADR 0063).
    #[default]
    Hold,
    /// The request is written on the PR, and the PR merges like any other.
    Note,
}

impl NeedsPerson {
    pub fn as_str(self) -> &'static str {
        match self {
            NeedsPerson::Hold => "hold",
            NeedsPerson::Note => "note",
        }
    }
}

/// `[sandbox]`: what a headless `claude -p` run may reach (ADR 0053). Its
/// commands run in Claude Code's sandbox; its file tools stay in the
/// directories it runs in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Sandbox {
    pub mode: SandboxMode,
    /// Paths a run's commands may write besides its working directory, the
    /// temp dir and the repo's git directory, such as tool caches
    /// ("~/.cargo/registry", "~/.cargo/git"). A cache that is read must
    /// also be in `allow_read`.
    pub allow_write: Vec<String>,
    /// Paths a run's commands may read and run programs from, never write:
    /// toolchains installed under the home directory ("~/.cargo/bin",
    /// "~/.nvm"), and the caches they read ("~/.cargo/registry"). Literal,
    /// `~` or absolute paths; globs don't match. Without them the sandbox
    /// refuses to start such a program (docs/spikes.md, spike 7).
    /// An entry that equals, contains or lies inside a `deny_read` one is
    /// refused.
    pub allow_read: Vec<String>,
    /// Paths a run may never read, with its tools or its commands, in every
    /// mode.
    pub deny_read: Vec<String>,
    /// Hosts a run's commands may reach ("crates.io"). Empty: none.
    pub domains: Vec<String>,
    /// Package managers in the runs that write code download into the item's
    /// own folder, not your shared caches (ADR 0109). A sandboxed Codex can
    /// write neither, so it doesn't use the folder.
    pub private_caches: bool,
    /// Unix sockets a run's commands may connect to, such as the Nix daemon's.
    pub unix_sockets: Vec<String>,
    /// A run's commands may listen on localhost, for tests that start a server.
    pub local_binding: bool,
    /// Environment variables removed from every run, in every mode.
    pub remove_env: Vec<String>,
}

impl Default for Sandbox {
    fn default() -> Self {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect();
        Sandbox {
            mode: SandboxMode::Auto,
            allow_write: Vec::new(),
            // Where version managers and language installers put their
            // programs. `~/.cargo/bin`, not `~/.cargo`, which holds
            // registry tokens. `~/.cargo/registry` and `~/.cargo/git` are
            // the crate caches cargo reads to build. `~/.local/bin` holds
            // mise's own binary, which its shims start. Paths that don't
            // exist are ignored.
            allow_read: s(&[
                "~/.local/share/fnm",
                "~/.local/state/fnm_multishells",
                "~/.nvm",
                "~/.volta",
                "~/.bun",
                "~/.deno/bin",
                "~/.cargo/bin",
                "~/.cargo/registry",
                "~/.cargo/git",
                "~/.rustup",
                "~/.local/bin",
                "~/.local/share/mise",
                "~/.asdf",
                "~/.pyenv",
                "~/.rbenv",
                "~/.sdkman",
                "~/go/bin",
                "~/.nix-profile",
            ]),
            deny_read: s(&[
                "~/.ssh",
                "~/.aws",
                "~/.azure",
                "~/.config/gcloud",
                "~/.config/gh",
                "~/.docker/config.json",
                "~/.gnupg",
                "~/.kube",
                "~/.netrc",
                "~/.npmrc",
                "~/.claude.json",
                "~/.claude/.credentials.json",
            ]),
            domains: Vec::new(),
            private_caches: false,
            unix_sockets: Vec::new(),
            local_binding: true,
            remove_env: s(&[
                "SSH_AUTH_SOCK",
                "GH_TOKEN",
                "GITHUB_TOKEN",
                "GH_ENTERPRISE_TOKEN",
                "GITHUB_ENTERPRISE_TOKEN",
                "AWS_ACCESS_KEY_ID",
                "AWS_SECRET_ACCESS_KEY",
                "AWS_SESSION_TOKEN",
            ]),
        }
    }
}

/// Whether a run's commands go through Claude Code's sandbox (Seatbelt on
/// macOS, bubblewrap on Linux and WSL2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    /// Sandboxed, or the run fails where the sandbox can't start; native
    /// Windows runs without it.
    #[default]
    Auto,
    /// Sandboxed, or the run fails.
    Required,
    /// No sandbox. `deny_read` and `remove_env` still apply.
    Off,
}

/// `claude_args` flags that would loosen a run's permissions or sandbox,
/// or bring in code that runs outside it.
const LOOSENING_ARGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
    "--permission-mode",
    "--permission-prompt-tool",
    "--settings",
    "--setting-sources",
    "--add-dir",
    "--allowedTools",
    "--allowed-tools",
    "--tools",
    "--mcp-config",
    "--plugin-dir",
];

/// The first `claude_args` entry that would loosen a run, if any.
pub fn loosening_arg(args: &[String]) -> Option<&str> {
    args.iter().map(String::as_str).find(|a| {
        LOOSENING_ARGS
            .iter()
            .any(|f| a == f || a.strip_prefix(f).is_some_and(|r| r.starts_with('=')))
    })
}

/// `[merge]`: the merger (ADR 0048).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Merge {
    pub mode: MergeMode,
    /// Merges one PR, run in the main checkout. Placeholders: {pr} (the
    /// PR's URL) {pr_head} (the hallmarked head it must still be at)
    /// {branch} {base} {id} {title}.
    pub command: String,
    /// Wait for the PR's CI to pass before merging. `false`: merge once the
    /// PR is hallmarked, mergeable and up to date, whatever CI says.
    pub require_ci: bool,
    /// When a PR is rebased before it merges: `files` (the base moved on a
    /// file it touches) or `conflicts` (only when GitHub says it conflicts).
    pub update: MergeUpdate,
    /// Paths a person merges: a PR that touches one waits for you (a `lit`
    /// hold). Globs relative to the repo root.
    pub lit: Vec<String>,
    /// Paths that need one person's approval on the PR before the merger
    /// merges it (ADR 0063): an approving review on GitHub by an owner,
    /// member or collaborator, of the PR's current head, or your `hall
    /// retry` on the hold (which counts as one). Globs.
    pub one_approval: Vec<String>,
    /// Paths that need two people's approvals. Globs.
    pub two_approvals: Vec<String>,
    /// What the reviewer's `needs_person` does under `mode = "auto"` (ADR
    /// 0072): `hold` (the PR waits for one person's approval) or `note`
    /// (the request goes in the PR's Risk and the merger's note, and the
    /// PR merges like any other).
    pub needs_person: NeedsPerson,
}

impl Default for Merge {
    fn default() -> Self {
        Merge {
            mode: MergeMode::Off,
            command: "gh pr merge {pr} --squash --match-head-commit {pr_head}".into(),
            require_ci: true,
            update: MergeUpdate::Files,
            lit: Vec::new(),
            one_approval: Vec::new(),
            two_approvals: Vec::new(),
            needs_person: NeedsPerson::Hold,
        }
    }
}

impl Merge {
    /// Whether the reviewer's `needs_person` holds the merge for a person.
    pub fn reviewer_holds(&self) -> bool {
        self.needs_person == NeedsPerson::Hold
    }

    /// How many people must approve a PR that touches `files` (ADR 0063):
    /// the highest tier any file falls under, and the paths that set it.
    /// `lit` paths aren't tiers: they always wait for you.
    pub fn approvals_needed(&self, files: &[String]) -> (u32, Vec<String>) {
        for (n, globs) in [(2, &self.two_approvals), (1, &self.one_approval)] {
            let set = crate::assayer::base::globset(globs);
            let touched: Vec<String> = files.iter().filter(|f| set.is_match(f)).cloned().collect();
            if !touched.is_empty() {
                return (n, touched);
            }
        }
        (0, Vec::new())
    }
}

/// When Hallmark activates TLA+ specification checks and protocol design
/// (ADR 0097).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpecMode {
    /// Automatically activate for stateful/concurrent work and existing specs.
    #[default]
    Auto,
    /// Always run spec checks and audit specs on every change.
    On,
    /// Turn built-in spec checks and protocol spec guidance off.
    Off,
}

impl SpecMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SpecMode::Auto => "auto",
            SpecMode::On => "on",
            SpecMode::Off => "off",
        }
    }
}

/// Which TLA+ model checker `hall spec` runs (ADR 0097).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpecRunner {
    /// Embedded pure-Rust `everystate` engine inside `hall` (zero JVM).
    #[default]
    Builtin,
    /// External `tlx` binary on PATH.
    Tlx,
    /// External `tlc` binary on PATH.
    Tlc,
}

impl SpecRunner {
    pub fn as_str(self) -> &'static str {
        match self {
            SpecRunner::Builtin => "builtin",
            SpecRunner::Tlx => "tlx",
            SpecRunner::Tlc => "tlc",
        }
    }
}

/// `[specs]`: built-in TLA+ formal specifications and trace conformance
/// (ADR 0097).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Specs {
    /// `auto` (default): activate for stateful/concurrent work and any repo
    /// with specs; `on`: always; `off`: disable.
    pub mode: SpecMode,
    /// Directory where `.tla` and `.cfg` files live, relative to repo root.
    pub dir: String,
    /// Model checker backend: `builtin` (embedded `everystate`, zero JVM),
    /// `tlx`, or `tlc`.
    pub runner: SpecRunner,
    /// Globs whose changes always trigger formal-spec review and invariant
    /// coverage auditing.
    pub paths: Vec<String>,
    /// Memory cap passed as `-Xmx` to each isolated model-checker subprocess
    /// (e.g. `"512m"`, `"2g"`).
    pub max_memory: String,
    /// Optional directory containing test-emitted `*.jsonl` execution traces
    /// validated with `hall spec conform`.
    pub traces: String,
    /// Fail `hall spec check` if any TLA+ action has `generated == 0`
    /// (catches dead or unreachable transitions).
    pub check_coverage: bool,
    /// Default `-hidden` budget for automatic JSONL trace conformance during
    /// `hall spec check` and `hall spec conform` (0: every step must appear
    /// in the trace).
    pub conform_hidden: u32,
    /// Default `-stutter` flag for automatic JSONL trace conformance: allow
    /// observations without an action to match an unchanged state.
    pub conform_stutter: bool,
    /// Also run mechanical invariant-to-code/trace traceability checking
    /// (`hall spec audit`) during `hall spec check` (ADR 0098).
    pub check_invariants: bool,
}

impl Default for Specs {
    fn default() -> Self {
        Specs {
            mode: SpecMode::Auto,
            dir: "specs".into(),
            runner: SpecRunner::Builtin,
            paths: Vec::new(),
            max_memory: "512m".into(),
            traces: "specs/traces".into(),
            check_coverage: true,
            conform_hidden: 0,
            conform_stutter: false,
            check_invariants: false,
        }
    }
}

impl Specs {
    /// Paths in `files` matching `[specs] paths`.
    pub fn matched_paths(&self, files: &[String]) -> Vec<String> {
        if self.paths.is_empty() {
            return Vec::new();
        }
        let set = crate::assayer::base::globset(&self.paths);
        files.iter().filter(|f| set.is_match(f)).cloned().collect()
    }
}

/// How the merger gates a PR that modifies a `[contracts] locked` path
/// (ADR 0097).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContractApproval {
    /// Needs one human approval before auto-merging (default).
    #[default]
    OneApproval,
    /// Needs two human approvals before auto-merging.
    TwoApprovals,
    /// Waits for a person to merge (`lit`).
    Lit,
    /// Do not elevate the merge tier for locked contract edits.
    Off,
}

impl ContractApproval {
    pub fn as_str(self) -> &'static str {
        match self {
            ContractApproval::OneApproval => "one_approval",
            ContractApproval::TwoApprovals => "two_approvals",
            ContractApproval::Lit => "lit",
            ContractApproval::Off => "off",
        }
    }

    pub fn min_approvals(self) -> u32 {
        match self {
            ContractApproval::OneApproval => 1,
            ContractApproval::TwoApprovals => 2,
            ContractApproval::Lit | ContractApproval::Off => 0,
        }
    }
}

/// `[contracts]`: locked verification contracts (TLA+ specs, E2E suites)
/// that agents cannot silently weaken (ADR 0097).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Contracts {
    /// Globs of protected verification files (specs, E2E journeys).
    pub locked: Vec<String>,
    /// Merge approval requirement when a PR touches a locked contract path.
    pub require_approval: ContractApproval,
}

impl Default for Contracts {
    fn default() -> Self {
        Contracts {
            locked: vec!["specs/**".into(), "tests/e2e/**".into()],
            require_approval: ContractApproval::OneApproval,
        }
    }
}

impl Contracts {
    /// Whether `rel` matches any `[contracts] locked` glob.
    pub fn is_locked(&self, rel: &str) -> bool {
        if self.locked.is_empty() {
            return false;
        }
        let rel = rel.trim_start_matches("./");
        crate::assayer::base::globset(&self.locked).is_match(rel)
    }

    /// Files in `files` matching `[contracts] locked`.
    pub fn locked_in(&self, files: &[String]) -> Vec<String> {
        if self.locked.is_empty() {
            return Vec::new();
        }
        let set = crate::assayer::base::globset(&self.locked);
        files
            .iter()
            .filter(|f| set.is_match(f.trim_start_matches("./")))
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SplitMode {
    /// The Front Desk splits a request into parallel parts when it can.
    #[default]
    Auto,
    /// Every request is one item.
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Plan {
    /// The most items in development or waiting for you at once before
    /// `hall start` refuses another; 0 for no limit (ADR 0068).
    pub wip: u32,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { wip: 3 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Intake {
    pub split: SplitMode,
    /// At most this many parallel parts.
    pub max_parts: u32,
    /// The Lead folds a request into an open item only while the item's
    /// diff plus the request's estimate stays under this many lines, and
    /// `hall plan` cuts a story estimated over it into slices, at the cost
    /// of one more run (ADR 0068).
    pub max_item_lines: u32,
}

impl Default for Intake {
    fn default() -> Self {
        Intake {
            split: SplitMode::Auto,
            max_parts: 4,
            max_item_lines: 400,
        }
    }
}

/// `[notify]`: where Hallmark tells you something waits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Notify {
    /// Desktop notifications (macOS, Linux, Windows).
    pub desktop: bool,
    /// `ntfy://ntfy.sh/<topic>` (the default phone channel; the topic is
    /// random) or `telegram://<bot-token>@<chat-id>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    /// A Slack incoming-webhook URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slack: Option<String>,
    /// "22:00-07:30": the phone waits; the desktop still shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet_hours: Option<String>,
    /// Repeat an unanswered entry this often.
    pub remind: String,
    /// The local time of the morning digest; empty for none.
    pub digest: String,
    /// Channels per inbox kind: desktop, phone, slack, digest.
    pub route: Route,
}

impl Default for Notify {
    fn default() -> Self {
        Notify {
            desktop: true,
            phone: None,
            slack: None,
            quiet_hours: None,
            remind: "2h".into(),
            digest: "08:30".into(),
            route: Route::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Route {
    pub question: Vec<String>,
    pub escalated: Vec<String>,
    pub stuck: Vec<String>,
    pub ready: Vec<String>,
    pub budget: Vec<String>,
    pub session_waiting: Vec<String>,
    pub learnings: Vec<String>,
}

impl Default for Route {
    fn default() -> Self {
        let v = |c: &[&str]| c.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Route {
            question: v(&["desktop", "phone"]),
            escalated: v(&["desktop", "phone"]),
            stuck: v(&["desktop", "phone"]),
            ready: v(&["desktop"]),
            budget: v(&["desktop"]),
            session_waiting: v(&["desktop"]),
            learnings: v(&["digest"]),
        }
    }
}

impl Route {
    /// The channels for an inbox kind.
    pub fn channels(&self, kind: &str) -> &[String] {
        match kind {
            "question" => &self.question,
            "escalated" => &self.escalated,
            "stuck" | "daemon_stopped" => &self.stuck,
            "ci_failed" | "conflict" | "feedback" | "merge_failed" | "lit" | "checks" => {
                &self.escalated
            }
            "ready" => &self.ready,
            "budget" | "run_failed" | "ship_failed" | "dirty_base" | "held" | "paused" => {
                &self.budget
            }
            "session_waiting" => &self.session_waiting,
            "learnings" => &self.learnings,
            _ => &self.ready,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchBackend {
    /// SQLite FTS5, built in.
    #[default]
    Builtin,
    /// tobi/qmd, when installed: one collection per repo.
    Qmd,
}

/// `[extensions]`: for each extension, the roles that follow its skills
/// (planner, developer, reviewer, fixer). Empty: off. `hall extensions`
/// lists them with their credits and what each role gets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Extensions {
    /// Matt Pocock's skills (https://github.com/mattpocock/skills, MIT):
    /// to-tickets for the planner; tdd, diagnosing-bugs and codebase-design
    /// for the developer; code-review for the reviewer; tdd and
    /// diagnosing-bugs for the fixer.
    pub mattpocock: Vec<crate::extensions::Role>,
}

impl Extensions {
    /// The roles that follow extension `id`.
    pub fn roles(&self, id: &str) -> &[crate::extensions::Role] {
        match id {
            "mattpocock" => &self.mattpocock,
            _ => &[],
        }
    }
}

/// `[library]`: the Library of learnings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Library {
    pub search: SearchBackend,
    /// The qmd collection; defaults to `hallmark-<repo>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// Tokens of learnings sent to each review.
    pub briefing_limit: String,
    /// Kinds that skip your approval: rule, false-positive, map, decision.
    pub auto_accept: Vec<String>,
    /// Unused learnings are retired after this long.
    pub retire_after: String,
    /// Where committed learnings live, relative to the repo root: what
    /// `hall library import` reads from the base branch, and where
    /// `commit = true` writes the accepted ones (ADR 0066).
    pub dir: String,
    /// Keep the Library and the Gazette in the repository too (ADR 0066):
    /// accepted learnings go to `dir` and each finished item's Gazette page
    /// to `gazette_dir`, through a records item that is reviewed, shipped
    /// and merged like any other work.
    pub commit: bool,
    /// Where `commit = true` puts Gazette pages, relative to the repo root.
    pub gazette_dir: String,
}

impl Default for Library {
    fn default() -> Self {
        Library {
            search: SearchBackend::Builtin,
            collection: None,
            briefing_limit: "6k".into(),
            auto_accept: Vec::new(),
            retire_after: "90d".into(),
            dir: ".hallmark/knowledge".into(),
            commit: false,
            gazette_dir: "docs/gazette".into(),
        }
    }
}

/// `<user data dir>/hallmark/config.toml`: settings that belong to you
/// rather than to a repository (your phone's topic, for one).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct UserConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify: Option<Notify>,
    /// Where the programs Hallmark runs live.
    pub tools: Tools,
    /// Where `hall project new` makes projects.
    pub projects: Projects,
}

/// `[projects]`: where new projects go (ADR 0080).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Projects {
    /// The folder `hall project new <name>` creates `<name>` in. Default
    /// `~/hallmark`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

impl Projects {
    /// The projects root, with a leading `~` expanded. A relative path is
    /// taken from the home directory, so it names one folder from anywhere.
    pub fn root_dir(&self) -> PathBuf {
        let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
        match self
            .root
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
        {
            None => home.join("hallmark"),
            Some("~") => home,
            Some(r) => match r.strip_prefix("~/").or_else(|| r.strip_prefix("~\\")) {
                Some(rest) => home.join(rest),
                // `join` keeps an absolute path as it is.
                None => home.join(r),
            },
        }
    }
}

/// `[tools]`: the programs Hallmark runs, for when they aren't on PATH. The
/// daemon's login service starts with a bare PATH, so an absolute path here
/// is the dependable way to point it at them. `HALL_CLAUDE`,
/// `HALL_ANTIGRAVITY`, `HALL_CODEX`, `HALL_GEMINI`, `HALL_OPENCODE`,
/// `HALL_GH`, `HALL_QMD` and `HALL_CARGO` override these.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Tools {
    /// Claude Code (`claude`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude: Option<String>,
    /// Antigravity CLI (`agy`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity: Option<String>,
    /// OpenAI Codex CLI (`codex`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex: Option<String>,
    /// Google Gemini CLI (`gemini`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gemini: Option<String>,
    /// OpenCode CLI (`opencode`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opencode: Option<String>,
    /// The GitHub CLI (`gh`), for issues, PRs and the default ship command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gh: Option<String>,
    /// tobi/qmd, for `[library] search = "qmd"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qmd: Option<String>,
    /// `cargo`, which `hall update` installs with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cargo: Option<String>,
}

/// A program Hallmark runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Antigravity,
    Codex,
    Gemini,
    OpenCode,
    Gh,
    Qmd,
    Cargo,
}

impl Tool {
    pub const ALL: [Tool; 8] = [
        Tool::Claude,
        Tool::Antigravity,
        Tool::Codex,
        Tool::Gemini,
        Tool::OpenCode,
        Tool::Gh,
        Tool::Qmd,
        Tool::Cargo,
    ];

    /// The program's name, and its key under `[tools]`.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Antigravity => "antigravity",
            Tool::Codex => "codex",
            Tool::Gemini => "gemini",
            Tool::OpenCode => "opencode",
            Tool::Gh => "gh",
            Tool::Qmd => "qmd",
            Tool::Cargo => "cargo",
        }
    }

    /// The binary name on PATH when no path is configured.
    pub fn bin_name(self) -> &'static str {
        match self {
            Tool::Antigravity => "agy",
            other => other.name(),
        }
    }

    /// The environment variable that overrides `[tools]`.
    pub fn env(self) -> &'static str {
        match self {
            Tool::Claude => "HALL_CLAUDE",
            Tool::Antigravity => "HALL_ANTIGRAVITY",
            Tool::Codex => "HALL_CODEX",
            Tool::Gemini => "HALL_GEMINI",
            Tool::OpenCode => "HALL_OPENCODE",
            Tool::Gh => "HALL_GH",
            Tool::Qmd => "HALL_QMD",
            Tool::Cargo => "HALL_CARGO",
        }
    }

    /// `HALL_<TOOL>`, else `[tools] <tool>` in the user config.
    pub fn configured(self) -> Option<String> {
        if let Ok(v) = std::env::var(self.env())
            && !v.trim().is_empty()
        {
            return Some(v);
        }
        let t = UserConfig::load().ok()?.tools;
        match self {
            Tool::Claude => t.claude,
            Tool::Antigravity => t.antigravity,
            Tool::Codex => t.codex,
            Tool::Gemini => t.gemini,
            Tool::OpenCode => t.opencode,
            Tool::Gh => t.gh,
            Tool::Qmd => t.qmd,
            Tool::Cargo => t.cargo,
        }
        .filter(|v| !v.trim().is_empty())
    }

    /// The command to run: [`Tool::configured`], else the bare binary name, found
    /// on PATH.
    pub fn command(self) -> String {
        self.configured().unwrap_or_else(|| self.bin_name().into())
    }
}

/// `[engines]`: multi-provider engine settings, vendor profiles, direct API
/// providers, and custom subscription CLI adapters (ADR 0078).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Engines {
    /// Default vendor profile (`claude`, `google`, `openai`). Maps model tiers
    /// (`strong`, `standard`, `fast`) to an engine and model when a role does
    /// not specify one directly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// Cross-provider fallback list (`engine:model` entries), tried in order
    /// when a role's primary model is unavailable or hits a rate limit, or its
    /// engine's CLI can't start or prints unreadable output (a Builder or fixer
    /// then moves on only when its worktree is unchanged), or when its sandbox
    /// refuses a writer's gate (the next engine goes on from the edits).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<String>,
    /// Named direct API providers (Anthropic, OpenAI-compatible, Gemini,
    /// OpenRouter, Ollama, LM Studio, vLLM, xAI, Groq…).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub providers: BTreeMap<String, ApiProvider>,
    /// Named custom subscription CLI adapters (for example Grok Build or
    /// internal wrapper CLIs).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom: BTreeMap<String, CustomEngine>,
}

/// Wire protocol of a direct API provider under `[engines.providers.<name>]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApiKind {
    /// OpenAI Chat Completions API (also covers OpenRouter, Ollama, LM Studio,
    /// vLLM, xAI/Grok, Groq, DeepSeek, Together, Fireworks…).
    #[default]
    OpenaiCompatible,
    /// Anthropic Messages API (`/v1/messages`).
    Anthropic,
    /// Google Gemini `generateContent` API (`/v1beta/models/<model>:generateContent`).
    Gemini,
}

/// A named direct API provider under `[engines.providers.<name>]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ApiProvider {
    /// Wire protocol: `openai_compatible`, `anthropic`, or `gemini`.
    pub kind: ApiKind,
    /// Base URL for API calls (for example `https://openrouter.ai/api/v1` or
    /// `http://127.0.0.1:11434/v1`).
    pub base_url: String,
    /// Environment variable that holds the API key (overrides stored key).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    /// Default model when a role selects this provider without a `:model` suffix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// Extra static HTTP headers (for example `HTTP-Referer` or `X-Title`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// Maximum tool-loop turns for read-only API runs (default 16).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<u32>,
}

/// How a custom CLI engine receives the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CustomPromptMode {
    /// Replace `{prompt}` in `args`, or append it as the final argument.
    #[default]
    Arg,
    /// Write the prompt to the process's stdin.
    Stdin,
}

/// How a custom CLI engine formats its stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CustomOutputMode {
    /// Parse stdout as JSON (or extract a JSON object when a schema is set).
    #[default]
    Json,
    /// Treat stdout as plain text (still extracts fenced JSON for schema runs).
    Text,
}

/// A custom subscription or local CLI engine under `[engines.custom.<name>]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct CustomEngine {
    /// Executable name or path.
    pub command: String,
    /// Arguments. Placeholders: `{prompt}`, `{model}`, `{cwd}`, `{schema_file}`,
    /// `{system_file}`, `{role}`.
    #[serde(default)]
    pub args: Vec<String>,
    /// Whether the prompt goes in `args` or on stdin.
    pub prompt_mode: CustomPromptMode,
    /// Whether stdout is parsed as `json` or `text`.
    pub output_mode: CustomOutputMode,
    /// Whether this CLI provides its own OS sandbox for write roles.
    pub sandbox: bool,
}

/// Model capability tier mapped by a vendor profile (ADR 0078).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelTier {
    Strong,
    Standard,
    Fast,
}

impl ModelTier {
    pub fn as_str(self) -> &'static str {
        match self {
            ModelTier::Strong => "strong",
            ModelTier::Standard => "standard",
            ModelTier::Fast => "fast",
        }
    }
}

/// `[roles]`: per-role engine, model, tier, effort, budget, timeout, and
/// fallback overrides (ADR 0078). Legacy `[budget.<role>]` keys remain aliases.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Roles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<RoleEngine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<RoleEngine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intake: Option<RoleEngine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub librarian: Option<RoleEngine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<RoleEngine>,
}

impl Roles {
    pub fn for_role(&self, role: Role) -> Option<&RoleEngine> {
        match role {
            Role::Reviewer => self.review.as_ref(),
            Role::Fixer => self.fix.as_ref(),
            Role::Intake => self.intake.as_ref(),
            Role::Librarian => self.librarian.as_ref(),
            Role::Builder => self.build.as_ref(),
        }
    }
}

/// Settings for one role under `[roles.<role>]`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RoleEngine {
    /// Engine name: `claude`, `antigravity`, `codex`, `gemini`, `opencode`,
    /// `api`, a `[engines.providers.<name>]` key, or a `[engines.custom.<name>]` key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// Model name, or `engine:model` to override both at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Model tier (`strong`, `standard`, `fast`) resolved through `[engines] vendor`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<ModelTier>,
    /// Reasoning effort (`low`, `medium`, `high`, `max`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Per-run USD cap, or `"none"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<MaxUsd>,
    /// Per-run timeout (for example `"20m"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Role-specific fallback `engine:model` specs tried before `[engines] fallback`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<String>,
}

/// Custom model price override under `[prices.<model-prefix>]` in USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PriceOverride {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
}

impl UserConfig {
    pub fn path() -> PathBuf {
        crate::repo::user_dir().join("config.toml")
    }

    /// The user config, or the defaults when the file is missing.
    pub fn load() -> Result<UserConfig> {
        match std::fs::read_to_string(Self::path()) {
            Ok(t) => Ok(toml::from_str(&t)?),
            Err(_) => Ok(UserConfig::default()),
        }
    }
}

impl Config {
    /// The repo's `[notify]`, else the user's, else the defaults.
    pub fn notify(&self) -> Notify {
        self.notify
            .clone()
            .or_else(|| UserConfig::load().ok().and_then(|u| u.notify))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct RoleBudget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Per run, passed as `--max-budget-usd`. Unset: review 6.00, fix
    /// 2.00, intake 0.50, librarian 0.20; "none": no per-run cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<MaxUsd>,
    /// Per room, per day, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily: Option<String>,
    /// Per run time limit ("20m").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Used when `model` is unavailable (a run that fails fast without
    /// tokens is retried once with it), overloaded (`--fallback-model`) or
    /// rate-limited, when the engine's CLI can't start or its output can't be
    /// read, or when its sandbox refuses a gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
}

/// `max_usd`: a per-run cap in USD, or `"none"` for no cap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaxUsd {
    Usd(f64),
    None,
}

impl Serialize for MaxUsd {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            MaxUsd::Usd(u) => s.serialize_f64(*u),
            MaxUsd::None => s.serialize_str("none"),
        }
    }
}

impl<'de> Deserialize<'de> for MaxUsd {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = MaxUsd;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str(r#"an amount in USD, such as 3.0, or "none""#)
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<MaxUsd, E> {
                Ok(MaxUsd::Usd(v))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<MaxUsd, E> {
                Ok(MaxUsd::Usd(v as f64))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<MaxUsd, E> {
                Ok(MaxUsd::Usd(v as f64))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<MaxUsd, E> {
                if v.trim().eq_ignore_ascii_case("none") {
                    Ok(MaxUsd::None)
                } else {
                    Err(E::invalid_value(serde::de::Unexpected::Str(v), &self))
                }
            }
        }
        d.deserialize_any(V)
    }
}

impl JsonSchema for MaxUsd {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "MaxUsd".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "An amount in USD, or \"none\" for no cap",
            "anyOf": [
                { "type": "number", "minimum": 0 },
                { "const": "none" }
            ]
        })
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config> {
        let mut c: Config = toml::from_str(text)?;
        if let Some(a) = loosening_arg(&c.claude_args) {
            return Err(HallError::new(
                ErrorCode::Usage,
                format!(
                    ".hallmark.toml: claude_args can't include {a}: it would loosen what every headless run is confined to (ADR 0053)"
                ),
            )
            .next(["hall schema config"]));
        }
        check_assay_dir(&c.assay_dir)?;
        // A glob that doesn't build is dropped when matching, which would
        // switch a security pass or contract lock off without a word.
        for (field, globs) in [
            ("security_review", &c.security_review),
            ("specs.paths", &c.specs.paths),
            ("contracts.locked", &c.contracts.locked),
        ] {
            for g in globs {
                let t = g.trim().trim_start_matches("./").trim_start_matches('/');
                if let Err(e) = globset::GlobBuilder::new(t).literal_separator(true).build() {
                    return Err(HallError::new(
                        ErrorCode::Usage,
                        format!(".hallmark.toml: {field} glob `{g}` is invalid: {e}"),
                    )
                    .next(["hall schema config"]));
                }
            }
        }
        // An `allow_read` entry may take precedence over `deny_read` in the
        // sandbox, so the two may never overlap (ADR 0088).
        if let Some((a, d)) = read_overlap(&c.sandbox) {
            return Err(HallError::new(
                ErrorCode::Usage,
                format!(
                    ".hallmark.toml: [sandbox] allow_read `{a}` overlaps deny_read `{d}`: it could open what deny_read closes. List narrower directories in allow_read"
                ),
            )
            .next(["hall schema config"]));
        }
        // `hall init` wrote the old default, which posted the PR body as a
        // comment; the review comment does that job now (ADR 0039).
        if c.update == OLD_UPDATE {
            c.update = Config::default().update;
        }
        Ok(c)
    }

    /// Reads the first `.hallmark.toml` among `dirs`, or the defaults.
    pub fn load(dirs: &[&Path]) -> Result<(Config, Option<PathBuf>)> {
        for d in dirs {
            let p = d.join(FILE_NAME);
            if p.is_file() {
                let text = std::fs::read_to_string(&p)?;
                return Ok((Config::parse(&text)?, Some(p)));
            }
        }
        Ok((Config::default(), None))
    }

    /// The first plain command words of the ship and update commands, used
    /// by the push gate (`dev submit --pr` → `dev submit`). A wrapper in
    /// front (`mise exec -- dev submit`) is left out, as the gate leaves it
    /// out of the commands it reads.
    pub fn ship_prefixes(&self) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = Vec::new();
        for seg in [&self.ship, &self.update]
            .into_iter()
            .flat_map(|c| crate::gate::split_segments(c))
        {
            let words: Vec<String> = crate::gate::unwrapped(&crate::gate::words(&seg))
                .iter()
                .cloned()
                .take_while(|w| !w.starts_with('-') && !w.contains('{'))
                .collect();
            // Commenting on or editing a PR puts no commits on GitHub.
            let no_commits = words.len() >= 3
                && words[0] == "gh"
                && words[1] == "pr"
                && matches!(words[2].as_str(), "comment" | "edit");
            if words.len() >= 2 && !no_commits && !out.contains(&words) {
                out.push(words);
            }
        }
        out
    }
}

/// `assay_dir` names a directory and uses no placeholder but `{repo}`. Where
/// it resolves to is checked when the assayer uses it, against the repo.
fn check_assay_dir(dir: &str) -> Result<()> {
    if dir.trim().is_empty() {
        return Err(HallError::new(
            ErrorCode::Usage,
            ".hallmark.toml: assay_dir is empty: name a directory, or remove the key for the default (\"..\")",
        )
        .next(["hall schema config"]));
    }
    let rest = dir.replace("{repo}", "");
    if let Some(at) = rest.find('{') {
        let tail = &rest[at..];
        let unknown = tail.find('}').map_or(tail, |end| &tail[..=end]);
        return Err(HallError::new(
            ErrorCode::Usage,
            format!(
                ".hallmark.toml: assay_dir can't use {unknown}: its only placeholder is {{repo}}"
            ),
        )
        .next(["hall schema config"]));
    }
    Ok(())
}

/// The first `allow_read` entry that equals, contains or lies inside a
/// `deny_read` one, after expanding `~`. For a `deny_read` pattern with
/// wildcards: an entry that contains the directory the pattern starts in, or
/// that the pattern matches (itself or a parent).
fn read_overlap(s: &Sandbox) -> Option<(&str, &str)> {
    let home = dirs::home_dir();
    let expand = |p: &str| {
        let path = match (&home, p.strip_prefix('~')) {
            (Some(h), Some(rest)) => h.join(rest.trim_start_matches(['/', '\\'])),
            _ => PathBuf::from(p),
        };
        crate::paths::normalize(&path)
    };
    let wild = |p: &str| p.contains(['*', '?', '[', '{']);
    for d in &s.deny_read {
        // `dir/**` is the same as `dir`.
        let d_path = expand(d.trim_end_matches("/**").trim_end_matches("/*"));
        let text = crate::paths::display(&d_path);
        let glob = wild(&text)
            .then(|| {
                globset::GlobBuilder::new(&text)
                    .literal_separator(true)
                    .build()
                    .ok()
            })
            .flatten()
            .map(|g| g.compile_matcher());
        let start: PathBuf = d_path
            .components()
            .take_while(|c| !wild(&c.as_os_str().to_string_lossy()))
            .collect();
        for a in &s.allow_read {
            let a_path = expand(a);
            let inside = match &glob {
                Some(g) => a_path.ancestors().any(|p| g.is_match(p)),
                None => a_path.starts_with(&d_path),
            };
            if inside || start.starts_with(&a_path) {
                return Some((a, d));
            }
        }
    }
    None
}

/// Parses "800k", "4M", "1.5M", "1200" into a token count.
pub fn parse_tokens(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    let (num, mult) = match t.chars().last()? {
        'k' => (&t[..t.len() - 1], 1_000.0),
        'm' => (&t[..t.len() - 1], 1_000_000.0),
        _ => (&t[..], 1.0),
    };
    let n: f64 = num.trim().parse().ok()?;
    (n >= 0.0).then(|| (n * mult).round() as u64)
}

/// Parses "30m", "4h", "2d", "90s", "1w" into seconds.
pub fn parse_duration(s: &str) -> Option<i64> {
    let t = s.trim().to_ascii_lowercase();
    let unit = t.chars().last()?;
    let mult = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86_400,
        'w' => 604_800,
        _ => return None,
    };
    let n: i64 = t[..t.len() - 1].trim().parse().ok()?;
    (n >= 0).then_some(n * mult)
}

/// The `.hallmark.toml` that `hall init` writes.
pub fn render_initial(base: &str, gates: &[String], capture: CaptureMode) -> String {
    let d = Config::default();
    let gates_toml = if gates.is_empty() {
        "gates = []                       # add the commands that must pass before review".into()
    } else {
        let list: Vec<String> = gates
            .iter()
            .map(|g| format!("  {},", toml_str(g)))
            .collect();
        format!("gates = [\n{}\n]", list.join("\n"))
    };
    format!(
        r#"# Hallmark settings for this repository. Every key is optional; the
# values below are the defaults unless `hall init` detected something.
# `hall schema config` describes every key.

base     = {base}
worktree = {worktree}
branch   = {branch}
ship     = {ship}
update   = {update}
review_comment = {review_comment}   # the review goes in a PR comment
{gates_toml}
max_rejects = 3
auto_ready  = true   # done, with nothing left to confirm: straight to review
rules = ["CLAUDE.md", "AGENTS.md"]

[capture]
mode = {capture}   # gate: edits need an item · ask: Claude asks you · off
free = ["docs/", "*.md"]   # questions, docs, designs and plans need no item

[specs]            # built-in zero-JVM TLA+ model checking (`hall spec check`, ADR 0097)
mode           = "auto"      # auto: stateful/concurrent work & existing specs · on · off
dir            = "specs"     # where .tla / .cfg files live
runner         = "builtin"   # embedded Rust everystate engine (no JVM)
check_coverage = true        # fail if any TLA+ action generates 0 states

[contracts]        # verification contracts agents cannot silently weaken
locked           = ["specs/**", "tests/e2e/**"]
require_approval = "one_approval"

[budget]           # runs, 800k per item and 4M a day are capped by default; "none" for no cap
review_model = "opus"
fix_model    = "sonnet"
intake_model = "sonnet"
# daily    = "4M"
# per_item = "800k"
"#,
        base = toml_str(base),
        worktree = toml_str(&d.worktree),
        branch = toml_str(&d.branch),
        ship = toml_str(&d.ship),
        update = toml_str(&d.update),
        review_comment = toml_str(&d.review_comment),
        capture = toml_str(capture.as_str()),
    )
}

/// The user config `hall setup` writes when you have none: the defaults,
/// with the keys people set as comments.
pub fn render_initial_user() -> String {
    r#"# Hallmark settings for you, on every repository: how you are notified and
# where your tools live. Every key is optional. `hall config list --user`
# shows them, `hall config set --user <key> <value>` changes one, and
# `hall setup --interactive` asks about them again.

[notify]
desktop = true   # macOS, Linux and Windows notifications
# phone = "ntfy://ntfy.sh/<topic>"   # `hall notify test` creates a private topic
# quiet_hours = "22:00-07:30"         # the phone waits; the desktop still shows

[tools]   # programs that aren't on the daemon's PATH, as absolute paths
# claude = "/path/to/claude"
# gh = "/path/to/gh"
"#
    .into()
}

fn toml_str(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_projects_root_names_one_folder() {
        let home = dirs::home_dir().unwrap_or_else(std::env::temp_dir);
        let root = |r: Option<&str>| {
            Projects {
                root: r.map(str::to_string),
            }
            .root_dir()
        };
        assert_eq!(root(None), home.join("hallmark"));
        assert_eq!(root(Some("")), home.join("hallmark"));
        assert_eq!(root(Some("~")), home);
        assert_eq!(root(Some("~/code")), home.join("code"));
        assert_eq!(root(Some("code")), home.join("code"));
        let absolute = std::env::temp_dir().join("projects");
        assert_eq!(root(absolute.to_str()), absolute);
    }

    #[test]
    fn empty_file_gives_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn budgets_cap_by_default_and_none_opts_out() {
        // No [budget] at all, or one without caps: 800k an item, 4M a day.
        for text in ["", "[budget]\nfix_model = \"opus\"\n"] {
            let c = Config::parse(text).unwrap();
            assert_eq!(c.budget.per_item.as_deref(), Some("800k"), "{text}");
            assert_eq!(c.budget.daily.as_deref(), Some("4M"), "{text}");
        }
        assert_eq!(Config::default().max_check_failures, 3);
        // "none" (any case) turns a cap off, and survives a round trip.
        let c = Config::parse("[budget]\nper_item = \"none\"\ndaily = \"None\"\n").unwrap();
        assert_eq!(c.budget.per_item, None);
        assert_eq!(c.budget.daily, None);
        let back = toml::to_string(&c).unwrap();
        assert!(back.contains("per_item = \"none\""), "{back}");
        assert_eq!(Config::parse(&back).unwrap().budget, c.budget);
        let c = Config::parse("max_check_failures = 5\n[budget]\nper_item = \"$5\"\n").unwrap();
        assert_eq!(c.budget.per_item.as_deref(), Some("$5"));
        assert_eq!(c.budget.daily.as_deref(), Some("4M"));
        assert_eq!(c.max_check_failures, 5);
    }

    #[test]
    fn typed_sections() {
        let c = Config::parse(
            r#"
[budget]
daily = "4M"
per_item = "800k"
[budget.review]
model = "opus"
effort = "high"
max_usd = 3.0
daily = "2M"
[budget.fix]
timeout = "5m"
[budget.intake]
model = "claude-fable-5-1"
fallback = "claude-opus-5-5"
[notify]
phone = "ntfy://ntfy.sh/hallmark-7f3k2q"
quiet_hours = "22:00-07:30"
[notify.route]
ready = ["desktop", "phone"]
[library]
search = "qmd"
auto_accept = ["map"]
[intake]
split = "off"
"#,
        )
        .unwrap();
        assert_eq!(c.budget.model(Role::Reviewer), "opus");
        assert_eq!(c.budget.model(Role::Fixer), "sonnet");
        assert_eq!(c.budget.max_usd(Role::Reviewer), Some(3.0));
        assert_eq!(c.budget.timeout_secs(Role::Fixer), 300);
        assert_eq!(c.budget.timeout_secs(Role::Reviewer), 1200);
        assert_eq!(c.budget.model(Role::Intake), "claude-fable-5-1");
        assert_eq!(
            c.budget.fallback(Role::Intake).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(c.budget.fallback(Role::Fixer), None);
        let n = c.notify();
        assert!(n.desktop);
        assert_eq!(n.route.channels("ready"), ["desktop", "phone"]);
        assert_eq!(n.route.channels("question"), ["desktop", "phone"]);
        assert_eq!(n.route.channels("checks"), ["desktop", "phone"]);
        // By default a checks hold takes the escalated route; `ready` is
        // the desktop only.
        let d = Route::default();
        assert_eq!(d.channels("ready"), ["desktop"]);
        assert_eq!(d.channels("checks"), d.channels("escalated"));
        assert_eq!(d.channels("checks"), ["desktop", "phone"]);
        // A pause takes the budget route, whatever it is set to.
        let custom = Route {
            budget: vec!["phone".into()],
            ..Route::default()
        };
        assert_eq!(custom.channels("paused"), ["phone"]);
        assert_eq!(custom.channels("paused"), custom.channels("budget"));
        assert_ne!(custom.channels("paused"), custom.channels("ready"));
        assert_eq!(custom.channels("dirty_base"), custom.channels("budget"));
        assert_ne!(custom.channels("dirty_base"), custom.channels("ready"));
        assert_eq!(c.library.search, SearchBackend::Qmd);
        assert_eq!(c.library.briefing_limit, "6k");
        assert_eq!(c.intake.split, SplitMode::Off);
    }

    #[test]
    fn per_run_caps_have_defaults_by_role() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.budget.max_usd(Role::Reviewer), Some(6.0));
        assert_eq!(c.budget.max_usd(Role::Fixer), Some(2.0));
        assert_eq!(c.budget.max_usd(Role::Intake), Some(0.50));
        assert_eq!(c.budget.max_usd(Role::Librarian), Some(0.20));
        // A table without max_usd keeps the default; "none" opts out.
        let c = Config::parse(
            r#"
[budget.review]
max_usd = "none"
[budget.fix]
max_usd = 5
[budget.intake]
effort = "low"
[budget.librarian]
max_usd = 0.5
"#,
        )
        .unwrap();
        assert_eq!(c.budget.max_usd(Role::Reviewer), None);
        assert_eq!(c.budget.max_usd(Role::Fixer), Some(5.0));
        assert_eq!(c.budget.max_usd(Role::Intake), Some(0.50));
        assert_eq!(c.budget.max_usd(Role::Librarian), Some(0.5));
        // "none" round-trips as written.
        let back = toml::to_string(&c.budget).unwrap();
        assert!(back.contains(r#"max_usd = "none""#), "{back}");
        assert!(Config::parse("[budget.review]\nmax_usd = \"lots\"\n").is_err());
    }

    #[test]
    fn a_security_review_glob_that_does_not_parse_is_refused() {
        let e = Config::parse("security_review = [\"src/{admin/**\"]\n").unwrap_err();
        assert_eq!(e.code, ErrorCode::Usage);
        assert!(e.message.contains("security_review"), "{}", e.message);
        assert!(Config::parse("security_review = [\"src/admin/**\"]\n").is_ok());
    }

    #[test]
    fn assay_dir_defaults_to_next_to_the_main_checkout() {
        assert_eq!(Config::default().assay_dir, "..");
        assert_eq!(Config::parse("").unwrap().assay_dir, "..");
        let c = Config::parse("assay_dir = \"../.worktrees/{repo}\"\n").unwrap();
        assert_eq!(c.assay_dir, "../.worktrees/{repo}");
    }

    #[test]
    fn an_empty_assay_dir_is_refused() {
        for v in ["\"\"", "\"   \""] {
            let e = Config::parse(&format!("assay_dir = {v}\n")).unwrap_err();
            assert_eq!(e.code, ErrorCode::Usage);
            assert!(e.message.contains("assay_dir is empty"), "{}", e.message);
            assert_eq!(e.next, vec!["hall schema config".to_string()]);
        }
    }

    #[test]
    fn an_assay_dir_placeholder_other_than_repo_is_refused() {
        for (v, named) in [
            ("../{id}", "{id}"),
            ("../.worktrees/{repo}/{slot}", "{slot}"),
            ("../{repo", "{repo"),
        ] {
            let e = Config::parse(&format!("assay_dir = \"{v}\"\n")).unwrap_err();
            assert_eq!(e.code, ErrorCode::Usage, "{v}");
            assert!(e.message.contains("assay_dir"), "{}", e.message);
            assert!(e.message.contains(named), "{v}: {}", e.message);
        }
    }

    #[test]
    fn overrides_merge_with_defaults() {
        let c = Config::parse(
            r#"
worktree = "dev wt new {branch}"
ship     = "dev submit --pr"
gates    = ["dev test", "dev run build"]
[capture]
mode = "ask"
"#,
        )
        .unwrap();
        assert_eq!(c.worktree, "dev wt new {branch}");
        assert_eq!(c.gates.len(), 2);
        assert_eq!(c.capture.mode, CaptureMode::Ask);
        assert_eq!(c.max_rejects, 3);
        assert_eq!(c.base, "main");
    }

    #[test]
    fn gates_have_their_own_timeout() {
        // Not the reviewer's: `[budget.review] timeout` doesn't reach them.
        let c = Config::parse(
            r#"
gates = ["cargo clippy", { cmd = "cargo test", timeout = "40m" }, { cmd = "make" }]
[budget.review]
timeout = "5m"
"#,
        )
        .unwrap();
        let cmds: Vec<&str> = c.gates.iter().map(Gate::cmd).collect();
        assert_eq!(cmds, ["cargo clippy", "cargo test", "make"]);
        let secs: Vec<u64> = c.gates.iter().map(|g| c.gate_timeout_secs(g)).collect();
        assert_eq!(secs, [1200, 2400, 1200]);
        // Leases held while the gates run last as long as the slowest one.
        assert_eq!(c.longest_gate_secs(), 2400);
        assert_eq!(Config::default().longest_gate_secs(), 0);
        let c = Config::parse("gates_timeout = \"90s\"\ngates = [\"make\"]\n").unwrap();
        assert_eq!(c.gate_timeout_secs(&c.gates[0]), 90);
        // A table needs its command, and nothing it doesn't know.
        assert!(Config::parse("gates = [{ timeout = \"1m\" }]").is_err());
        assert!(Config::parse("gates = [{ cmd = \"make\", timout = \"1m\" }]").is_err());
    }

    #[test]
    fn initial_file_round_trips() {
        let text = render_initial(
            "trunk",
            &["cargo test".into(), "make \"lint\"".into()],
            CaptureMode::Gate,
        );
        let c = Config::parse(&text).unwrap();
        assert_eq!(c.base, "trunk");
        assert_eq!(c.gates, vec!["cargo test".into(), "make \"lint\"".into()]);
        assert_eq!(c.worktree, Config::default().worktree);
        assert_eq!(c.review_comment, Config::default().review_comment);
    }

    #[test]
    fn the_update_init_used_to_write_reads_as_todays() {
        // It posted the PR body as a comment; the review comment does now.
        let c = Config::parse(&format!("update = {}\n", toml_str(OLD_UPDATE))).unwrap();
        assert_eq!(c.update, Config::default().update);
        assert!(!c.update.contains("gh pr comment"), "{}", c.update);
        assert_eq!(
            c.review_comment,
            "gh pr comment {pr} --body-file {review_file}"
        );
        // A changed one is kept as written.
        let own = format!("{OLD_UPDATE} && notify-team");
        let c = Config::parse(&format!("update = {}\n", toml_str(&own))).unwrap();
        assert_eq!(c.update, own);
    }

    #[test]
    fn ship_prefixes() {
        let d = Config::default();
        // `update` is gated like `ship` where it moves commits; commenting on
        // or editing a PR pushes nothing.
        assert_eq!(
            d.ship_prefixes(),
            vec![vec!["git", "push"], vec!["gh", "pr", "create"]]
        );
        let c = Config {
            ship: "dev submit --pr".into(),
            update: "dev submit --update".into(),
            ..Config::default()
        };
        assert_eq!(c.ship_prefixes(), vec![vec!["dev", "submit"]]);
        // A wrapper that provides the toolchain is not the ship command.
        let c = Config {
            ship: "mise exec -- ./pre-ship.sh && mise x -- git push -u origin {branch} \
                   && devbox run -- gh pr create --base {base}"
                .into(),
            update: "nix develop --command dev submit --update".into(),
            ..Config::default()
        };
        assert_eq!(
            c.ship_prefixes(),
            vec![
                vec!["git", "push"],
                vec!["gh", "pr", "create"],
                vec!["dev", "submit"]
            ]
        );
    }

    #[test]
    fn units() {
        assert_eq!(parse_tokens("800k"), Some(800_000));
        assert_eq!(parse_tokens("1.5M"), Some(1_500_000));
        assert_eq!(parse_tokens("12"), Some(12));
        assert_eq!(parse_tokens("x"), None);
        assert_eq!(parse_duration("30m"), Some(1800));
        assert_eq!(parse_duration("4h"), Some(14_400));
        assert_eq!(parse_duration("7d"), Some(604_800));
        assert_eq!(parse_duration("4"), None);
    }

    #[test]
    fn claude_args_cant_loosen_a_run() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            loosening_arg(&args(&["--model", "opus", "--verbose"])),
            None
        );
        assert_eq!(loosening_arg(&args(&[])), None);
        for (given, found) in [
            (
                &["--dangerously-skip-permissions"][..],
                "--dangerously-skip-permissions",
            ),
            (
                &["--permission-mode", "bypassPermissions"][..],
                "--permission-mode",
            ),
            (
                &["--permission-mode=bypassPermissions"][..],
                "--permission-mode=bypassPermissions",
            ),
            (&["--model", "x", "--settings", "{}"][..], "--settings"),
            (&["--add-dir", "/"][..], "--add-dir"),
            (&["--allowed-tools", "Bash"][..], "--allowed-tools"),
            (&["--mcp-config", "m.json"][..], "--mcp-config"),
        ] {
            assert_eq!(loosening_arg(&args(given)), Some(found), "{given:?}");
        }
        for flag in [
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "--permission-mode",
            "--permission-prompt-tool",
            "--settings",
            "--setting-sources",
            "--add-dir",
            "--allowedTools",
            "--allowed-tools",
            "--tools",
            "--mcp-config",
            "--plugin-dir",
        ] {
            let eq = format!("{flag}=x");
            for given in [vec![flag.to_string()], vec![eq.clone()]] {
                assert_eq!(loosening_arg(&given), Some(given[0].as_str()), "{flag}");
                let toml = format!("claude_args = [{:?}]\n", given[0]);
                let e = Config::parse(&toml).unwrap_err();
                assert_eq!(e.code, ErrorCode::Usage, "{flag}");
            }
        }
        // A flag that only shares a prefix is someone else's.
        assert_eq!(loosening_arg(&args(&["--settingsfile"])), None);

        let e =
            Config::parse("claude_args = [\"--verbose\", \"--dangerously-skip-permissions\"]\n")
                .unwrap_err();
        assert_eq!(e.code, ErrorCode::Usage);
        assert!(
            e.message.contains("--dangerously-skip-permissions"),
            "{}",
            e.message
        );
        assert!(Config::parse("claude_args = [\"--verbose\"]\n").is_ok());
    }

    #[test]
    fn the_sandbox_is_on_and_keeps_credentials_out_by_default() {
        let s = Config::default().sandbox;
        assert_eq!(s.mode, SandboxMode::Auto);
        assert!(
            s.domains.is_empty(),
            "no network unless the repo names hosts"
        );
        assert!(s.allow_write.is_empty());
        assert_eq!(
            s.allow_read,
            [
                "~/.local/share/fnm",
                "~/.local/state/fnm_multishells",
                "~/.nvm",
                "~/.volta",
                "~/.bun",
                "~/.deno/bin",
                "~/.cargo/bin",
                "~/.cargo/registry",
                "~/.cargo/git",
                "~/.rustup",
                "~/.local/bin",
                "~/.local/share/mise",
                "~/.asdf",
                "~/.pyenv",
                "~/.rbenv",
                "~/.sdkman",
                "~/go/bin",
                "~/.nix-profile",
            ]
        );
        // A readable toolchain never opens a credentials path: not all of
        // `~/.cargo` (registry tokens), and nothing `deny_read` covers.
        for p in &s.allow_read {
            assert_ne!(p, "~/.cargo");
            assert!(
                !s.deny_read
                    .iter()
                    .any(|d| d.starts_with(p.as_str()) || p.starts_with(d.as_str())),
                "{p} overlaps deny_read"
            );
        }
        for p in ["~/.ssh", "~/.aws", "~/.config/gh", "~/.claude.json"] {
            assert!(s.deny_read.iter().any(|d| d == p), "{p}");
        }
        for v in ["SSH_AUTH_SOCK", "GH_TOKEN", "GITHUB_TOKEN"] {
            assert!(s.remove_env.iter().any(|e| e == v), "{v}");
        }

        let c = Config::parse(
            r#"
[sandbox]
mode = "required"
allow_write = ["~/.cargo"]
allow_read = ["~/tools/bin"]
domains = ["crates.io"]
unix_sockets = ["/private/var/run/nix-daemon.socket"]
local_binding = false
"#,
        )
        .unwrap();
        assert_eq!(c.sandbox.mode, SandboxMode::Required);
        assert_eq!(c.sandbox.allow_write, ["~/.cargo"]);
        // A list you set replaces the default.
        assert_eq!(c.sandbox.allow_read, ["~/tools/bin"]);
        assert_eq!(c.sandbox.domains, ["crates.io"]);
        assert!(!c.sandbox.local_binding);
        // Keys left out keep their defaults.
        assert_eq!(c.sandbox.deny_read, s.deny_read);
        assert!(Config::parse("[sandbox]\nmode = \"sometimes\"\n").is_err());
    }

    #[test]
    fn allow_read_may_not_overlap_deny_read() {
        let parse = |allow: &str, deny: Option<&str>| {
            let deny = deny.map_or(String::new(), |d| format!("deny_read = ['{d}']\n"));
            Config::parse(&format!("[sandbox]\nallow_read = ['{allow}']\n{deny}"))
        };
        let home = crate::paths::display(&dirs::home_dir().unwrap());
        // Against the default deny_read: equal, containing and inside.
        for allow in ["~/.ssh", "~/.docker", "~", "~/.aws/sso", &home] {
            let e = parse(allow, None).unwrap_err();
            assert!(e.to_string().contains("overlaps deny_read"), "{allow}: {e}");
        }
        for (allow, deny) in [
            // `~` and the absolute path name the same directory.
            (format!("{home}/tools"), "~/tools/token"),
            ("~/tools".into(), "~/tools/**"),
            ("~/tools".into(), "~/tools/*.pem"),
            ("~/tools/a/bin".into(), "~/tools/*"),
            ("~/tools/a".into(), "~/tool?"),
        ] {
            assert!(parse(&allow, Some(deny)).is_err(), "{allow} {deny}");
        }
        for (allow, deny) in [
            ("~/.docker/cli-plugins", None),
            // A shared prefix of a name is not containment.
            ("~/.sshx", None),
            ("~/tools", Some("~/**/.env")),
        ] {
            assert!(parse(allow, deny).is_ok(), "{allow} {deny:?}");
        }
    }
}
