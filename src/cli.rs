//! Command-line definition and dispatch.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::commands;
use crate::config::CaptureMode;
use crate::error::{ErrorCode, HallError, Result};
use crate::hooks::HookEvent;
use crate::index::UsageBy;
use crate::output::{self, Mode, Response};

#[derive(Debug, Parser)]
#[command(
    name = "hall",
    version = env!("HALL_VERSION"),
    about = "Hallmark: agentic development · automated review · a full record",
    long_about = "Hallmark runs a local, agent-first development loop. Agents are its main \
users: output is JSON whenever stdout isn't a terminal, every reply lists `next` commands, and \
errors are {\"error\":{\"code\",\"message\",\"next\"}} with documented exit codes. Run \
`hall help --json` for the full contract.",
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Print JSON even on a terminal.
    #[arg(long, global = true)]
    pub json: bool,

    /// List the hall processes that keep running (`hall ps`).
    #[arg(short = 'l', long = "list")]
    pub list: bool,

    #[command(subcommand)]
    pub cmd: Option<Cmd>,
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Set up .hallmark.toml, the journal and repository instructions.
    Init(InitArgs),
    /// Check the install and name the fix for each problem.
    Doctor(DoctorArgs),
    /// Create an item and its worktree.
    New(NewArgs),
    /// Plan a list of requests together, or show a plan. Creates no items
    /// (spends usage).
    Plan(PlanArgs),
    /// Start a backlog item: make its branch and worktree.
    Start(StartArgs),
    /// Turn the current branch, or an open PR, into an item; reopens a shipped one.
    Adopt(AdoptArgs),
    /// Items by state, or one item in detail.
    Status(StatusArgs),
    /// An item's journal.
    Log(LogArgs),
    /// Everything waiting for you, oldest first; `hall inbox <n>` explains
    /// one, `--dismiss` hides it and `--clear` hides them all.
    Inbox(InboxArgs),
    /// Follow an item live until it leaves the loop or needs you.
    Watch(WatchArgs),
    /// A headless run of an item, step by step: what the agent read, ran
    /// and said. The latest run unless --role or --run picks another.
    Trace(TraceArgs),
    /// Freeze the commit and send the item to review.
    Ready(ReadyArgs),
    /// Stop review and return the item to development.
    PullBack(PullBackArgs),
    /// Abandon an item, keeping its journal and branch.
    Drop(DropArgs),
    /// Record that you tried a merged item and accept it. Nothing waits for
    /// it.
    Accept(AcceptArgs),
    /// Allow another fix round for an escalated item, or release a held
    /// one. A budget hold also grants the item more tokens; the budget
    /// itself is unchanged.
    Retry(RetryArgs),
    /// Move an item on from wherever it waits: release a hold, retry an
    /// escalation, send it to review, or reopen its Claude session.
    Continue(ContinueArgs),
    /// The dev agent says the work looks done (moves it to Awaiting you).
    ProposeReady(ProposeReadyArgs),
    /// Ask the human a question; it lands in the inbox.
    Ask(AskArgs),
    /// Answer a question from the inbox.
    Answer(AnswerArgs),
    /// Tokens and list-price cost, grouped.
    Usage(UsageArgs),
    /// Rebuild the SQLite index from the journal.
    Reindex(ReindexArgs),
    /// Commands, arguments, exit codes and error codes.
    Help(HelpArgs),
    /// The JSON Schema of a command's output (or error, event, config).
    Schema(SchemaArgs),
    /// Entry point for Claude Code hooks; reads the hook JSON on stdin.
    Hook(HookArgs),
    /// One-time machine setup.
    Setup(SetupArgs),
    /// List available AI engines, subscriptions, API providers, and manage API keys.
    Engines(EnginesArgs),
    /// Inspect the resolved engine, model, limits, skills, and prompt for a role without running a model.
    Explain(ExplainArgs),
    /// Run Hallmark's Model Context Protocol (MCP) server over stdio for any coding agent.
    Mcp(McpArgs),
    /// Read and change settings: this repo's .hallmark.toml, or your user
    /// config (tools, notifications) with --user. `hall config list` shows
    /// every key with its value and where it comes from.
    Config(ConfigArgs),
    /// Install the latest hall from main; does nothing when it's current.
    Update(UpdateArgs),
    /// Run the review loop in the background for every registered repo.
    Daemon(DaemonArgs),
    /// Projects: make one from nothing, add a repository you have, or list,
    /// remove and rename them (ADR 0080).
    Project(ProjectArgs),
    /// Claim the next piece of work for a role, with a lease (agents).
    Next(NextArgs),
    /// Open findings and failing checks for an item (fixer).
    Findings(FindingsArgs),
    /// Record which findings a commit fixes, or dispute one (fixer).
    Fixed(FixedArgs),
    /// Record a schema-checked verdict for an item in review (assayer).
    Verdict(VerdictArgs),
    /// Merge a parallel part (child item) into its parent's branch.
    Merge(MergeArgs),
    /// Closed and dropped items, and why things were rejected.
    History(HistoryArgs),
    /// How the review loop is doing: reviews to approval, what became of
    /// each finding, the reviewer's noise, disputes.
    Stats(StatsArgs),
    /// Replay today's reviewer on the items whose merged PR was reverted,
    /// scored against what the revert touched, then and now; or, with
    /// `--role pm`, the planners on labelled requests (spends usage).
    Eval(EvalArgs),
    /// Benchmark the factory: run a scenario, from an idea to an accepted
    /// story, in a throwaway project, and report the checks it passes, its
    /// cost, its time and how often a person had to step in. On the fake
    /// runner (HALL_RUNNER=fake:<script.json>), or with `--engine claude` on
    /// Claude (spends usage).
    Bench(BenchArgs),
    /// The merge queue: every open shipped PR in the order the merger
    /// merges them, and why each one waits.
    Queue,
    /// An item's whole record as Markdown.
    Export(ExportArgs),
    /// Show or set the budget caps, with today's spend.
    Budget(BudgetArgs),
    /// Notifications: `hall notify test` sends one to every channel.
    Notify(NotifyArgs),
    /// One line for Claude Code's status line (reads its JSON on stdin).
    Statusline,
    /// The Library: learnings from past reviews.
    Library(LibraryArgs),
    /// Skill packs by other authors, with their credits: which of Hallmark's
    /// roles follow them here. `hall extensions enable mattpocock` turns one on.
    Extensions(ExtensionsArgs),
    /// Everything the Claude Code heads-up display shows, in one call.
    Hud(HudArgs),
    /// The web app: every repo's items, your office, the merge queue and
    /// the settings, in a browser on this machine. Runs until stopped, or
    /// in the background with -d; -l lists the running ones, --kill stops them.
    Web(WebArgs),
    /// The hall processes that keep running: the web app, the daemon,
    /// `watch`, `trace --follow`, the terminal app. `hall -l` is the same.
    Ps(PsArgs),
    /// Stop hall processes that `hall ps` lists: by pid, by --kind, or --all.
    Kill(KillArgs),
    /// The agents' conversations as Q&A threads: each review finding with
    /// the verifier's check, the fixer's answer and the reviewer's ruling;
    /// planning; questions to you. A thread ID (`H-0042/F3`) shows one whole.
    Threads(ThreadsArgs),
    /// An item's Gazette: its story as a newspaper page, for a person.
    /// Printed when the item finishes; `--open` opens it in the browser.
    Gazette(GazetteArgs),
    /// Attach a file or link to an item for its Gazette: a mockup, a
    /// screenshot, a diagram.
    Attach(AttachArgs),
    /// Built-in TLA+ model checking and JSONL trace conformance (no JVM).
    Spec(SpecArgs),
    /// Live-app runtime verification: inspect or scaffold `.hallmark/skills/verify/SKILL.md`
    /// and run `verify_command` (ADR 0098).
    Verify(VerifyArgs),
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// How the edit gate treats edits outside an item's worktree.
    #[arg(long, value_enum)]
    pub capture: Option<CaptureMode>,
    /// The base branch (detected when omitted).
    #[arg(long)]
    pub base: Option<String>,
    /// Don't add the Hallmark section to CLAUDE.md, AGENTS.md or GEMINI.md.
    #[arg(long)]
    pub no_claude_md: bool,
    /// Write the defaults without asking. On a terminal, a repo that has no
    /// `.hallmark.toml` yet is asked about every setting first, or to skip.
    #[arg(long)]
    pub defaults: bool,
    /// Install Hallmark git hooks (`pre-commit`, `post-commit`, `pre-push`) in this repo.
    #[arg(long)]
    pub git_hooks: bool,
}

#[derive(Debug, Default, Args)]
pub struct DoctorArgs {
    /// Run the 4-station, 9-row factory readiness audit.
    #[arg(long)]
    pub factory: bool,
    /// With --factory: verify configured gates pass in a fresh detached worktree.
    #[arg(long)]
    pub fresh_copy: bool,
}

#[derive(Debug, Args)]
pub struct EnginesArgs {
    #[command(subcommand)]
    pub action: Option<EnginesAction>,
}

#[derive(Debug, Subcommand)]
pub enum EnginesAction {
    /// List available engines, providers, and role routing (default).
    List,
    /// Check that each engine is installed and signed in, say what is
    /// missing, and list its models. No model run.
    Check {
        /// Only this engine, such as `codex`.
        engine: Option<String>,
    },
    /// Show the engine, model and limits of each role, without looking for
    /// any engine.
    Roles,
    /// Store, list, or remove API keys for direct API providers.
    Key {
        #[command(subcommand)]
        action: KeyAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum KeyAction {
    /// List configured API keys (masked).
    List,
    /// Save an API key for a direct API provider in the local key store.
    Set {
        provider: String,
        /// The API key value.
        #[arg(long, conflicts_with = "stdin")]
        value: Option<String>,
        /// Read the API key from stdin.
        #[arg(long, conflicts_with = "value")]
        stdin: bool,
    },
    /// Remove a stored API key.
    Unset { provider: String },
}

#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// Role to inspect: reviewer, fixer, intake, librarian, or builder.
    pub role: Option<String>,
    /// Override the engine to preview.
    #[arg(long)]
    pub engine: Option<String>,
    /// Override the model (or `engine:model`) to preview.
    #[arg(long)]
    pub model: Option<String>,
    /// Include the rendered system instructions for non-Claude engines.
    #[arg(long)]
    pub prompt: bool,
}

#[derive(Debug, Args)]
pub struct McpArgs {
    /// Print the available MCP tools and exit instead of serving over stdio.
    #[arg(long)]
    pub list: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// The request, in your words. Becomes the first journal entry. The
    /// Front Desk plans it: the Product Manager writes its acceptance
    /// criteria, and the Lead builds it as a new item (split into parallel
    /// parts when it can), folds it into an open item, makes it a follow-up
    /// to one, or finds it already covered.
    pub request: Option<String>,
    /// Skip the Front Desk: one new item, no criteria, never split.
    #[arg(long)]
    pub no_split: bool,
    /// Always a new item: never fold the request into an open item, follow
    /// one up or call it a duplicate (the Product Manager still runs).
    #[arg(long)]
    pub no_merge: bool,
    /// Make this item a parallel part of another item (merges into it).
    #[arg(long)]
    pub parent: Option<String>,
    /// Start from feedback on a shipped PR (a URL or number).
    #[arg(long)]
    pub follow_up: Option<String>,
    /// A short title (defaults to the request or the issue title).
    #[arg(long)]
    pub title: Option<String>,
    /// Start from a GitHub issue (uses gh). An issue a live item already
    /// tracks returns that item.
    #[arg(long)]
    pub issue: Option<u64>,
    /// With --issue: start another item even when a live one tracks the
    /// issue.
    #[arg(long, requires = "issue")]
    pub again: bool,
    /// Open Claude Code in the new worktree (on a terminal).
    #[arg(long)]
    pub open: bool,
    /// Override the branch name.
    #[arg(long)]
    pub branch: Option<String>,
    /// Put the item in the backlog: planned, with no branch or worktree
    /// until `hall start`.
    #[arg(long, conflicts_with_all = ["parent", "follow_up", "open", "branch"])]
    pub backlog: bool,
    /// With --backlog: the items this one waits for (H-0001,H-0002).
    #[arg(long, value_delimiter = ',', requires = "backlog")]
    pub after: Vec<String>,
}

#[derive(Debug, Args)]
pub struct StartArgs {
    /// The backlog item.
    pub id: String,
    /// Start it even when `[plan] wip` items are in progress.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct AdoptArgs {
    #[arg(long)]
    pub title: Option<String>,
    /// Take over an open PR (a URL or number), Hallmark's or not: its branch
    /// is checked out in a worktree if none has it, and the item updates the
    /// PR instead of opening one. A PR Hallmark shipped reopens its item.
    #[arg(long)]
    pub pr: Option<String>,
    /// The branch to review against and target, to stack the item on
    /// another PR (default: the PR's base, else the configured base).
    #[arg(long)]
    pub base: Option<String>,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// An item ID; omit to list items (or inside a worktree, its item).
    pub id: Option<String>,
    /// Include closed and dropped items.
    #[arg(long)]
    pub all: bool,
    /// List the open items, even inside an item's worktree.
    #[arg(long, conflicts_with_all = ["id", "all"])]
    pub open: bool,
}

#[derive(Debug, Args)]
pub struct LogArgs {
    pub id: Option<String>,
    /// Only these events (comma-separated): prompt, commit, ready, verdict…
    /// `review` means verdict, `fix` fix_submitted, `all` every event. A
    /// headless run (HALL_HEADLESS) gets verdict, fix_submitted and checks
    /// unless it passes one.
    #[arg(long, value_delimiter = ',')]
    pub kind: Vec<String>,
    /// Only the last N events.
    #[arg(long)]
    pub limit: Option<usize>,
}

#[derive(Debug, Args)]
pub struct InboxArgs {
    /// One entry to explain: its number in the list, a question ID (Q-3)
    /// or an item ID.
    pub entry: Option<String>,
    /// Dismiss that entry: it stays hidden until it changes. Nothing is
    /// answered, retried or dropped.
    #[arg(long, requires = "entry", conflicts_with = "clear")]
    pub dismiss: bool,
    /// Dismiss every entry shown now.
    #[arg(long, conflicts_with = "entry")]
    pub clear: bool,
    /// Show dismissed entries too.
    #[arg(long)]
    pub all: bool,
    /// List notices instead: what the loop is handling on its own, or news
    /// (stuck items, waiting sessions, CI being fixed, proposed learnings).
    /// They never reach your office and are never notified.
    #[arg(long, conflicts_with_all = ["entry", "clear", "all"])]
    pub notices: bool,
}

#[derive(Debug, Args)]
pub struct WatchArgs {
    pub id: Option<String>,
    /// Stop watching after this long, such as 30m.
    #[arg(long, default_value = "30m")]
    pub timeout: String,
    /// Also print the steps of the item's run while one is going
    /// (`hall trace`).
    #[arg(long)]
    pub trace: bool,
}

#[derive(Debug, Args)]
pub struct TraceArgs {
    pub id: Option<String>,
    /// The latest run of this role: reviewer, fixer, builder, intake,
    /// librarian, resume…
    #[arg(long, conflicts_with = "run")]
    pub role: Option<String>,
    /// The n-th run, 1 = oldest; `hall trace --list` numbers them.
    #[arg(long)]
    pub run: Option<usize>,
    /// List the item's runs (with --role, only that role's) instead of
    /// printing one.
    #[arg(long, conflicts_with_all = ["run", "follow", "open"])]
    pub list: bool,
    /// Keep printing the run's steps until it ends or --timeout passes.
    #[arg(long, conflicts_with = "open")]
    pub follow: bool,
    /// Print the `claude --resume` command that opens the run in Claude
    /// Code. Only once the run has ended; nothing is started.
    #[arg(long)]
    pub open: bool,
    /// With --follow: stop after this long, such as 30m.
    #[arg(long, default_value = "30m")]
    pub timeout: String,
}

#[derive(Debug, Args)]
pub struct ReadyArgs {
    pub id: Option<String>,
    /// A note for the reviewer and the journal.
    #[arg(long)]
    pub note: Option<String>,
}

#[derive(Debug, Args)]
pub struct PullBackArgs {
    pub id: Option<String>,
    #[arg(long)]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct DropArgs {
    pub id: Option<String>,
    /// Why it's dropped. Required.
    #[arg(long)]
    pub reason: String,
    /// Keep the worktree on disk.
    #[arg(long)]
    pub keep_worktree: bool,
}

#[derive(Debug, Args)]
pub struct AcceptArgs {
    pub id: Option<String>,
    /// What you have to say about it, kept with the acceptance.
    #[arg(long)]
    pub note: Option<String>,
}

#[derive(Debug, Args)]
pub struct RetryArgs {
    pub id: Option<String>,
    #[arg(long)]
    pub reason: String,
    /// For a budget hold: how many more tokens this item may spend, such as
    /// 2M or 800k. Defaults to another `per_item`.
    #[arg(long)]
    pub tokens: Option<String>,
}

#[derive(Debug, Args)]
pub struct ContinueArgs {
    pub id: Option<String>,
    /// Why (recorded when it releases a hold or retries an escalation).
    #[arg(long)]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct ProposeReadyArgs {
    pub id: Option<String>,
    /// What was done, for the human deciding. It becomes the What of the PR
    /// description.
    #[arg(long)]
    pub summary: String,
    /// Why the change is needed: the PR description's Why. Without it, the
    /// request (or the issue) is used.
    #[arg(long)]
    pub why: Option<String>,
    /// How it was done: the approach and the notable choices, for the PR
    /// description's How. Without it, the commits are listed.
    #[arg(long)]
    pub how: Option<String>,
    /// How it was tested beyond the gates (what you ran or tried by hand),
    /// for the PR description's Testing. The gates that passed are always
    /// listed after it.
    #[arg(long)]
    pub tested: Option<String>,
    /// How to undo it once merged, when more than a git revert is needed
    /// (a flag to turn off, a migration to roll back), for the PR
    /// description's How to revert. A `git revert` line follows it: say
    /// whether each step comes before or after the revert.
    #[arg(long)]
    pub revert: Option<String>,
    /// Something needs the human's confirmation: wait for their call
    /// instead of going straight to review.
    #[arg(long)]
    pub ask: bool,
}

#[derive(Debug, Args)]
pub struct AskArgs {
    pub question: String,
    /// The item it's about (defaults to the current worktree's item).
    #[arg(long)]
    pub item: Option<String>,
    /// Allowed answers, comma-separated. Answer with the text or a letter.
    #[arg(long, value_delimiter = ',')]
    pub options: Vec<String>,
    /// Used if nobody answers within --wait.
    #[arg(long)]
    pub default: Option<String>,
    /// How long to wait for an answer, such as 4h.
    #[arg(long)]
    pub wait: Option<String>,
    /// The Claude Code session to resume with the answer.
    #[arg(long)]
    pub session: Option<String>,
}

#[derive(Debug, Args)]
pub struct AnswerArgs {
    /// The question ID, such as Q-12.
    pub qid: String,
    /// An option's text or letter (a, b, …), or free text.
    pub answer: String,
}

#[derive(Debug, Args)]
pub struct ReindexArgs {
    /// Rebuild even when a newer hall owns the index, and take it over.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct UsageArgs {
    #[arg(long, value_enum, default_value = "room")]
    pub by: UsageBy,
    /// Only usage newer than this, such as 7d or 24h.
    #[arg(long)]
    pub since: Option<String>,
    #[arg(long)]
    pub item: Option<String>,
}

#[derive(Debug, Args)]
pub struct HelpArgs {
    /// Help for one command.
    pub command: Option<String>,
}

#[derive(Debug, Args)]
pub struct SchemaArgs {
    /// A command name, or error, event, config, item.
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct HookArgs {
    #[arg(value_enum)]
    pub event: HookEvent,
    /// The coding tool that calls, so its input and output are read right.
    /// Without it, the input's shape tells.
    #[arg(long, value_enum)]
    pub engine: Option<crate::harness::Harness>,
}

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Only this part. Without one, `hall setup` does everything: the
    /// Claude Code plugin and status line, Hallmark in the other engines on
    /// this machine, this repo, the daemon at login, a phone topic, then `hall doctor`. Safe to repeat; re-run it after
    /// upgrading hall.
    #[arg(value_enum)]
    pub target: Option<SetupTarget>,
    /// Print what would be done without doing it.
    #[arg(long)]
    pub dry_run: bool,
    /// Also set Claude Code's status line to `hall statusline` in
    /// ~/.claude/settings.json.
    #[arg(long)]
    pub statusline: bool,
    /// Replace a status line that isn't Hallmark's.
    #[arg(long)]
    pub force: bool,
    /// `hall setup`: leave Claude Code's status line alone.
    #[arg(long)]
    pub no_statusline: bool,
    /// `hall setup`: don't start the daemon or install its login service.
    #[arg(long)]
    pub no_daemon: bool,
    /// `hall setup`: don't create a phone topic.
    #[arg(long)]
    pub no_notify: bool,
    /// `hall setup`: ask about every setting first, even when already set
    /// up: base branch, gates and the shell they run in, how work is
    /// shipped, models, budget, tools and notifications. Needs a terminal;
    /// `hall config` sets the same keys without questions.
    #[arg(long, short = 'i')]
    pub interactive: bool,
    /// `hall setup`: don't ask. The first `hall setup` on a terminal (no user
    /// config yet, or a repo without `.hallmark.toml`) asks about every
    /// setting, or to skip; this writes the defaults instead.
    #[arg(long, conflicts_with = "interactive")]
    pub defaults: bool,
}

#[derive(Debug, Args)]
pub struct ConfigArgs {
    /// What to do; `list` when omitted.
    #[command(subcommand)]
    pub action: Option<ConfigAction>,
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Every key with its value and where it comes from (default, repo,
    /// user, env, path).
    List {
        /// Only keys under this prefix, such as `budget` or `notify.route`.
        prefix: Option<String>,
        /// Your user config instead of the repo's.
        #[arg(long)]
        user: bool,
    },
    /// One key's value.
    Get {
        /// A dotted key, such as `budget.daily`.
        key: String,
        /// Your user config instead of the repo's.
        #[arg(long)]
        user: bool,
    },
    /// Set a key; the file's comments and layout are kept. A list takes
    /// several values, or one TOML array ('["a", "b"]').
    Set {
        /// A dotted key, such as `budget.daily` or `tools.gh`.
        key: String,
        /// The value. Put `--` before values that start with `-`.
        #[arg(required = true, num_args = 1..)]
        value: Vec<String>,
        /// Your user config instead of the repo's (`tools.*` is always
        /// there).
        #[arg(long)]
        user: bool,
    },
    /// Remove a key, so its default applies again.
    Unset {
        /// A dotted key.
        key: String,
        /// Your user config instead of the repo's.
        #[arg(long)]
        user: bool,
    },
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    /// Only say whether an update is available; install nothing.
    #[arg(long)]
    pub check: bool,
    /// The git repository to install from.
    #[arg(long, env = "HALL_UPDATE_SOURCE", default_value = commands::update::SOURCE)]
    pub source: String,
    /// The branch whose latest commit is installed.
    #[arg(long, default_value = "main")]
    pub branch: String,
    /// Don't refresh the Claude Code plugin or restart the daemon afterwards.
    #[arg(long)]
    pub no_setup: bool,
}

#[derive(Debug, Args)]
pub struct DaemonArgs {
    #[command(subcommand)]
    pub action: DaemonAction,
}

#[derive(Debug, Subcommand)]
pub enum DaemonAction {
    /// Start the daemon in the background.
    Start {
        /// Also start it at login (launchd, systemd, Task Scheduler).
        #[arg(long)]
        at_login: bool,
    },
    /// Stop the daemon.
    Stop {
        /// Also remove the login service.
        #[arg(long)]
        at_login: bool,
    },
    /// Is it running, paused, and what is it doing?
    Status,
    /// Lift a pause now (a rate limit or the daily budget), before its time.
    Resume,
    /// Run the loop in the foreground (what `start` launches).
    Run {
        /// One pass over the repos, then exit.
        #[arg(long)]
        once: bool,
        /// Only these workers (comma-separated): watchman, resume, planner,
        /// autopilot, assayer, fixer, builder, shipper, delivery, delivery-watch,
        /// merger, ci, sweeper, reverts, librarian, notify.
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Only this repository (default: every registered repo; with
        /// --once, the current one).
        #[arg(long)]
        repo: Option<String>,
        /// Start only as the restart `hall update` asked the daemon for, and
        /// exit if it was withdrawn (the daemon runs this itself).
        #[arg(long, conflicts_with = "once")]
        restart: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WorkRole {
    /// Checks and review: items in checks or review.
    Assayer,
    /// Items in fixing.
    Fixer,
    /// Hallmarked items.
    Shipper,
}

impl WorkRole {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkRole::Assayer => "assayer",
            WorkRole::Fixer => "fixer",
            WorkRole::Shipper => "shipper",
        }
    }
}

#[derive(Debug, Args)]
pub struct NextArgs {
    #[arg(long, value_enum, required_unless_present = "start")]
    pub role: Option<WorkRole>,
    /// Start the next backlog item: the first that waits for nothing, by
    /// priority, then age.
    #[arg(long, conflicts_with_all = ["role", "item", "holder", "release"])]
    pub start: bool,
    /// Claim this item rather than the next one.
    #[arg(long)]
    pub item: Option<String>,
    /// Who is claiming (default: HALL_ACTOR and the process ID).
    #[arg(long)]
    pub holder: Option<String>,
    /// How long the lease lasts, such as 30m.
    #[arg(long, default_value = "30m")]
    pub ttl: String,
    /// Release the lease on --item instead of claiming.
    #[arg(long, requires = "item")]
    pub release: bool,
}

#[derive(Debug, Args)]
pub struct FindingsArgs {
    pub id: Option<String>,
    /// Include fixed and withdrawn findings.
    #[arg(long)]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct FixedArgs {
    /// Findings the committed HEAD fixes (F1 F2 …). None when only failing
    /// checks were fixed.
    pub ids: Vec<String>,
    #[arg(long)]
    pub item: Option<String>,
    /// A finding you dispute instead of fixing (repeatable; needs --reason).
    #[arg(long, requires = "reason")]
    pub dispute: Vec<String>,
    /// Why the disputed findings are wrong.
    #[arg(long)]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct VerdictArgs {
    pub id: Option<String>,
    /// The verdict JSON (plugin/schemas/verdict.json); `-` reads stdin.
    #[arg(long)]
    pub file: String,
    /// The reviewed commit (default: the item's frozen commit).
    #[arg(long)]
    pub sha: Option<String>,
}

#[derive(Debug, Args)]
pub struct MergeArgs {
    /// The child item (default: the current worktree's item).
    pub id: Option<String>,
    /// Keep the child's worktree on disk.
    #[arg(long)]
    pub keep_worktree: bool,
}

#[derive(Debug, Args)]
pub struct HistoryArgs {
    /// Only items with at least one rejected review.
    #[arg(long)]
    pub rejected: bool,
    /// Only findings under this lens, such as security or correctness.
    #[arg(long)]
    pub lens: Option<String>,
    /// Only items that ended within this long, such as 7d.
    #[arg(long)]
    pub since: Option<String>,
    /// Include items that are still open.
    #[arg(long)]
    pub all: bool,
    #[arg(long)]
    pub limit: Option<usize>,
}

#[derive(Debug, Args)]
pub struct StatsArgs {
    /// Only items that ended within this long, such as 30d.
    #[arg(long)]
    pub since: Option<String>,
    /// Count items that are still open too.
    #[arg(long)]
    pub all: bool,
}

/// `hall plan prioritize`.
#[derive(Debug, Subcommand)]
pub enum PlanAction {
    /// Make the plan's items, all in the backlog. Uses no model, and can be
    /// run again after it was interrupted.
    Apply {
        /// The plan (P-3).
        id: String,
    },
    /// Plan the stories you answered questions about again, now (spends
    /// usage). The daemon does it by itself once every question has an answer.
    Again {
        /// The plan (P-3).
        id: String,
    },
    /// Set an open item's priority; a plan never changes yours.
    Prioritize {
        id: String,
        #[arg(value_enum)]
        priority: Priority,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Priority {
    Now,
    Next,
    Later,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::Now => "now",
            Priority::Next => "next",
            Priority::Later => "later",
        }
    }
}

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct PlanArgs {
    #[command(subcommand)]
    pub action: Option<PlanAction>,
    /// The requests, one per argument; or one plan's ID (P-3) to show it.
    #[arg(conflicts_with_all = ["file", "open"])]
    pub requests: Vec<String>,
    /// Read the requests from this file, one per paragraph (`-` for stdin).
    #[arg(long, conflicts_with = "open")]
    pub file: Option<std::path::PathBuf>,
    /// List the plans that aren't applied.
    #[arg(long)]
    pub open: bool,
}

#[derive(Debug, Args)]
pub struct EvalArgs {
    /// The items to replay (default: every reverted item, newest first).
    /// With `--role pm`, the names of the cases to run (default: all).
    pub ids: Vec<String>,
    /// Whose work to score: the reviewer on reverted changes, or the
    /// planners (the Product Manager and the Lead) on labelled requests.
    #[arg(long, value_enum, default_value_t)]
    pub role: EvalRole,
    /// Only items reverted within this long, such as 90d.
    #[arg(long)]
    pub since: Option<String>,
    /// How many cases at most (default 10; every case with `--role pm`).
    #[arg(long)]
    pub limit: Option<usize>,
    /// With `--role pm`: plan each case as `hall plan` does, where the
    /// planners may ask or slice, and score the method they used too.
    #[arg(long)]
    pub list: bool,
    /// With `--role pm`: how many cases run at once (default 4).
    #[arg(long)]
    pub jobs: Option<usize>,
    /// Override the engine for this eval run (e.g. claude, antigravity, codex, openai).
    #[arg(long)]
    pub engine: Option<String>,
    /// Override the model (or `engine:model`) for this eval run.
    #[arg(long)]
    pub model: Option<String>,
    /// List the cases and the scores of the time without running a model.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct BenchArgs {
    /// The scenario to run (default: the first, idea-to-story).
    #[arg(long)]
    pub scenario: Option<String>,
    /// Run it on a real engine, which spends usage under this repository's
    /// review budget. Without it, only on the fake runner.
    #[arg(long, value_enum)]
    pub engine: Option<BenchEngine>,
}

/// The real engines `hall bench` runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum BenchEngine {
    Claude,
}

/// Whose work `hall eval` scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum EvalRole {
    #[default]
    Reviewer,
    Pm,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    pub id: Option<String>,
    /// Write to this file instead of the item's journal directory.
    #[arg(long)]
    pub out: Option<String>,
}

#[derive(Debug, Args)]
pub struct BudgetArgs {
    /// Set a cap in .hallmark.toml, such as daily=4M, per_item=800k,
    /// review.max_usd=3, review.daily=2M (repeatable). none lifts a cap;
    /// default goes back to the default.
    #[arg(long, num_args = 1..)]
    pub set: Vec<String>,
    /// Let the loop go past the daily budget today without changing it:
    /// today's cap becomes `daily` plus this many tokens (default: another
    /// `daily`), and a daily-budget pause lifts now. Repeating it with the
    /// same amount changes nothing; it ends at 00:00 UTC.
    #[arg(long, num_args = 0..=1, default_missing_value = "daily", value_name = "TOKENS")]
    pub grant: Option<String>,
    /// Why, for the journal (with --grant).
    #[arg(long, requires = "grant")]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct HudArgs {
    /// The Claude Code session, for its item when the directory has none.
    #[arg(long)]
    pub session: Option<String>,
    /// Lines of the daemon's Live log to include.
    #[arg(long, default_value_t = 6)]
    pub lines: usize,
}

#[derive(Debug, Default, Args)]
pub struct WebArgs {
    /// The port on 127.0.0.1 (default 4747, or a free one when that's taken).
    #[arg(long)]
    pub port: Option<u16>,
    /// Don't open the browser; only print the address.
    #[arg(long)]
    pub no_open: bool,
    /// Run in the background, detached from this terminal: print the
    /// address and the pid, and return.
    #[arg(short = 'd', long)]
    pub detach: bool,
    /// List the running `hall web` servers (`hall ps --kind web`).
    #[arg(short = 'l', long, conflicts_with_all = ["detach", "port", "no_open", "kill"])]
    pub list: bool,
    /// Stop the running `hall web` with this pid, or every one without a pid.
    #[arg(long, value_name = "PID", num_args = 0..=1, conflicts_with_all = ["detach", "port", "no_open"])]
    pub kill: Option<Option<u32>>,
}

#[derive(Debug, Default, Args)]
pub struct PsArgs {
    /// Only this kind.
    #[arg(long, value_enum)]
    pub kind: Option<crate::instances::Kind>,
}

#[derive(Debug, Args)]
pub struct KillArgs {
    /// The pids to stop, from `hall ps`. Only hall processes it lists are
    /// stopped.
    pub pids: Vec<u32>,
    /// Stop every one (of --kind, when given).
    #[arg(long, conflicts_with = "pids")]
    pub all: bool,
    /// Only this kind; alone, every one of it.
    #[arg(long, value_enum)]
    pub kind: Option<crate::instances::Kind>,
}

#[derive(Debug, Args)]
pub struct ThreadsArgs {
    /// A thread ID (`H-0042/F3`) shows that thread; an item ID lists that
    /// item's threads. Omit to list every item's.
    pub target: Option<String>,
    /// Only these kinds (comma-separated): finding, refuted, planning, question.
    #[arg(long, value_delimiter = ',')]
    pub kind: Vec<String>,
    /// Only these statuses (comma-separated): open, answered, resolved,
    /// withdrawn, refuted, closed.
    #[arg(long, value_delimiter = ',')]
    pub status: Vec<String>,
    /// List at most N threads (default 50).
    #[arg(long)]
    pub limit: Option<usize>,
}

#[derive(Debug, Args)]
pub struct GazetteArgs {
    /// An item ID; omit inside an item's worktree.
    pub id: Option<String>,
    /// Every edition printed so far, newest first.
    #[arg(long, conflicts_with_all = ["id", "open", "html"])]
    pub list: bool,
    /// Open the page in the browser.
    #[arg(long)]
    pub open: bool,
    /// Include the page's HTML in the reply.
    #[arg(long)]
    pub html: bool,
}

#[derive(Debug, Args)]
pub struct AttachArgs {
    /// A file (copied into the item's journal; images show on the page) or
    /// an https:// link.
    pub source: String,
    /// The item (default: the one whose worktree this is).
    #[arg(long)]
    pub item: Option<String>,
    /// What it shows, in a sentence. It becomes the plate's caption.
    #[arg(long)]
    pub caption: Option<String>,
}

#[derive(Debug, Args)]
pub struct SpecArgs {
    #[command(subcommand)]
    pub action: SpecAction,
}

#[derive(Debug, Subcommand)]
pub enum SpecAction {
    /// List TLA+ specs, configs, negative mutation configs, and trace files.
    List {
        /// Spec directory (default: `[specs] dir`).
        path: Option<PathBuf>,
    },
    /// Model-check one `.tla` file or every spec under `[specs] dir`.
    Check {
        /// A `.tla` file or spec directory (default: `[specs] dir`).
        path: Option<PathBuf>,
        /// Explicit `.cfg` file (when checking one `.tla` file).
        #[arg(long)]
        config: Option<PathBuf>,
        /// Do not fail on unreachable actions (`generated == 0`).
        #[arg(long)]
        no_coverage: bool,
        /// Skip companion `*.neg.cfg` anti-vacuity mutation checks.
        #[arg(long)]
        no_mutations: bool,
        /// Skip companion `*.jsonl` trace conformance checks.
        #[arg(long)]
        no_traces: bool,
        /// Memory cap passed as `-Xmx` (default: `[specs] max_memory`).
        #[arg(long)]
        max_memory: Option<String>,
        /// Worker threads (default: `auto`).
        #[arg(long)]
        workers: Option<String>,
        /// Allowed unlogged intermediate steps for trace conformance (default: `[specs] conform_hidden`).
        #[arg(long)]
        hidden: Option<u32>,
        /// Allow observations without an action to match an unchanged state (default: `[specs] conform_stutter`).
        #[arg(long)]
        stutter: bool,
        /// Also run invariant-to-code/trace traceability checking (`hall spec audit`).
        #[arg(long, conflicts_with = "no_invariants")]
        check_invariants: bool,
        /// Skip invariant-to-code/trace traceability checking even when `[specs] check_invariants = true`.
        #[arg(long, conflicts_with = "check_invariants")]
        no_invariants: bool,
    },
    /// Validate a JSONL execution trace against a TLA+ specification.
    Conform {
        /// Path to the `.tla` specification.
        spec_file: PathBuf,
        /// Path to the JSONL execution trace.
        #[arg(long)]
        trace: PathBuf,
        /// Explicit `.cfg` file (default: `<spec>.cfg`).
        #[arg(long)]
        config: Option<PathBuf>,
        /// Up to N unlogged spec steps allowed before each observation (default: `[specs] conform_hidden`).
        #[arg(long)]
        hidden: Option<u32>,
        /// Allow observations without an action to match an unchanged state (default: `[specs] conform_stutter`).
        #[arg(long)]
        stutter: bool,
    },
    /// Anti-vacuity proof: passes only when a broken mutation config triggers
    /// a safety, liveness, or deadlock violation.
    VerifyNeg {
        /// Path to the `.tla` specification.
        spec_file: PathBuf,
        /// Path to the mutated `.neg.cfg` file.
        #[arg(long)]
        config: PathBuf,
        /// Memory cap passed as `-Xmx` (default: `[specs] max_memory`).
        #[arg(long)]
        max_memory: Option<String>,
    },
    /// Mechanical invariant-to-code/trace traceability audit: verifies every
    /// non-type INVARIANT and PROPERTY in `.cfg` is pinned in code/tests or
    /// covered by a companion trace.
    Audit {
        /// Spec directory (default: `[specs] dir`).
        path: Option<PathBuf>,
    },
    /// Deterministic plain-English invariant summary and Mermaid state diagram
    /// extracted directly from a `.tla` + `.cfg` spec for pre-code sign-off.
    Explain {
        /// A `.tla` file or spec directory (default: `[specs] dir`).
        path: Option<PathBuf>,
        /// Explicit `.cfg` file (when explaining one `.tla` file).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Internal isolated runner for the embedded `everystate` engine.
    #[command(name = "_exec", hide = true)]
    Exec {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Debug, Args)]
pub struct VerifyArgs {
    /// Scaffold a starter `.hallmark/skills/verify/SKILL.md` for this repo.
    #[arg(long, conflicts_with_all = ["run", "status"])]
    pub init: bool,
    /// With `--init`: overwrite an existing `.hallmark/skills/verify/SKILL.md`.
    #[arg(long, requires = "init")]
    pub force: bool,
    /// Only report `.hallmark/skills/verify/SKILL.md` status and verifier settings.
    #[arg(long, conflicts_with = "run")]
    pub status: bool,
    /// Run `verify_command` from `.hallmark.toml`.
    #[arg(long)]
    pub run: bool,
    /// Override timeout for `verify_command` (e.g. `5m`, `90s`).
    #[arg(long)]
    pub timeout: Option<String>,
}

#[derive(Debug, Args)]
pub struct NotifyArgs {
    #[command(subcommand)]
    pub action: NotifyAction,
}

#[derive(Debug, Subcommand)]
pub enum NotifyAction {
    /// Send a test notification to every configured channel.
    Test {
        /// Only this channel: desktop, phone, slack.
        #[arg(long)]
        channel: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct ProjectArgs {
    #[command(subcommand)]
    pub action: ProjectAction,
}

#[derive(Debug, Subcommand)]
pub enum ProjectAction {
    /// Make a project from nothing: a folder under the projects root
    /// (`projects.root`, default ~/hallmark), git, `hall init` and a first
    /// commit, with your brief kept verbatim, and plans the brief as `hall plan`
    /// does (it runs the Product Manager and the Lead).
    New {
        /// One folder name, such as recipe-box.
        name: String,
        /// Make it here instead of `<projects root>/<name>`. It must be empty
        /// or not exist.
        #[arg(long)]
        path: Option<PathBuf>,
        /// What you want to build, in your words.
        #[arg(long)]
        brief: Option<String>,
        /// The brief, from a file.
        #[arg(long)]
        brief_file: Option<PathBuf>,
        /// Who starts items, says "ready" and merges. Default: autopilot.
        #[arg(long, value_enum)]
        autopilot: Option<crate::commands::init::Autopilot>,
        /// Where the project memory is kept. Default: local.
        #[arg(long, value_enum)]
        memory: Option<crate::commands::init::MemoryPlace>,
    },
    /// Register a repository you already have, running `hall init` there
    /// when it isn't set up.
    Add {
        path: PathBuf,
        /// The name to register it under. Default: its folder's name.
        #[arg(long)]
        name: Option<String>,
        /// Who starts items, says "ready" and merges. Default: autopilot, or
        /// the level it has when it is already registered.
        #[arg(long, value_enum)]
        autopilot: Option<crate::commands::init::Autopilot>,
        /// Default: local.
        #[arg(long, value_enum)]
        memory: Option<crate::commands::init::MemoryPlace>,
    },
    /// Every registered project, and whether its folder is still there.
    List,
    /// Unregister a project. Its files are never deleted.
    Remove { name: String },
    /// Change a project's registered name.
    Rename { name: String, new: String },
}

#[derive(Debug, Args)]
pub struct LibraryArgs {
    #[command(subcommand)]
    pub action: LibraryAction,
}

#[derive(Debug, Subcommand)]
pub enum LibraryAction {
    /// Search the repo's learnings.
    Search {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Only this kind: rule, false-positive, map, decision.
        #[arg(long)]
        kind: Option<String>,
        /// Include proposed learnings, not only accepted ones.
        #[arg(long)]
        proposed: bool,
    },
    /// List proposed learnings, or accept and reject them.
    Review {
        /// Learnings to accept (L-0001 …); a retired one is reinstated.
        #[arg(long, value_delimiter = ',')]
        accept: Vec<String>,
        /// Learnings to reject; an update gives back the version it replaced.
        #[arg(long, value_delimiter = ',')]
        reject: Vec<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Retire a learning, keeping its history.
    Retire {
        id: String,
        #[arg(long)]
        reason: String,
    },
    /// Run the librarian on one closed or escalated item now.
    Distill { id: String },
    /// Add learnings to the local Library: committed ones, a directory or an export.
    Import {
        /// A directory of learning files or an export file. Default: `[library] dir`
        /// (.hallmark/knowledge) on the base branch.
        source: Option<PathBuf>,
    },
    /// Write every learning in the local Library to one JSON file.
    Export {
        /// The file to write. Without it, the reply carries the learnings.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Args)]
pub struct ExtensionsArgs {
    #[command(subcommand)]
    pub action: Option<ExtensionsAction>,
}

#[derive(Debug, Subcommand)]
pub enum ExtensionsAction {
    /// Every extension, its credits, and the roles it serves here (the default).
    List,
    /// Turn an extension on for every role it serves, or only for --role.
    Enable {
        /// The extension: `hall extensions` lists them.
        name: String,
        /// Only this role (repeatable): planner, developer, reviewer, fixer.
        #[arg(long = "role", value_name = "ROLE", value_enum)]
        roles: Vec<crate::extensions::Role>,
    },
    /// Turn an extension off for every role, or only for --role.
    Disable {
        /// The extension.
        name: String,
        /// Only this role (repeatable).
        #[arg(long = "role", value_name = "ROLE", value_enum)]
        roles: Vec<crate::extensions::Role>,
    },
    /// An extension's credits and license, or one of its skills as agents read it.
    Show {
        /// The extension.
        name: String,
        /// The skill to print.
        skill: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum SetupTarget {
    /// Install the Hallmark plugin for Claude Code (user level).
    Claude,
    /// Install the Hallmark plugin for Antigravity (user level).
    Antigravity,
    /// Add Hallmark's MCP server, skills, instructions and hooks to Codex.
    Codex,
    /// Install the Hallmark extension for Gemini CLI (user level).
    Gemini,
    /// Add Hallmark's MCP server, skills, instructions and hooks to OpenCode.
    #[value(name = "opencode")]
    OpenCode,
    /// Register `hall mcp` in .mcp.json for any MCP-capable harness.
    Mcp,
    /// Install Hallmark git hooks (pre-commit, post-commit, pre-push) in this repo.
    GitHooks,
}

/// Parses arguments, runs the command and returns the exit code.
pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let force_json = args.iter().skip(1).any(|a| a == "--json");
    let mode = Mode::detect(force_json);
    let cli = match Cli::try_parse_from(&args) {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
                let _ = e.print();
                return 0;
            }
            if mode == Mode::Text {
                let _ = e.print();
                return 2;
            }
            let msg = e.to_string();
            let first = msg
                .lines()
                .next()
                .unwrap_or("bad arguments")
                .trim_start_matches("error: ");
            let err = HallError::new(ErrorCode::Usage, first.to_string())
                .next(["hall help --json", "hall help <command>"]);
            output::print_error(mode, &err);
            return 2;
        }
    };
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            output::print_error(mode, &HallError::internal(e.to_string()));
            return 1;
        }
    };
    let is_hook = match &cli.cmd {
        Some(Cmd::Hook(a)) => !a.event.is_git_hook(),
        Some(Cmd::Statusline) => true,
        _ => false,
    };
    let cmd = match (cli.list, cli.cmd) {
        (false, cmd) => cmd,
        (true, None) => Some(Cmd::Ps(PsArgs::default())),
        (true, Some(_)) => {
            let err = HallError::usage("-l lists the running halls on its own: `hall -l`")
                .next(["hall -l", "hall ps"]);
            output::print_error(mode, &err);
            return 2;
        }
    };
    match dispatch(cmd, &cwd, mode) {
        Ok(resp) => {
            resp.print(mode);
            resp.exit
        }
        // Hooks never fail Claude Code: errors are logged and swallowed.
        Err(_) if is_hook => 0,
        Err(e) => {
            output::print_error(mode, &e);
            e.code.exit_code()
        }
    }
}

/// Runs `hall <args>` for `hall mcp` tool calls (ADR 0079).
pub fn run_for_mcp(args: &[String], cwd: &std::path::Path) -> Result<Response> {
    let cli = parse_args(args)?;
    dispatch(cli.cmd, cwd, Mode::Json)
}

/// Runs `hall <args>` in this process for the terminal app, which shows the
/// reply. Only commands that return at once and never take the terminal
/// are allowed: the item flow, answers, the readers and the daemon's
/// start, stop and status. Anything else is `USAGE`.
pub fn run_in_app(args: &[String], cwd: &std::path::Path) -> Result<Response> {
    let cli = parse_args(args)?;
    let allowed = match &cli.cmd {
        Some(
            Cmd::Ready(_)
            | Cmd::PullBack(_)
            | Cmd::Drop(_)
            | Cmd::Retry(_)
            | Cmd::Answer(_)
            | Cmd::Merge(_)
            | Cmd::Status(_)
            | Cmd::Log(_)
            | Cmd::Inbox(_)
            | Cmd::Findings(_)
            | Cmd::History(_)
            | Cmd::Stats(_)
            | Cmd::Threads(_)
            | Cmd::Queue
            | Cmd::Export(_)
            | Cmd::Start(_)
            | Cmd::Usage(_),
        ) => true,
        Some(Cmd::New(a)) => a.follow_up.is_some() && !a.open,
        Some(Cmd::Daemon(a)) => !matches!(a.action, DaemonAction::Run { .. }),
        _ => false,
    };
    if !allowed {
        return Err(HallError::usage(format!(
            "`hall {}` doesn't run inside the terminal app; run it in a terminal",
            args.join(" ")
        )));
    }
    dispatch(cli.cmd, cwd, Mode::Json)
}

/// `hall <args>` parsed, without the program name; a parse error is `USAGE`.
fn parse_args(args: &[String]) -> Result<Cli> {
    Cli::try_parse_from(std::iter::once("hall".to_string()).chain(args.iter().cloned())).map_err(
        |e| {
            let msg = e.to_string();
            HallError::usage(
                msg.lines()
                    .next()
                    .unwrap_or("bad arguments")
                    .trim_start_matches("error: ")
                    .to_string(),
            )
        },
    )
}

/// Whether the web app may run `hall <args>` for its page (ADR 0052). It
/// runs what a person does: the item flow, answers, the readers, settings,
/// budgets, the Library, the daemon and updates. Never the agents' and
/// hooks' commands, nothing that needs a terminal (`watch`, `trace
/// --follow`, `new --open`, `setup` but for one engine), and `update` only
/// from its usual source. Anything else is `USAGE`.
pub fn allowed_on_web(args: &[String]) -> Result<()> {
    let cli = parse_args(args)?;
    let named = |flag: &str| {
        args.iter()
            .any(|a| a == flag || a.starts_with(&format!("{flag}=")))
    };
    let allowed = match &cli.cmd {
        Some(
            Cmd::Doctor(_)
            | Cmd::Explain(_)
            | Cmd::Status(_)
            | Cmd::Log(_)
            | Cmd::Inbox(_)
            | Cmd::Ready(_)
            | Cmd::PullBack(_)
            | Cmd::Drop(_)
            | Cmd::Accept(_)
            | Cmd::Retry(_)
            | Cmd::Continue(_)
            | Cmd::Answer(_)
            | Cmd::Usage(_)
            | Cmd::Reindex(_)
            | Cmd::Help(_)
            | Cmd::Schema(_)
            | Cmd::Config(_)
            | Cmd::Findings(_)
            | Cmd::Merge(_)
            | Cmd::History(_)
            | Cmd::Stats(_)
            | Cmd::Threads(_)
            | Cmd::Queue
            | Cmd::Export(_)
            | Cmd::Budget(_)
            | Cmd::Notify(_)
            | Cmd::Library(_)
            | Cmd::Extensions(_)
            | Cmd::Start(_)
            | Cmd::Hud(_),
        ) => true,
        // By name, so a new action is reachable from the page only once
        // someone allows it here.
        Some(Cmd::Engines(a)) => matches!(
            a.action,
            None | Some(
                EnginesAction::List
                    | EnginesAction::Check { .. }
                    | EnginesAction::Roles
                    | EnginesAction::Key {
                        action: KeyAction::List
                    }
            )
        ),
        Some(Cmd::Setup(a)) => {
            let engine = matches!(
                a.target,
                Some(
                    SetupTarget::Claude
                        | SetupTarget::Antigravity
                        | SetupTarget::Codex
                        | SetupTarget::Gemini
                        | SetupTarget::OpenCode
                )
            );
            engine && !(a.statusline || a.force || a.interactive)
        }
        Some(Cmd::Plan(a)) => matches!(
            a.action,
            Some(PlanAction::Prioritize { .. })
                | Some(PlanAction::Apply { .. })
                | Some(PlanAction::Again { .. })
        ),
        Some(Cmd::Gazette(a)) => !a.open,
        Some(Cmd::New(a)) => !a.open,
        Some(Cmd::Adopt(a)) => a.pr.is_some(),
        Some(Cmd::Trace(a)) => !a.follow,
        Some(Cmd::Daemon(a)) => !matches!(a.action, DaemonAction::Run { .. }),
        Some(Cmd::Update(_)) => !named("--source") && !named("--branch"),
        Some(Cmd::Verify(a)) => a.status && !a.init && !a.run,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(HallError::usage(format!(
            "`hall {}` doesn't run from the web app; run it in a terminal",
            args.join(" ")
        )))
    }
}

/// What `hall` with no arguments opens.
#[derive(Debug, PartialEq)]
enum Door {
    Web,
    App,
    Status,
}

/// JSON off a terminal; on one, Welcome when it is there to greet (no
/// project yet, and a browser to show it), else the terminal app.
fn front_door(mode: Mode, greets: impl FnOnce() -> bool) -> Door {
    match mode {
        Mode::Json => Door::Status,
        Mode::Text if greets() => Door::Web,
        Mode::Text => Door::App,
    }
}

fn dispatch(cmd: Option<Cmd>, cwd: &std::path::Path, mode: Mode) -> Result<Response> {
    use commands::*;
    match cmd {
        None => match front_door(mode, crate::web::welcome::greets) {
            Door::Web => crate::web::web(cwd, WebArgs::default(), mode),
            Door::App => crate::tui::run(cwd),
            Door::Status => status::status(cwd, None, false, false, true),
        },
        Some(Cmd::Init(a)) => init::init(cwd, a, mode),
        Some(Cmd::Doctor(a)) => doctor::doctor(cwd, a),
        Some(Cmd::Engines(a)) => engines::engines(cwd, a),
        Some(Cmd::Explain(a)) => engines::explain(cwd, a),
        Some(Cmd::Mcp(a)) => crate::mcp::serve(cwd, a.list),
        Some(Cmd::New(a)) => new::new(cwd, a, mode),
        Some(Cmd::Plan(a)) => plan::plan(cwd, a),
        Some(Cmd::Start(a)) => start::start(cwd, a),
        Some(Cmd::Adopt(a)) => new::adopt(cwd, a),
        Some(Cmd::Status(a)) => status::status(cwd, a.id.as_deref(), a.all, a.open, false),
        Some(Cmd::Log(a)) => status::log(cwd, a),
        Some(Cmd::Inbox(a)) => status::inbox(cwd, a),
        Some(Cmd::Watch(a)) => watch::watch(cwd, a, mode),
        Some(Cmd::Trace(a)) => trace::trace(cwd, a, mode),
        Some(Cmd::Ready(a)) => flow::ready(cwd, a),
        Some(Cmd::PullBack(a)) => flow::pull_back(cwd, a),
        Some(Cmd::Drop(a)) => flow::drop(cwd, a),
        Some(Cmd::Accept(a)) => flow::accept(cwd, a),
        Some(Cmd::Retry(a)) => flow::retry(cwd, a),
        Some(Cmd::Continue(a)) => flow::continue_item(cwd, a, mode),
        Some(Cmd::ProposeReady(a)) => flow::propose_ready(cwd, a),
        Some(Cmd::Ask(a)) => ask::ask(cwd, a),
        Some(Cmd::Answer(a)) => ask::answer(cwd, a),
        Some(Cmd::Usage(a)) => status::usage(cwd, a),
        Some(Cmd::Reindex(a)) => status::reindex(cwd, a.force),
        Some(Cmd::Help(a)) => meta::help(a, mode),
        Some(Cmd::Schema(a)) => meta::schema(a),
        Some(Cmd::Hook(a)) => crate::hooks::run(a.event, a.engine, cwd),
        Some(Cmd::Setup(a)) => setup::setup(cwd, a, mode),
        Some(Cmd::Config(a)) => config::config(cwd, a),
        Some(Cmd::Update(a)) => update::update(cwd, a),
        Some(Cmd::Daemon(a)) => daemon::daemon(cwd, a),
        Some(Cmd::Project(a)) => project::project(cwd, a),
        Some(Cmd::Next(a)) => next::next(cwd, a),
        Some(Cmd::Findings(a)) => review::findings(cwd, a),
        Some(Cmd::Fixed(a)) => fix::fixed(cwd, a),
        Some(Cmd::Verdict(a)) => review::verdict(cwd, a),
        Some(Cmd::Merge(a)) => merge::merge(cwd, a),
        Some(Cmd::History(a)) => record::history(cwd, a),
        Some(Cmd::Stats(a)) => stats::stats(cwd, a),
        Some(Cmd::Eval(a)) => eval::eval(cwd, a),
        Some(Cmd::Bench(a)) => crate::bench::bench(cwd, a),
        Some(Cmd::Queue) => queue::queue(cwd),
        Some(Cmd::Export(a)) => record::export(cwd, a),
        Some(Cmd::Budget(a)) => budget::budget(cwd, a),
        Some(Cmd::Notify(a)) => notify::notify(cwd, a),
        Some(Cmd::Statusline) => notify::statusline(cwd),
        Some(Cmd::Library(a)) => library::library(cwd, a),
        Some(Cmd::Extensions(a)) => extensions::extensions(cwd, a),
        Some(Cmd::Hud(a)) => hud::hud(cwd, a),
        Some(Cmd::Web(a)) => crate::web::web(cwd, a, mode),
        Some(Cmd::Ps(a)) => ps::ps(a),
        Some(Cmd::Kill(a)) => ps::kill(a),
        Some(Cmd::Threads(a)) => threads::threads(cwd, a),
        Some(Cmd::Gazette(a)) => gazette::gazette(cwd, a),
        Some(Cmd::Attach(a)) => gazette::attach(cwd, a),
        Some(Cmd::Spec(a)) => spec::run(cwd, a),
        Some(Cmd::Verify(a)) => verify::run(cwd, a),
    }
}

#[cfg(test)]
mod web_tests {
    use super::{Door, Mode, allowed_on_web, front_door};

    #[test]
    fn a_bare_hall_opens_welcome_only_on_a_terminal() {
        assert_eq!(front_door(Mode::Text, || true), Door::Web);
        assert_eq!(front_door(Mode::Text, || false), Door::App);
        assert_eq!(front_door(Mode::Json, || true), Door::Status);
    }

    fn ok(args: &[&str]) -> bool {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        allowed_on_web(&a).is_ok()
    }

    #[test]
    fn the_web_refuses_updates_from_another_source() {
        assert!(!ok(&["update", "--branch", "x"]));
        assert!(!ok(&["update", "--source=x"]));
        assert!(!ok(&["update", "--source", "x"]));
        assert!(ok(&["update"]));
        assert!(ok(&["update", "--check"]));
        assert!(ok(&["adopt", "--pr", "7"]));
        assert!(ok(&["new", "x"]));
    }

    #[test]
    fn the_web_starts_orders_applies_and_replans_but_creates_no_plan() {
        assert!(ok(&["start", "H-0001"]));
        assert!(ok(&["plan", "prioritize", "H-0001", "now"]));
        assert!(ok(&["plan", "apply", "P-1"]));
        assert!(ok(&["plan", "again", "P-1"]));
        assert!(!ok(&["plan", "x"]));
        assert!(!ok(&["plan", "P-1"]));
        assert!(!ok(&["plan", "--open"]));
        let dir = std::env::temp_dir();
        let args = ["start".to_string(), "H-0001".to_string()];
        if let Err(e) = super::run_in_app(&args, &dir) {
            assert_ne!(e.code, crate::error::ErrorCode::Usage, "{}", e.message);
        }
    }

    #[test]
    fn the_web_and_the_app_may_run_stats() {
        assert!(ok(&["stats"]));
        assert!(ok(&["stats", "--since", "30d"]));
        assert!(ok(&["stats", "--all"]));
        // Allowed in the terminal app too: the failure is not USAGE.
        let dir = std::env::temp_dir();
        let e = super::run_in_app(&["stats".to_string()], &dir);
        if let Err(e) = e {
            assert_ne!(e.code, crate::error::ErrorCode::Usage, "{}", e.message);
        }
    }

    #[test]
    fn the_web_and_the_app_read_threads() {
        assert!(ok(&["threads"]));
        assert!(ok(&["threads", "H-0001/F1"]));
        assert!(ok(&["threads", "--status", "open"]));
        let dir = std::env::temp_dir();
        if let Err(e) = super::run_in_app(&["threads".to_string()], &dir) {
            assert_ne!(e.code, crate::error::ErrorCode::Usage, "{}", e.message);
        }
    }

    #[test]
    fn the_web_reads_the_gazette_but_attaches_nothing() {
        assert!(ok(&["gazette", "H-0001", "--html"]));
        assert!(ok(&["gazette", "--list"]));
        assert!(!ok(&["gazette", "H-0001", "--open"]));
        assert!(!ok(&["attach", "shot.png", "--item", "H-0001"]));
    }

    #[test]
    fn the_web_only_allows_verify_status() {
        assert!(ok(&["verify", "--status"]));
        assert!(!ok(&["verify"]));
        assert!(!ok(&["verify", "--run"]));
        assert!(!ok(&["verify", "--init"]));
    }
}
