//! Planning a request (ADR 0024, 0068): the Product Manager writes its
//! story (a title, acceptance criteria, a priority), then the Lead decides,
//! against the board of open items, how it gets built: a new item (split
//! into parallel parts or not), folded into an open item (`merge`), a
//! follow-up to one, or a duplicate of one. Both are short read-only runs
//! with schema-checked answers, booked to the Front Desk (`intake`).
//!
//! Planning is an optimisation, never a requirement, so it **fails open**: a
//! missing `claude`, a blocked budget, a failed run, or a decision Hallmark's
//! checks refuse all mean "one new item", with the reason in the reply. A
//! failed Product Manager run only means the item has no criteria.

use std::path::Path;

use globset::{GlobBuilder, GlobMatcher};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::board::Card;
use crate::config::Role;
use crate::item::{ItemId, State};
use crate::output::clip;
use crate::plans::{Asked, Planned, RawStep, Step};
use crate::repo::Repo;
use crate::runner::{self, Failure, Metered};

/// One independent part of a split request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub title: String,
    /// A self-contained request for whoever builds this part.
    pub request: String,
    /// Repository-relative files, directories or globs it touches.
    #[serde(default)]
    pub paths: Vec<String>,
}

/// What the Lead returned (`plugin/schemas/plan.json`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawPlan {
    #[serde(default)]
    pub decision: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub parallel: bool,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub estimate_lines: u64,
}

/// What the Product Manager returned (`plugin/schemas/story.json`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawStory {
    /// The brief's words for it (`plugin/schemas/brief.json` only).
    #[serde(default)]
    pub request: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub criteria: Vec<String>,
    #[serde(default)]
    pub priority: String,
    #[serde(default)]
    pub duplicate_of: String,
    #[serde(default)]
    pub reason: String,
    /// What only the person can decide; empty when nothing is.
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub default: String,
}

impl RawStory {
    /// The question, with 2 to 4 options or none, and a default that is one
    /// of them. It gets its ID when the plan is recorded.
    fn question(&self) -> Option<Asked> {
        let text = clip(self.question.trim(), 400);
        if text.is_empty() {
            return None;
        }
        let mut options: Vec<String> = Vec::new();
        for o in self
            .options
            .iter()
            .map(|o| o.trim())
            .filter(|o| !o.is_empty())
        {
            if !options.iter().any(|x| x.eq_ignore_ascii_case(o)) {
                options.push(o.to_string());
            }
        }
        if !(2..=4).contains(&options.len()) {
            options.clear();
        }
        let default = Some(self.default.trim())
            .filter(|d| !d.is_empty())
            .filter(|d| options.is_empty() || options.iter().any(|o| o == d))
            .map(String::from);
        Some(Asked {
            qid: String::new(),
            text,
            options,
            default,
            answer: None,
        })
    }
}

/// The Product Manager's story, after Hallmark cleaned it up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Story {
    pub title: String,
    /// The acceptance criteria: what done means.
    pub criteria: Vec<String>,
    /// `now`, `next` or `later`.
    pub priority: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// An open item the Product Manager thinks covers it already (a hint
    /// for the Lead).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<ItemId>,
}

impl Story {
    /// Trims, drops empty criteria, caps them at 7 and the title at 72
    /// characters; an unknown priority is `next`.
    pub fn from_raw(raw: RawStory) -> Story {
        let criteria: Vec<String> = raw
            .criteria
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .take(7)
            .collect();
        let priority = match raw.priority.trim() {
            p @ ("now" | "next" | "later") => p.to_string(),
            _ => "next".to_string(),
        };
        Story {
            title: clip(raw.title.trim(), 72),
            criteria,
            priority,
            reason: raw.reason.trim().to_string(),
            duplicate_of: raw.duplicate_of.trim().parse().ok(),
        }
    }
}

/// How the request is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// A new item, split into parallel parts or not.
    New,
    /// Added to an open item's scope.
    Merge,
    /// A new item that builds on an open item.
    FollowUp,
    /// Already covered by an item; nothing is created.
    Duplicate,
}

impl Decision {
    /// The Lead's word for it; an empty one is `new`.
    pub fn parse(s: &str) -> Option<Decision> {
        match s.trim() {
            "" | "new" => Some(Decision::New),
            "merge" => Some(Decision::Merge),
            "follow_up" => Some(Decision::FollowUp),
            "duplicate" => Some(Decision::Duplicate),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Decision::New => "new",
            Decision::Merge => "merge",
            Decision::FollowUp => "follow_up",
            Decision::Duplicate => "duplicate",
        }
    }
}

/// The plan, after Hallmark checked it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Plan {
    /// True when the Lead ran (even a run that failed).
    pub ran: bool,
    pub decision: Decision,
    /// The item a merge, follow-up or duplicate names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<ItemId>,
    /// True when the request is built as parallel parts.
    pub parallel: bool,
    /// Why this decision, or why it fell back to one new item.
    pub reason: String,
    /// The parts, when parallel.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    /// The Product Manager's story, when that run succeeded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub story: Option<Story>,
    /// The Lead's estimate of the changed lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate_lines: Option<u64>,
}

impl Plan {
    pub fn single(ran: bool, reason: impl Into<String>) -> Plan {
        Plan {
            ran,
            decision: Decision::New,
            target: None,
            parallel: false,
            reason: reason.into(),
            parts: Vec::new(),
            story: None,
            estimate_lines: None,
        }
    }

    /// The story's acceptance criteria, or none.
    pub fn criteria(&self) -> Vec<String> {
        self.story
            .as_ref()
            .map(|s| s.criteria.clone())
            .unwrap_or_default()
    }
}

/// A plan and the runs it came from: each run's stream-json and end line,
/// kept as `runs/<stamp>-<role>.jsonl` once an item holds the plan (the runs
/// had no item to stream into, ADR 0041).
#[derive(Debug, Clone)]
pub struct Outcome {
    pub plan: Plan,
    /// (`pm` or `intake`, the run's text), in the order they ran.
    pub raw: Vec<(String, String)>,
    /// Why a run gave no usable answer. The plan above still stands: it fell
    /// back to one new item, or has no story.
    pub failed: Option<String>,
    /// No further planning run can start for now (a budget cap, Claude's
    /// limit, no `claude`).
    pub stopped: bool,
    /// The model that answered, and what the runs cost at list prices.
    pub model: Option<String>,
    pub cost_usd: f64,
}

/// What a request is planned against. `hall new` plans against the
/// repository and its open items; the planner's eval (ADR 0087) against a
/// made-up project and board.
pub struct Against<'a> {
    /// The project the planners read: their working directory and the map.
    pub root: &'a Path,
    /// Where the map's CLAUDE.md / AGENTS.md headings are read from.
    pub rev: &'a str,
    /// Its name, as the prompts give it.
    pub project: &'a str,
    /// Its open items.
    pub board: Vec<Card>,
    pub max_lines: u64,
    pub security: &'a [String],
    /// Whether an item exists at all (a duplicate may name a closed one).
    pub exists: &'a dyn Fn(ItemId) -> bool,
    /// Books the runs to this role instead of `pm` and `intake`.
    pub book_to: Option<&'a str>,
}

/// What the caller asks of the plan.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    /// Only a new item: no board, no merge, follow-up or duplicate.
    pub no_merge: bool,
}

/// True when the repo's configured intake engine can run (or `HALL_RUNNER=fake:`).
pub fn runner_available_for(repo: &Repo) -> bool {
    if std::env::var("HALL_RUNNER").is_ok_and(|v| v.starts_with("fake:")) {
        return true;
    }
    let resolved = crate::engine::resolve_role(&repo.config, Role::Intake);
    crate::engine::is_available(&resolved.engine, &repo.config)
}

/// True when a model run can start at all: the fake runner, or a `claude`
/// binary that exists. Without one, `hall new` doesn't wait for a run that
/// can only fail.
pub fn runner_available() -> bool {
    if std::env::var("HALL_RUNNER").is_ok_and(|v| v.starts_with("fake:")) {
        return true;
    }
    let bin = crate::config::Tool::Claude.command();
    let p = Path::new(&bin);
    if p.is_absolute() || p.components().count() > 1 {
        p.is_file()
    } else {
        crate::gh::which(&bin).is_some()
    }
}

/// What one planning run gave.
enum Ran {
    Answered(serde_json::Value),
    /// It ran and failed, or answered nothing usable: the reason, and the
    /// `[budget.intake]` setting that stopped it, when one did.
    Failed(String, Option<&'static str>),
    /// It hit Claude's usage limit: the reason, and whether the loop was
    /// paused. The next run would hit it too.
    Limited(String, bool),
    /// It never started (the budget, no runner): the reason. The next run
    /// wouldn't start either.
    Skipped(String),
}

/// One planning run: agent `agent`, run role `role` (the fake runner's key
/// and the usage row's role; both bill the `intake` budget), on `model`,
/// answering through `schema`.
#[allow(clippy::too_many_arguments)]
fn run(
    repo: &Repo,
    on: &Against,
    role: &str,
    agent: &str,
    schema: &str,
    model: &str,
    prompt: String,
    out: &mut Outcome,
) -> Ran {
    let who = if role == "pm" {
        "the Product Manager"
    } else {
        "the Lead"
    };
    let mut req = match runner::request(repo, Role::Intake, Some(agent), prompt, on.root) {
        Ok(r) => r,
        Err(e) => return Ran::Skipped(format!("{who} could not start: {}", e.message)),
    };
    req.role = on.book_to.unwrap_or(role).to_string();
    // The run is booked to the room whose cap it is checked against.
    if let Some(r) = on.book_to.and_then(crate::budget::role_of) {
        req.room = r.room().into();
    }
    let (eng_ov, bare_model) = crate::engine::parse_model_spec(model, &repo.config);
    if let Some(e) = eng_ov {
        req.engine = (e != "claude").then_some(e);
    }
    req.model = Some(bare_model);
    req.json_schema = Some(crate::plugin::file(schema).into());
    req.allowed_tools = ["Read", "Grep", "Glob", "StructuredOutput"]
        .map(String::from)
        .to_vec();
    let runner = runner::from_env();
    match runner::run_metered(repo, runner.as_ref(), None, &req) {
        Ok(Metered::Done(o)) => {
            out.raw.push((role.to_string(), o.stream_text()));
            out.spent(&o);
            match o.structured() {
                Some(v) => Ran::Answered(v.clone()),
                None => Ran::Failed(format!("{who} returned no answer"), None),
            }
        }
        Ok(Metered::Failed {
            outcome, failure, ..
        }) => {
            out.raw.push((role.to_string(), outcome.stream_text()));
            out.spent(&outcome);
            let reason = format!("{who}'s run failed: {}", failure.describe());
            if let Failure::RateLimited { until } = &failure {
                // Pause the loop like any other limit hit, so the inbox and
                // notifications say so; the plan isn't retried by itself.
                let now = jiff::Timestamp::now();
                let began = crate::daemon::state::update(|s| {
                    crate::daemon::pause::begin(
                        s,
                        &repo.name,
                        "Claude's usage limit was hit (Front Desk)",
                        *until,
                        std::slice::from_ref(&repo.hall),
                        now,
                    )
                });
                return Ran::Limited(reason, matches!(began, Ok(Ok(_))));
            }
            // The engine will be back: not a failed try.
            if let Failure::CoolingDown { .. } = &failure {
                return Ran::Limited(reason, false);
            }
            let setting = match failure {
                Failure::Budget => Some("intake.max_usd=<usd>"),
                Failure::Timeout => Some("intake.timeout=<duration>"),
                _ => None,
            };
            Ran::Failed(reason, setting)
        }
        Ok(Metered::Blocked(stop)) => Ran::Skipped(format!("{who} did not run: {}", stop.reason)),
        Ok(Metered::Resting(rest)) => {
            Ran::Limited(format!("{who} did not run: {}", rest.reason), false)
        }
        Err(e) => Ran::Skipped(format!("{who} could not run: {}", e.message)),
    }
}

/// Plans a request: the Product Manager's story, then the Lead's decision.
/// Never fails: anything that goes wrong means one new item, and the reason
/// says why.
pub fn plan(repo: &Repo, request: &str, opts: Opts) -> Outcome {
    if !runner_available_for(repo) {
        let why = no_runner_reason(repo);
        return Outcome::new(Plan::single(false, why.clone())).stop(&why);
    }
    let known = |id: ItemId| repo.hall.item_events(id).is_file();
    let base = crate::assayer::checkout_base(repo);
    let on = Against {
        root: &base.path,
        rev: &base.rev,
        project: &repo.name,
        board: crate::board::open(repo),
        max_lines: repo.config.intake.max_item_lines as u64,
        security: &repo.config.security_review,
        exists: &known,
        book_to: None,
    };
    let mut out = plan_against(repo, request, opts, &on);
    if let Some(why) = base.notice() {
        out.plan.reason.push_str(&format!(" ({why})"));
    }
    out
}

const NO_CLAUDE: &str = "the Front Desk did not run: claude was not found";

fn no_runner_reason(repo: &Repo) -> String {
    let eng = crate::engine::resolve_role(&repo.config, Role::Intake).engine;
    if eng == "claude" {
        NO_CLAUDE.to_string()
    } else {
        format!("the Front Desk did not run: engine `{eng}` is unavailable")
    }
}

/// [`plan`] against any project and board. `repo` gives the settings and
/// takes the usage.
pub fn plan_against(repo: &Repo, request: &str, opts: Opts, on: &Against) -> Outcome {
    let why = no_runner_reason(repo);
    let mut out = Outcome::new(Plan::single(false, why.clone()));
    if !runner_available_for(repo) {
        return out.stop(&why);
    }
    let has_open = !on.board.is_empty();
    let board: &[Card] = if opts.no_merge { &[] } else { &on.board };
    // The fast path: nothing else is open, so there is nothing to plan
    // against.
    let model = if has_open {
        intake_model(repo)
    } else {
        fast_model(repo)
    };
    let board_text = if opts.no_merge && has_open {
        "The board is not shown: the person asked for a new item.\n".to_string()
    } else {
        crate::board::render(board)
    };

    let story = match run(
        repo,
        on,
        "pm",
        "pm",
        "schemas/story.json",
        &model,
        pm_prompt(on.project, request, &board_text),
        &mut out,
    ) {
        Ran::Answered(v) => match serde_json::from_value::<RawStory>(v) {
            Ok(r) => Some(Story::from_raw(r)),
            Err(e) => {
                out.failed = Some(format!("the story was unreadable ({e})"));
                None
            }
        },
        // Without a story the item has no criteria; the Lead still plans.
        Ran::Failed(reason, _) => {
            out.failed = Some(reason);
            None
        }
        // The Lead would stop the same way.
        Ran::Limited(reason, paused) => {
            let reason = limited(on, reason, paused);
            out.plan = Plan::single(true, reason.clone());
            return out.stop(&reason);
        }
        Ran::Skipped(reason) => {
            out.plan = Plan::single(false, reason.clone());
            return out.stop(&reason);
        }
    };

    let max = max_parts(repo);
    let map = repo_map(on.root, on.rev);
    let mut prompt = prompt(on.project, request, &map, max);
    prompt.push_str(&lead_context(
        story.as_ref(),
        &board_text,
        on.max_lines,
        opts,
    ));
    // Extensions turned on for the planner (ADR 0038).
    if let Some(x) =
        crate::extensions::prompt(&repo.config.extensions, crate::extensions::Role::Planner)
    {
        prompt.push_str(&format!("\n{x}"));
    }
    let mut estimate = None;
    let mut plan = match run(
        repo,
        on,
        "intake",
        "intake",
        "schemas/plan.json",
        &model,
        prompt,
        &mut out,
    ) {
        Ran::Answered(v) => match serde_json::from_value::<RawPlan>(v) {
            Ok(r) => {
                let checks = Checks {
                    board,
                    max_lines: on.max_lines,
                    security: on.security,
                    no_merge: opts.no_merge,
                    exists: on.exists,
                };
                estimate = (r.estimate_lines > 0).then_some(r.estimate_lines);
                decide(r, max, &checks)
            }
            Err(e) => {
                let reason = format!("the plan was unreadable ({e})");
                out.failed = Some(reason.clone());
                Plan::single(true, reason)
            }
        },
        Ran::Failed(reason, _) => {
            out.failed = Some(reason.clone());
            Plan::single(true, reason)
        }
        Ran::Limited(reason, paused) => {
            let reason = limited(on, reason, paused);
            out = out.stop(&reason);
            Plan::single(true, reason)
        }
        Ran::Skipped(reason) => {
            out = out.stop(&reason);
            Plan::single(false, reason)
        }
    };
    plan.story = story;
    plan.estimate_lines = estimate;
    out.plan = plan;
    out
}

/// A limit hit's reason for `hall new`, which leaves one item behind.
fn limited(on: &Against, reason: String, paused: bool) -> String {
    if !paused || on.book_to.is_some() {
        return reason;
    }
    format!(
        "{reason}; the request stays one item: to plan it again, `hall drop` it and run \
         `hall new` again after the reset"
    )
}

impl Outcome {
    fn new(plan: Plan) -> Outcome {
        Outcome {
            plan,
            raw: Vec::new(),
            failed: None,
            stopped: false,
            model: None,
            cost_usd: 0.0,
        }
    }

    /// Nothing more can run for now, because of `reason`.
    fn stop(mut self, reason: &str) -> Outcome {
        self.failed = Some(reason.to_string());
        self.stopped = true;
        self
    }

    /// Adds one run's cost, and the model that did most of it.
    fn spent(&mut self, o: &runner::RunOutcome) {
        let Some(r) = &o.result else { return };
        self.cost_usd += r.total_cost_usd.unwrap_or(0.0);
        self.model = r.main_model().or(self.model.take());
    }
}

/// Why a list wasn't planned.
pub struct ListStop {
    pub error: crate::error::HallError,
    /// The reason alone, without what to do about it.
    pub why: String,
    /// A cap or Claude's limit stopped it: it can go on later as it is.
    pub limited: bool,
    /// What the runs before the stop cost, at list prices.
    pub cost_usd: f64,
}

/// What a list is planned from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Requests, one story each. The Product Manager may hold a story with a
    /// question for the person.
    Requests,
    /// The held requests of a plan, with the answers in them: it asks
    /// nothing more.
    Answers,
    /// A new project's brief, alone in the list: the Product Manager finds
    /// the stories in it, and may ask. They all come after the foundation,
    /// which Hallmark writes itself.
    Brief,
}

/// The number of a brief's foundation story.
pub const FOUNDATION: u32 = 1;

/// The first story of a brief's plan: what every other one is built on. Its
/// request is the brief, so a stack the brief names is in it word for word.
fn foundation(brief: &str) -> Planned {
    let criteria = [
        "It is set up on the stack the brief names or, when the brief names none, on the \
         simplest one that suits it",
        "One command, written in the README, starts it from a fresh checkout",
        "One command, written in the README, runs its tests, and at least one test passes",
        "It has none of the product's features yet",
    ];
    Planned {
        n: FOUNDATION,
        request: format!(
            "Set up this project's foundation: its stack, something that starts, and its tests. \
             Build none of the product yet: each feature is an item of its own. The brief the \
             stack has to suit:\n\n{}",
            brief.trim()
        ),
        question: None,
        story: Story {
            title: "Set up the project's foundation".into(),
            criteria: criteria.map(String::from).into(),
            priority: "now".into(),
            reason: "Everything else is built on it.".into(),
            duplicate_of: None,
        },
    }
}

/// At most this many questions per plan: the PM can't ask about everything.
pub const MAX_QUESTIONS: usize = 5;

/// A list's run that gave no answer.
struct Unanswered {
    code: crate::error::ErrorCode,
    why: String,
    /// The `[budget.intake]` setting that stopped it, when one did.
    setting: Option<&'static str>,
    /// Claude's usage limit stopped it.
    limit: bool,
}

/// A list of requests, planned: the stories, the checked decisions, what the
/// checks changed, and the runs.
pub struct ListOutcome {
    pub stories: Vec<Planned>,
    pub decisions: Vec<Step>,
    pub changed: Vec<String>,
    /// Set when the slicing run gave no answer: the plan stands, whole.
    pub unsliced: Option<Unsliced>,
    pub raw: Vec<(String, String)>,
    /// What the runs cost, at list prices.
    pub cost_usd: f64,
    /// The model that answered.
    pub model: Option<String>,
}

/// Why a slicing run gave no answer.
pub struct Unsliced {
    pub why: String,
    /// A cap or Claude's limit stopped it.
    pub limited: bool,
}

/// Plans a list (ADR 0068): the Product Manager once over every request,
/// then the Lead once over the stories. Unlike [`plan`] it doesn't fail
/// open: a list with no plan has nothing to fall back to, so a run that
/// fails or can't start is an error.
///
/// `from` says what the requests are.
pub fn plan_list(
    repo: &Repo,
    requests: &[String],
    from: Source,
) -> std::result::Result<ListOutcome, ListStop> {
    let known = |id: ItemId| repo.hall.item_events(id).is_file();
    let base = crate::assayer::checkout_base(repo);
    let on = Against {
        root: &base.path,
        rev: &base.rev,
        project: &repo.name,
        board: crate::board::open(repo),
        max_lines: repo.config.intake.max_item_lines as u64,
        security: &repo.config.security_review,
        exists: &known,
        book_to: None,
    };
    let mut made = list_against(repo, requests, from, &on)?;
    made.changed.extend(base.notice());
    Ok(made)
}

/// [`plan_list`] against `on`.
pub fn list_against(
    repo: &Repo,
    requests: &[String],
    from: Source,
    on: &Against,
) -> std::result::Result<ListOutcome, ListStop> {
    let mut limited = false;
    let mut out = Outcome::new(Plan::single(false, NO_CLAUDE));
    let mut why = None;
    list(repo, requests, from, on, &mut limited, &mut why, &mut out).map_err(|error| ListStop {
        why: why.unwrap_or_else(|| error.message.clone()),
        error,
        limited,
        cost_usd: out.cost_usd,
    })
}

fn list(
    repo: &Repo,
    requests: &[String],
    from: Source,
    on: &Against,
    limited: &mut bool,
    why: &mut Option<String>,
    out: &mut Outcome,
) -> crate::error::Result<ListOutcome> {
    use crate::commands::plan::failed;
    use crate::error::ErrorCode;
    const AGAIN: &str = "hall plan \"<request>\" \"<request>\"";
    let brief = from == Source::Brief;
    let ask_person = from != Source::Answers;
    let failed = |code, why: &str| match from {
        Source::Requests | Source::Brief => failed(code, why),
        // The plan exists already, and stays as it is.
        Source::Answers => crate::error::HallError::new(code, why).next(match code {
            ErrorCode::BudgetExceeded => vec!["hall budget"],
            _ => vec!["hall doctor"],
        }),
    };
    if !runner_available_for(repo) {
        let eng = crate::engine::resolve_role(&repo.config, Role::Intake).engine;
        let (code, msg) = if eng == "claude" {
            (ErrorCode::CommandFailed, "claude was not found".to_string())
        } else {
            (
                ErrorCode::EngineUnavailable,
                format!("engine `{eng}` is not installed or configured"),
            )
        };
        return Err(failed(code, &msg));
    }
    let board_text = crate::board::render(&on.board);
    // The fast path is for one request with nothing open, as in `plan`.
    let model = if on.board.is_empty() && requests.len() == 1 && !brief {
        fast_model(repo)
    } else {
        intake_model(repo)
    };
    let max_lines = on.max_lines;
    // Why a run gave no answer, bare: what it means depends on the run.
    let mut ask = |role: &str, schema: &str, prompt: String| {
        let no = |code, why, setting, limit| Unanswered {
            code,
            why,
            setting,
            limit,
        };
        crate::budget::check(repo, None, on.book_to.unwrap_or(role))
            .map_err(|stop| no(ErrorCode::BudgetExceeded, stop.reason, None, false))?;
        match run(repo, on, role, role, schema, &model, prompt, out) {
            Ran::Answered(v) => Ok(v),
            Ran::Limited(why, _) => Err(no(ErrorCode::RunFailed, why, None, true)),
            Ran::Failed(why, setting) => Err(no(ErrorCode::RunFailed, why, setting, false)),
            Ran::Skipped(why) => Err(no(ErrorCode::RunFailed, why, None, false)),
        }
    };
    // The list has no plan without this run.
    let mut stop = |u: Unanswered| {
        *limited |= u.limit || u.code == ErrorCode::BudgetExceeded;
        *why = Some(u.why.clone());
        if u.limit {
            let (then, next) = match from {
                Source::Requests => (
                    "run `hall plan` again after the reset",
                    vec![AGAIN, "hall inbox"],
                ),
                Source::Brief => ("plan it again after the reset", vec!["hall inbox"]),
                Source::Answers => (
                    "your answers stay; run `hall plan again` for it after the reset",
                    vec!["hall inbox"],
                ),
            };
            return failed(u.code, &format!("{}; {then}", u.why)).next(next);
        }
        let Some(setting) = u.setting else {
            return failed(u.code, &u.why);
        };
        let mut next = vec![format!("hall budget --set {setting}")];
        if from == Source::Requests {
            next.push(AGAIN.into());
        }
        failed(u.code, &u.why).next(next)
    };

    #[derive(Deserialize)]
    struct Stories {
        stories: Vec<RawStory>,
    }
    #[derive(Deserialize)]
    struct Decisions {
        decisions: Vec<RawStep>,
    }
    let (schema, prompt) = match from {
        Source::Brief => (
            "schemas/brief.json",
            pm_brief_prompt(on.project, &requests.concat(), &board_text),
        ),
        _ => (
            "schemas/stories.json",
            pm_list_prompt(on.project, requests, &board_text, ask_person),
        ),
    };
    let v = ask("pm", schema, prompt).map_err(&mut stop)?;
    let got: Stories = serde_json::from_value(v).map_err(|e| {
        failed(
            ErrorCode::RunFailed,
            &format!("the stories were unreadable ({e})"),
        )
    })?;
    if brief && got.stories.is_empty() {
        return Err(failed(
            ErrorCode::RunFailed,
            "the Product Manager found no story in the brief",
        ));
    }
    if !brief && got.stories.len() != requests.len() {
        return Err(failed(
            ErrorCode::RunFailed,
            &format!(
                "the Product Manager wrote {} stories for {} requests",
                got.stories.len(),
                requests.len()
            ),
        ));
    }
    let mut asked = 0;
    let mut dropped: Vec<String> = Vec::new();
    let mut stories: Vec<Planned> = Vec::new();
    if brief {
        stories.push(foundation(&requests.concat()));
    }
    let before = stories.len();
    for (i, s) in got.stories.into_iter().enumerate() {
        let n = (before + i) as u32 + 1;
        let request = match brief {
            false => requests[i].clone(),
            // Its words from the brief, or at least its title.
            true => [&s.request, &s.title]
                .map(|t| t.trim())
                .into_iter()
                .find(|t| !t.is_empty())
                .unwrap_or_default()
                .to_string(),
        };
        let mut question = s.question();
        // Asked once: a second question would hold the story for good.
        if !ask_person && let Some(q) = question.take() {
            dropped.push(format!(
                "\"{}\" was asked about again and planned without that answer, so check its \
                 criteria: {}",
                clip(s.title.trim(), 72),
                q.text
            ));
        }
        asked += usize::from(question.is_some());
        if asked > MAX_QUESTIONS
            && let Some(q) = question.take()
        {
            dropped.push(format!(
                "story {n} was planned without its question, over the {MAX_QUESTIONS} a plan \
                 may ask: {}",
                q.text
            ));
        }
        stories.push(Planned {
            n,
            request,
            question,
            story: Story::from_raw(s),
        });
    }
    let held: Vec<u32> = stories
        .iter()
        .filter(|s| s.question.is_some())
        .map(|s| s.n)
        .collect();
    let checks = Checks {
        board: &on.board,
        max_lines,
        security: on.security,
        // Work already under way can't wait for the foundation.
        no_merge: brief,
        exists: on.exists,
    };
    let titles: Vec<&str> = stories.iter().map(|s| s.story.title.as_str()).collect();
    // Nothing to plan until the answers are in: no Lead.
    if held.len() + before == stories.len() {
        let mut raw = crate::plans::set_aside(Vec::new(), &held);
        if brief {
            raw = crate::plans::lay_foundation(raw);
        }
        let (mut decisions, mut changed) = crate::plans::check(raw, &titles, &checks);
        if brief {
            crate::plans::foundation_first(&mut decisions);
        }
        changed.extend(dropped);
        return Ok(ListOutcome {
            stories,
            decisions,
            changed,
            unsliced: None,
            raw: std::mem::take(&mut out.raw),
            cost_usd: out.cost_usd,
            model: out.model.take(),
        });
    }

    let map = repo_map(on.root, on.rev);
    let mut prompt = list_prompt(on.project, &stories, &map, &board_text, max_lines);
    if brief {
        prompt.push_str(&format!(
            "\nThis is a new project. Story {FOUNDATION} is its foundation, which is planned \
             already: leave it out of your decisions. All the others are built after it, on the \
             stack it sets up.\n"
        ));
    }
    if let Some(x) =
        crate::extensions::prompt(&repo.config.extensions, crate::extensions::Role::Planner)
    {
        prompt.push_str(&format!("\n{x}"));
    }
    let v = ask("intake", "schemas/decisions.json", prompt).map_err(&mut stop)?;
    let got: Decisions = serde_json::from_value(v).map_err(|e| {
        failed(
            ErrorCode::RunFailed,
            &format!("the decisions were unreadable ({e})"),
        )
    })?;
    let mut raw = crate::plans::set_aside(got.decisions, &held);
    if brief {
        raw = crate::plans::lay_foundation(raw);
    }
    let (mut decisions, mut changed) = crate::plans::check(raw, &titles, &checks);
    let mut unsliced = None;
    let large = crate::slices::too_large(&decisions, &stories, max_lines);
    if !large.is_empty() {
        let mut prompt = crate::slices::prompt(
            &whose(on.project),
            &large,
            &decisions,
            &stories,
            &map,
            &checks,
        );
        if let Some(x) = crate::extensions::slicing(&repo.config.extensions) {
            prompt.push_str(&format!("\n{x}"));
        }
        // The plan stands without it: a run that fails leaves them whole.
        let answer = ask("intake", "schemas/slices.json", prompt)
            .map_err(|u| {
                unsliced = Some(Unsliced {
                    why: u.why.clone(),
                    limited: u.limit || u.code == ErrorCode::BudgetExceeded,
                });
                match u.setting {
                    Some(s) => format!("{}; `hall budget --set {s}` raises the cap", u.why),
                    None => u.why,
                }
            })
            .and_then(|v| {
                serde_json::from_value(v).map_err(|e| {
                    let why = format!("the slices were unreadable ({e})");
                    unsliced = Some(Unsliced {
                        why: why.clone(),
                        limited: false,
                    });
                    why
                })
            });
        let whole;
        (decisions, whole) = crate::slices::cut(decisions, &stories, &large, answer, &checks);
        changed.extend(whole);
    }
    if brief {
        crate::plans::foundation_first(&mut decisions);
    }
    changed.extend(dropped);
    Ok(ListOutcome {
        stories,
        decisions,
        changed,
        unsliced,
        raw: std::mem::take(&mut out.raw),
        cost_usd: out.cost_usd,
        model: out.model.take(),
    })
}

/// The Product Manager's prompt for a list.
pub fn pm_list_prompt(project: &str, requests: &[String], board: &str, ask: bool) -> String {
    let mut s = format!(
        "Write one story for each of these {} requests, in their order.\n\n{}",
        requests.len(),
        whose(project)
    );
    for (n, r) in (1..).zip(requests) {
        s.push_str(&format!(
            "<request n=\"{n}\">\n{}\n</request>\n\n",
            r.trim()
        ));
    }
    s.push_str(&format!(
        "The items already open, for duplicates and context:\n\n<board>\n{board}</board>\n"
    ));
    let word = if ask {
        "\nHold a story with a question only when the answer is the person's to give.\n"
    } else {
        "\nThe questions you asked were answered, in the requests: write the criteria from the \
         answers and ask nothing more.\n"
    };
    s.push_str(word);
    s
}

/// The Product Manager's prompt for a new project's brief.
pub fn pm_brief_prompt(project: &str, brief: &str, board: &str) -> String {
    format!(
        "Find the stories in this new project's brief.\n\n{}<brief>\n{}\n</brief>\n\n\
         Hallmark plans the project's foundation itself, before your stories: its stack, \
         something that starts, and its tests. Write no story for any of that.\n\n\
         The items already open, for duplicates and context:\n\n<board>\n{board}</board>\n\n\
         Hold a story with a question only when the answer is the person's to give.\n",
        whose(project),
        brief.trim()
    )
}

/// The Lead's prompt for a list: the stories, the open items, the limits and
/// the map.
pub fn list_prompt(
    project: &str,
    stories: &[Planned],
    map: &str,
    board: &str,
    max_lines: u64,
) -> String {
    let mut s = format!(
        "Plan these {} stories together for the Front Desk.\n\n{}",
        stories.len(),
        whose(project)
    );
    for p in stories {
        s.push_str(&format!(
            "<story n=\"{}\">\nrequest: {}\ntitle: {}\npriority: {}\n",
            p.n,
            p.request.trim(),
            p.story.title,
            p.story.priority
        ));
        for c in &p.story.criteria {
            s.push_str(&format!("criterion: {c}\n"));
        }
        if let Some(d) = p.story.duplicate_of {
            s.push_str(&format!("duplicate of: {d} (a hint)\n"));
        }
        if let Some(q) = &p.question {
            s.push_str(&format!("waiting for an answer to: {}\n", q.text));
        }
        s.push_str("</story>\n\n");
    }
    s.push_str(&format!(
        "The open items:\n\n<board>\n{board}</board>\n\n\
         Put every story in exactly one decision. A merge needs the target in development \
         or awaiting_you. Its changed lines plus everything this plan adds to it, and any \
         group of stories, stay under {max_lines} lines. Paths are relative to the \
         repository root, which is your working directory.\n\n\
         <repository>\n{map}\n</repository>\n"
    ));
    s
}

/// The standard model for `Role::Intake`, honoring `[roles.intake]` and
/// `[engines] vendor`.
fn intake_model(repo: &Repo) -> String {
    crate::engine::resolve_role(&repo.config, Role::Intake).model
}

/// The model for the fast path. Explicit `[roles.intake] model` or
/// `[budget.intake] model` wins; non-Claude engines use their `fast` tier
/// (or their resolved model) rather than Claude's `haiku`.
fn fast_model(repo: &Repo) -> String {
    let resolved = crate::engine::resolve_role(&repo.config, Role::Intake);
    let b = &repo.config.budget;
    if let Some(r) = repo.config.roles.intake.as_ref()
        && r.model.is_some()
    {
        return resolved.model;
    }
    if resolved.engine != "claude" {
        // Direct API providers (`anthropic`, `google`, `openai`, …) must keep
        // their API model IDs rather than taking CLI aliases from `vendor_tier`.
        if crate::engine::lookup_provider(&resolved.engine, &repo.config).is_some() {
            return resolved.model;
        }
        return crate::engine::vendor_tier(&resolved.engine, crate::config::ModelTier::Fast)
            .filter(|(e, _, _)| *e == resolved.engine)
            .map(|(_, m, _)| m.to_string())
            .unwrap_or(resolved.model);
    }
    b.intake
        .as_ref()
        .and_then(|t| t.model.clone())
        .unwrap_or_else(|| b.intake_fast_model.clone())
}

fn max_parts(repo: &Repo) -> usize {
    repo.config.intake.max_parts.max(2) as usize
}

/// The Product Manager's prompt: the request and the board.
pub fn pm_prompt(project: &str, request: &str, board: &str) -> String {
    format!(
        "Write the story for this request.\n\n{}\
         <request>\n{}\n</request>\n\n\
         The items already open, for duplicates and context:\n\n\
         <board>\n{board}</board>\n",
        whose(project),
        request.trim()
    )
}

/// Which project the request is about: the planners work for Hallmark, but
/// "we" in a request is never Hallmark (unless that is the project).
fn whose(project: &str) -> String {
    let not = if project.eq_ignore_ascii_case("hallmark") {
        ""
    } else {
        ", not Hallmark, the tool you work in"
    };
    format!(
        "You plan for the project \"{project}\", the repository in your working directory. \
         \"We\", \"our\" and \"the app\" in a request mean that project{not}.\n\n"
    )
}

/// The Lead's prompt: the request, the limits, and a compact map of the
/// repo; [`lead_context`] adds the story and the board.
pub fn prompt(project: &str, request: &str, map: &str, max_parts: usize) -> String {
    format!(
        "Plan this request for the Front Desk.\n\n{}\
         <request>\n{}\n</request>\n\n\
         Split it into 2 to {max_parts} parts only if the parts are truly independent: \
         disjoint files, no ordering between them, each buildable and testable alone. \
         Otherwise answer parallel: false with the reason. Paths are relative to the \
         repository root, which is your working directory.\n\n\
         <repository>\n{map}\n</repository>\n",
        whose(project),
        request.trim()
    )
}

/// The story and the board, for the Lead's decision.
pub fn lead_context(story: Option<&Story>, board: &str, max_lines: u64, opts: Opts) -> String {
    let mut s = String::new();
    if let Some(st) = story {
        s.push_str(&format!(
            "\nThe Product Manager's story:\n\n<story>\ntitle: {}\npriority: {}\n",
            st.title, st.priority
        ));
        for c in &st.criteria {
            s.push_str(&format!("criterion: {c}\n"));
        }
        if let Some(d) = st.duplicate_of {
            s.push_str(&format!("duplicate of: {d} (a hint)\n"));
        }
        s.push_str("</story>\n");
    }
    if opts.no_merge {
        s.push_str("\nThe person asked for a new item: answer decision \"new\".\n");
        return s;
    }
    s.push_str(&format!(
        "\nThe open items:\n\n<board>\n{board}</board>\n\n\
         Decide new, merge, follow_up or duplicate. A merge needs the target in development \
         or awaiting_you, and its changed lines plus your estimate under {max_lines} lines.\n"
    ));
    s
}

/// What [`decide`] checks a decision against.
#[derive(Clone, Copy)]
pub struct Checks<'a> {
    pub board: &'a [Card],
    pub max_lines: u64,
    /// `security_review` globs.
    pub security: &'a [String],
    pub no_merge: bool,
    /// Whether an item exists at all (a duplicate may name a closed one).
    pub exists: &'a dyn Fn(ItemId) -> bool,
}

/// Checks the Lead's decision (ADR 0068): Hallmark checks the plan, not the
/// model. A merge, follow-up or duplicate that doesn't hold up becomes one
/// new item with the reason; a new item's split goes through [`validate`].
pub fn decide(raw: RawPlan, max_parts: usize, c: &Checks) -> Plan {
    let fallback = |why: String| Plan::single(true, format!("{why}; planned as one new item"));
    let reason = raw.reason.trim().to_string();
    let (decision, target) = match check(&raw, c) {
        Ok((Decision::New, _)) => return validate(raw, max_parts),
        Ok((decision, Some(target))) => (decision, target),
        Ok((_, None)) => return fallback("the Lead named no target".into()),
        Err(why) => return fallback(why),
    };
    Plan {
        ran: true,
        decision,
        target: Some(target),
        parallel: false,
        reason: if reason.is_empty() {
            format!("{} {target}", decision.as_str())
        } else {
            reason
        },
        parts: Vec::new(),
        story: None,
        estimate_lines: None,
    }
}

/// One decision of the Lead's against the board: what it is and the item it
/// names (always one, except for `new`), or why it doesn't stand.
pub fn check(raw: &RawPlan, c: &Checks) -> Result<(Decision, Option<ItemId>), String> {
    let decision = Decision::parse(&raw.decision)
        .ok_or_else(|| format!("the Lead's decision \"{}\" is unknown", raw.decision.trim()))?;
    if decision == Decision::New {
        return Ok((decision, None));
    }
    if c.no_merge {
        return Err(format!(
            "the Lead chose {} but a new item was asked for",
            decision.as_str()
        ));
    }
    let Ok(target) = raw.target.trim().parse::<ItemId>() else {
        return Err(format!(
            "the Lead chose {} without a usable target (\"{}\")",
            decision.as_str(),
            raw.target.trim()
        ));
    };
    let card = c.board.iter().find(|k| k.id == target);
    match decision {
        Decision::Duplicate => {
            if card.is_none() && !(c.exists)(target) {
                return Err(format!("the duplicate's target {target} doesn't exist"));
            }
        }
        Decision::FollowUp => {
            if card.is_none() {
                return Err(format!("the follow-up's target {target} is not open"));
            }
        }
        Decision::Merge => {
            let Some(card) = card else {
                return Err(format!("the merge's target {target} is not open"));
            };
            mergeable(card, raw, c)
                .map_err(|why| format!("{target} can't take the request: {why}"))?;
        }
        Decision::New => {}
    }
    Ok((decision, Some(target)))
}

/// Whether one new item on these paths would hold both `security_review`
/// paths and others. Unknown paths can't be shown not to.
pub fn mixes_security(globs: &[String], paths: &[String]) -> bool {
    if globs.is_empty() {
        return false;
    }
    let set = crate::assayer::base::globset(globs);
    let paths: Vec<String> = paths.iter().filter_map(|p| clean_path(p)).collect();
    let reaches = |p: &String| set.is_match(p) || globs.iter().any(|g| overlap(g, p));
    let inside = |p: &String| set.is_match(p) || under_security_dir(globs, p);
    paths.is_empty() || (paths.iter().any(reaches) && !paths.iter().all(inside))
}

/// Whether a slice on these paths would mix them. A slice is part of a story
/// that would otherwise stay whole, reaching at least as much, so a wildcard
/// glob that only might reach a path doesn't count: a path has to be inside a
/// glob while another isn't, or be a directory above an anchored one.
pub fn slice_mixes_security(globs: &[String], paths: &[String]) -> bool {
    if globs.is_empty() {
        return false;
    }
    let set = crate::assayer::base::globset(globs);
    let paths: Vec<String> = paths.iter().filter_map(|p| clean_path(p)).collect();
    let inside = |p: &String| set.is_match(p) || under_security_dir(globs, p);
    let above = |p: &String| {
        globs.iter().any(|g| {
            let dir = literal(g.trim_start_matches("./"));
            !dir.is_empty() && dir.starts_with(&literal(p))
        })
    };
    paths.is_empty() || (paths.iter().any(|p| inside(p) || above(p)) && !paths.iter().all(inside))
}

/// Whether `card` may take the request as added scope.
fn mergeable(card: &Card, raw: &RawPlan, c: &Checks) -> Result<(), String> {
    if card.state == State::Backlog {
        return Err("it is in the backlog, not started".into());
    }
    if !matches!(card.state, State::Development | State::AwaitingYou) {
        return Err(format!(
            "it is in {}, past development; a follow-up fits instead",
            card.state.as_str()
        ));
    }
    if card.parent.is_some() {
        return Err("it is a parallel part, which merges into its parent".into());
    }
    if ["Records: ", "Library: "]
        .iter()
        .any(|p| card.title.starts_with(p))
    {
        return Err("it is a records item".into());
    }
    let total = card.lines + raw.estimate_lines;
    if total > c.max_lines {
        return Err(format!(
            "its {} changed lines plus an estimated {} would pass intake.max_item_lines ({})",
            card.lines, raw.estimate_lines, c.max_lines
        ));
    }
    if !c.security.is_empty() {
        let set = crate::assayer::base::globset(c.security);
        let item_sec = card.changed.iter().any(|x| set.is_match(&x.path));
        let paths: Vec<String> = raw.paths.iter().filter_map(|p| clean_path(p)).collect();
        // Unknown paths can't be shown to stay on one side.
        let mixes = if item_sec {
            // A security item takes only paths the set itself matches: a
            // directory above a security glob reaches outside it.
            paths.is_empty()
                || !paths
                    .iter()
                    .all(|p| set.is_match(p) || under_security_dir(c.security, p))
        } else {
            // An ordinary item takes no path that may reach a security glob.
            paths.is_empty()
                || paths
                    .iter()
                    .any(|p| set.is_match(p) || c.security.iter().any(|g| overlap(g, p)))
        };
        if mixes {
            return Err("it would mix a security_review path with paths outside them".into());
        }
    }
    Ok(())
}

/// Top-level entries with file counts, the first tracked files, and the
/// headings of CLAUDE.md / AGENTS.md as `rev` has them.
pub fn repo_map(root: &Path, rev: &str) -> String {
    let files: Vec<String> = crate::git::run(root, &["ls-files"])
        .map(|s| s.lines().map(String::from).collect())
        .unwrap_or_default();
    let mut s = String::new();
    let mut top: Vec<(String, usize)> = Vec::new();
    for f in &files {
        let (name, dir) = match f.split_once('/') {
            Some((d, _)) => (format!("{d}/"), true),
            None => (f.clone(), false),
        };
        match top.iter_mut().find(|(n, _)| *n == name) {
            Some((_, c)) => *c += 1,
            None => top.push((name, usize::from(dir))),
        }
    }
    s.push_str("Top level:\n");
    for (name, count) in top.iter().take(60) {
        if name.ends_with('/') {
            s.push_str(&format!("  {name} ({count} files)\n"));
        } else {
            s.push_str(&format!("  {name}\n"));
        }
    }
    const LIST: usize = 150;
    s.push_str(&format!(
        "\nTracked files ({} in all{}):\n",
        files.len(),
        if files.len() > LIST {
            format!(", first {LIST}")
        } else {
            String::new()
        }
    ));
    for f in files.iter().take(LIST) {
        s.push_str(&format!("  {}\n", clip(f, 120)));
    }
    for doc in ["CLAUDE.md", "AGENTS.md"] {
        let text = crate::git::run(root, &["show", &format!("{rev}:{doc}")])
            .ok()
            .or_else(|| std::fs::read_to_string(root.join(doc)).ok());
        let Some(text) = text else { continue };
        let heads: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with('#'))
            .take(40)
            .collect();
        if !heads.is_empty() {
            s.push_str(&format!("\n{doc} headings:\n"));
            for h in heads {
                s.push_str(&format!("  {}\n", clip(h, 100)));
            }
        }
    }
    clip(&s, 12_000)
}

/// Checks a plan: 2 to `max` parts, each with a title, a request and paths,
/// and no path shared between parts. Anything else is one item.
pub fn validate(raw: RawPlan, max: usize) -> Plan {
    let reason = raw.reason.trim().to_string();
    if !raw.parallel {
        return Plan::single(
            true,
            if reason.is_empty() {
                "the Front Desk kept it as one item".into()
            } else {
                reason
            },
        );
    }
    let reject = |why: String| Plan::single(true, format!("{why}; kept as one item"));
    if raw.parts.len() < 2 {
        return reject("the plan had fewer than 2 parts".into());
    }
    if raw.parts.len() > max {
        return reject(format!(
            "the plan had {} parts, more than intake.max_parts ({max})",
            raw.parts.len()
        ));
    }
    let mut parts = Vec::new();
    for p in raw.parts {
        let title = p.title.trim().to_string();
        let request = p.request.trim().to_string();
        if title.is_empty() || request.is_empty() {
            return reject("a part had no title or request".into());
        }
        if p.paths.is_empty() {
            return reject(format!("part \"{title}\" listed no paths"));
        }
        let mut paths = Vec::new();
        for path in &p.paths {
            match clean_path(path) {
                Some(c) => paths.push(c),
                None => return reject(format!("part \"{title}\" has an unusable path \"{path}\"")),
            }
        }
        parts.push(Part {
            title,
            request,
            paths,
        });
    }
    for (i, a) in parts.iter().enumerate() {
        for b in &parts[i + 1..] {
            for pa in &a.paths {
                for pb in &b.paths {
                    if overlap(pa, pb) {
                        return reject(format!(
                            "parts \"{}\" and \"{}\" overlap ({pa} and {pb})",
                            a.title, b.title
                        ));
                    }
                }
            }
        }
    }
    Plan {
        ran: true,
        decision: Decision::New,
        target: None,
        parallel: true,
        reason: if reason.is_empty() {
            "the parts touch disjoint paths".into()
        } else {
            reason
        },
        parts,
        story: None,
        estimate_lines: None,
    }
}

/// `./src/api/` → `src/api`. Absolute paths and `..` are refused; `.` or
/// an empty path means the whole repository (it overlaps everything).
fn clean_path(p: &str) -> Option<String> {
    let mut s = p.trim().replace('\\', "/");
    if s.starts_with('/') || s.get(1..2) == Some(":") {
        return None;
    }
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    let s = s.trim_end_matches('/').to_string();
    if s.split('/').any(|c| c == "..") {
        return None;
    }
    Some(if s == "." { String::new() } else { s })
}

/// Whether `p` is a literal path at or below the directory of a security
/// glob ending in `/**`: everything under it matches the glob.
fn under_security_dir(globs: &[String], p: &str) -> bool {
    globs.iter().any(|g| {
        let g = g.trim_start_matches("./");
        let Some(dir) = g.strip_suffix("/**").or_else(|| g.strip_suffix('/')) else {
            return false;
        };
        let dir = dir.trim_end_matches('/');
        !dir.is_empty()
            && !has_glob(dir)
            && !has_glob(p)
            && (p == dir || p.starts_with(&format!("{dir}/")))
    })
}

fn is_glob(component: &str) -> bool {
    component.contains(['*', '?', '[', '{'])
}

fn has_glob(p: &str) -> bool {
    p.split('/').any(is_glob)
}

/// The components before the first one with a glob character.
fn literal(p: &str) -> Vec<&str> {
    p.split('/')
        .filter(|c| !c.is_empty())
        .take_while(|c| !is_glob(c))
        .collect()
}

fn matcher(p: &str) -> Option<GlobMatcher> {
    GlobBuilder::new(p)
        .literal_separator(true)
        .build()
        .ok()
        .map(|g| g.compile_matcher())
}

/// Could two path patterns name a common file? Plain paths overlap when one
/// contains the other. A glob is compared through its literal prefix,
/// conservatively: when unsure, they overlap.
pub fn overlap(a: &str, b: &str) -> bool {
    let (la, lb) = (literal(a), literal(b));
    let nested = la.starts_with(&lb) || lb.starts_with(&la);
    if !nested {
        return false;
    }
    match (has_glob(a), has_glob(b)) {
        (false, false) => true,
        (true, true) => true,
        (true, false) => glob_reaches(a, b),
        (false, true) => glob_reaches(b, a),
    }
}

/// Could glob `g` match `plain` or a file under it?
fn glob_reaches(g: &str, plain: &str) -> bool {
    if g.contains("**") {
        return true;
    }
    let Some(m) = matcher(g) else { return true };
    // A glob without `**` matches at a fixed depth: deeper than `plain`
    // means it may match inside it.
    m.is_match(plain) || g.split('/').count() > plain.split('/').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_has_two_to_four_options_or_none() {
        let asked = |options: &[&str], default: &str| {
            let raw = RawStory {
                question: "Per what?".into(),
                options: options.iter().map(|o| o.to_string()).collect(),
                default: default.into(),
                ..Default::default()
            };
            let q = raw.question().unwrap();
            (q.options.join(","), q.default)
        };
        let some = |d: &str| Some(d.to_string());
        assert_eq!(asked(&["a", "b"], "b"), ("a,b".into(), some("b")));
        assert_eq!(asked(&["a"], "a"), (String::new(), some("a")));
        assert_eq!(asked(&["a", "b", "c", "d", "e"], ""), (String::new(), None));
        assert_eq!(asked(&["a", " A ", "", "b"], ""), ("a,b".into(), None));
        assert_eq!(asked(&["a", "b"], "c"), ("a,b".into(), None));
        assert!(RawStory::default().question().is_none());
    }

    fn part(title: &str, paths: &[&str]) -> Part {
        Part {
            title: title.into(),
            request: format!("do {title}"),
            paths: paths.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn raw(parts: Vec<Part>) -> RawPlan {
        RawPlan {
            parallel: true,
            reason: "independent".into(),
            parts,
            ..RawPlan::default()
        }
    }

    fn card(id: &str, state: State, lines: u64, paths: &[&str]) -> Card {
        Card {
            id: id.parse().unwrap(),
            title: format!("work {id}"),
            state,
            parent: None,
            request: Some("something".into()),
            criteria: vec![],
            summary: None,
            pr_url: None,
            changed: paths
                .iter()
                .map(|p| crate::board::Changed {
                    path: p.to_string(),
                    lines: lines / paths.len().max(1) as u64,
                })
                .collect(),
            lines,
        }
    }

    fn lead(decision: &str, target: &str, estimate: u64, paths: &[&str]) -> RawPlan {
        RawPlan {
            decision: decision.into(),
            target: target.into(),
            reason: "same module".into(),
            paths: paths.iter().map(|s| s.to_string()).collect(),
            estimate_lines: estimate,
            ..RawPlan::default()
        }
    }

    fn checks<'a>(board: &'a [Card], security: &'a [String], no_merge: bool) -> Checks<'a> {
        Checks {
            board,
            max_lines: 400,
            security,
            no_merge,
            exists: &|id: ItemId| id.to_string() == "H-0001",
        }
    }

    #[test]
    fn a_merge_into_an_item_in_development_stands() {
        let board = [card("H-0042", State::Development, 120, &["src/hooks.rs"])];
        let p = decide(
            lead("merge", "H-0042", 60, &["src/hooks.rs"]),
            4,
            &checks(&board, &[], false),
        );
        assert_eq!(p.decision, Decision::Merge, "{p:?}");
        assert_eq!(p.target.map(|t| t.to_string()).as_deref(), Some("H-0042"));
        assert_eq!(p.reason, "same module");
        let waiting = [card("H-0042", State::AwaitingYou, 0, &[])];
        let p = decide(
            lead("merge", "H-0042", 10, &["a"]),
            4,
            &checks(&waiting, &[], false),
        );
        assert_eq!(p.decision, Decision::Merge, "{p:?}");
    }

    #[test]
    fn a_merge_that_breaks_a_rule_is_one_new_item() {
        let new_item = |p: Plan, why: &str| {
            assert_eq!(p.decision, Decision::New, "{p:?}");
            assert!(p.target.is_none());
            assert!(p.reason.contains(why), "{}", p.reason);
            assert!(
                p.reason.ends_with("planned as one new item"),
                "{}",
                p.reason
            );
        };
        let none: Vec<String> = vec![];
        // Past development: its commit is frozen in review.
        let review = [card("H-0042", State::Review, 10, &["a"])];
        new_item(
            decide(
                lead("merge", "H-0042", 10, &["a"]),
                4,
                &checks(&review, &none, false),
            ),
            "past development",
        );
        // Too big together.
        let big = [card("H-0042", State::Development, 350, &["a"])];
        new_item(
            decide(
                lead("merge", "H-0042", 60, &["a"]),
                4,
                &checks(&big, &none, false),
            ),
            "intake.max_item_lines (400)",
        );
        // Exactly at the limit is still fine.
        let p = decide(
            lead("merge", "H-0042", 50, &["a"]),
            4,
            &checks(&big, &none, false),
        );
        assert_eq!(p.decision, Decision::Merge, "{p:?}");
        // Not on the board, or no usable target.
        new_item(
            decide(
                lead("merge", "H-0099", 1, &["a"]),
                4,
                &checks(&big, &none, false),
            ),
            "not open",
        );
        new_item(
            decide(
                lead("merge", "soon", 1, &["a"]),
                4,
                &checks(&big, &none, false),
            ),
            "usable target",
        );
        // A parallel part, or a records item.
        let waiting = [card("H-0042", State::Backlog, 0, &[])];
        assert!(
            decide(
                lead("merge", "H-0042", 10, &["a"]),
                4,
                &checks(&waiting, &[], false)
            )
            .reason
            .contains("it is in the backlog, not started")
        );
        let mut part = card("H-0042", State::Development, 10, &["a"]);
        part.parent = Some("H-0041".parse().unwrap());
        new_item(
            decide(
                lead("merge", "H-0042", 1, &["a"]),
                4,
                &checks(&[part], &none, false),
            ),
            "parallel part",
        );
        let mut records = card("H-0042", State::Development, 10, &["a"]);
        records.title = "Records: H-0040".into();
        new_item(
            decide(
                lead("merge", "H-0042", 1, &["a"]),
                4,
                &checks(&[records], &none, false),
            ),
            "records item",
        );
        // Asked for a new item.
        let dev = [card("H-0042", State::Development, 10, &["a"])];
        new_item(
            decide(
                lead("merge", "H-0042", 1, &["a"]),
                4,
                &checks(&dev, &none, true),
            ),
            "a new item was asked for",
        );
        new_item(
            decide(
                lead("ship it", "H-0042", 1, &["a"]),
                4,
                &checks(&dev, &none, false),
            ),
            "unknown",
        );
    }

    #[test]
    fn a_merge_never_mixes_security_paths_with_others() {
        let sec = vec!["src/auth/**".to_string()];
        let auth = [card(
            "H-0042",
            State::Development,
            10,
            &["src/auth/token.rs"],
        )];
        let plain = [card("H-0042", State::Development, 10, &["docs/a.md"])];
        let mixes = |p: Plan| {
            assert_eq!(p.decision, Decision::New, "{p:?}");
            assert!(p.reason.contains("security_review"), "{}", p.reason);
        };
        mixes(decide(
            lead("merge", "H-0042", 5, &["docs/b.md"]),
            4,
            &checks(&auth, &sec, false),
        ));
        mixes(decide(
            lead("merge", "H-0042", 5, &["src/auth/x.rs"]),
            4,
            &checks(&plain, &sec, false),
        ));
        // Paths it can't name might land anywhere.
        mixes(decide(
            lead("merge", "H-0042", 5, &[]),
            4,
            &checks(&plain, &sec, false),
        ));
        // A directory or a broad glob over a security glob is security.
        mixes(decide(
            lead("merge", "H-0042", 5, &["src/auth/"]),
            4,
            &checks(&plain, &sec, false),
        ));
        mixes(decide(
            lead("merge", "H-0042", 5, &["src/**"]),
            4,
            &checks(&plain, &sec, false),
        ));
        // A security item doesn't take a request that spans its parent
        // directory either.
        mixes(decide(
            lead("merge", "H-0042", 5, &["src/"]),
            4,
            &checks(&auth, &sec, false),
        ));
        mixes(decide(
            lead("merge", "H-0042", 5, &["src/**"]),
            4,
            &checks(&auth, &sec, false),
        ));
        // The security directory itself is inside its own glob.
        let dir = decide(
            lead("merge", "H-0042", 5, &["src/auth/"]),
            4,
            &checks(&auth, &sec, false),
        );
        assert_eq!(dir.decision, Decision::Merge, "{dir:?}");
        // A glob written as a directory (`auth/`) is the same.
        let sec_dir = vec!["auth/".to_string()];
        let auth_dir = [card("H-0042", State::Development, 10, &["auth/token.rs"])];
        let dir = decide(
            lead("merge", "H-0042", 5, &["auth/"]),
            4,
            &checks(&auth_dir, &sec_dir, false),
        );
        assert_eq!(dir.decision, Decision::Merge, "{dir:?}");
        // A pathless request into a security item is refused.
        mixes(decide(
            lead("merge", "H-0042", 5, &[]),
            4,
            &checks(&auth, &sec, false),
        ));
        let same = decide(
            lead("merge", "H-0042", 5, &["./src/auth/y.rs"]),
            4,
            &checks(&auth, &sec, false),
        );
        assert_eq!(same.decision, Decision::Merge, "{same:?}");
    }

    #[test]
    fn follow_ups_and_duplicates_need_a_real_target() {
        let none: Vec<String> = vec![];
        let board = [card("H-0042", State::Review, 10, &["a"])];
        let f = decide(
            lead("follow_up", "H-0042", 30, &["a"]),
            4,
            &checks(&board, &none, false),
        );
        assert_eq!(f.decision, Decision::FollowUp, "{f:?}");
        let f = decide(
            lead("follow_up", "H-0007", 30, &["a"]),
            4,
            &checks(&board, &none, false),
        );
        assert_eq!(f.decision, Decision::New, "{f:?}");
        // A duplicate may name an item that is no longer open.
        let d = decide(
            lead("duplicate", "H-0001", 0, &[]),
            4,
            &checks(&board, &none, false),
        );
        assert_eq!(d.decision, Decision::Duplicate, "{d:?}");
        let d = decide(
            lead("duplicate", "H-0042", 0, &[]),
            4,
            &checks(&board, &none, false),
        );
        assert_eq!(d.decision, Decision::Duplicate, "{d:?}");
        let d = decide(
            lead("duplicate", "H-0003", 0, &[]),
            4,
            &checks(&board, &none, false),
        );
        assert_eq!(d.decision, Decision::New, "{d:?}");
        assert!(d.reason.contains("doesn't exist"), "{}", d.reason);
    }

    #[test]
    fn a_new_decision_goes_through_the_split_checks() {
        let none: Vec<String> = vec![];
        let mut r = raw(vec![part("API", &["api/"]), part("Web", &["web/**"])]);
        r.decision = "new".into();
        let p = decide(r, 4, &checks(&[], &none, false));
        assert!(p.parallel && p.decision == Decision::New, "{p:?}");
        // An older Lead that gives no decision means new.
        let p = decide(
            raw(vec![part("API", &["api"])]),
            4,
            &checks(&[], &none, false),
        );
        assert!(!p.parallel && p.decision == Decision::New, "{p:?}");
    }

    #[test]
    fn stories_are_cleaned_up() {
        let s = Story::from_raw(RawStory {
            title: "  Retry webhooks ".into(),
            criteria: (0..9)
                .map(|i| {
                    if i == 1 {
                        "  ".into()
                    } else {
                        format!(" c{i} ")
                    }
                })
                .collect(),
            priority: "urgent".into(),
            duplicate_of: "H-0042".into(),
            reason: " normal work ".into(),
            ..RawStory::default()
        });
        assert_eq!(s.title, "Retry webhooks");
        assert_eq!(s.criteria, vec!["c0", "c2", "c3", "c4", "c5", "c6", "c7"]);
        assert_eq!(s.priority, "next");
        assert_eq!(
            s.duplicate_of.map(|d| d.to_string()).as_deref(),
            Some("H-0042")
        );
        assert_eq!(s.reason, "normal work");
        let s = Story::from_raw(RawStory {
            priority: "now".into(),
            duplicate_of: "".into(),
            ..RawStory::default()
        });
        assert_eq!(s.priority, "now");
        assert!(s.duplicate_of.is_none());
    }

    #[test]
    fn the_lead_is_given_the_story_and_the_board() {
        let story = Story {
            title: "Retry webhooks".into(),
            criteria: vec!["stops after 6 attempts".into()],
            priority: "next".into(),
            reason: String::new(),
            duplicate_of: Some("H-0042".parse().unwrap()),
        };
        let s = lead_context(
            Some(&story),
            "- H-0042 [development]\n",
            400,
            Opts::default(),
        );
        assert!(s.contains("criterion: stops after 6 attempts"), "{s}");
        assert!(s.contains("duplicate of: H-0042 (a hint)"), "{s}");
        assert!(
            s.contains("<board>\n- H-0042 [development]\n</board>"),
            "{s}"
        );
        assert!(s.contains("under 400 lines"), "{s}");
        let s = lead_context(None, "- H-0042\n", 400, Opts { no_merge: true });
        assert!(s.contains("answer decision \"new\""), "{s}");
        assert!(!s.contains("<board>"), "{s}");
        let pm = pm_prompt("shop", " retry webhooks ", "No open items.\n");
        assert!(pm.contains("<request>\nretry webhooks\n</request>"), "{pm}");
        assert!(pm.contains("<board>\nNo open items.\n</board>"), "{pm}");
    }

    #[test]
    fn every_prompt_names_the_project() {
        for p in [
            pm_prompt("shop", "a", ""),
            prompt("shop", "a", "", 3),
            pm_list_prompt("shop", &["a".into()], "", true),
            list_prompt("shop", &[], "", "", 400),
        ] {
            assert!(p.contains("You plan for the project \"shop\""), "{p}");
            assert!(
                p.contains("mean that project, not Hallmark, the tool you work in."),
                "{p}"
            );
        }
        // Hallmark's own repository: no contradiction.
        let p = pm_prompt("hallmark", "a", "");
        assert!(p.contains("mean that project.\n"), "{p}");
    }

    #[test]
    fn overlapping_paths() {
        assert!(overlap("src/api", "src/api/users.rs"));
        assert!(overlap("src/api/users.rs", "src/api"));
        assert!(overlap("Cargo.toml", "Cargo.toml"));
        assert!(overlap("", "web"));
        assert!(overlap("**/*.rs", "web/x.rs"));
        assert!(overlap("src/**", "src/a.rs"));
        assert!(overlap("src/*/mod.rs", "src/web"));
        assert!(overlap("src/*.rs", "src/lib.rs"));
        assert!(!overlap("src/api", "src/web"));
        assert!(!overlap("src/a.rs", "src/ab.rs"));
        assert!(!overlap("src/*.rs", "src/web/x.ts"));
        assert!(!overlap("api/**", "web/**"));
        assert!(!overlap("docs/*.md", "src/**"));
    }

    #[test]
    fn cleans_paths() {
        assert_eq!(clean_path("./src/api/").as_deref(), Some("src/api"));
        assert_eq!(clean_path("web\\x.ts").as_deref(), Some("web/x.ts"));
        assert_eq!(clean_path(".").as_deref(), Some(""));
        assert_eq!(clean_path("/etc/passwd"), None);
        assert_eq!(clean_path("C:/x"), None);
        assert_eq!(clean_path("../other"), None);
    }

    #[test]
    fn a_good_plan_splits() {
        let p = validate(
            raw(vec![part("API", &["api/"]), part("Web", &["web/**"])]),
            4,
        );
        assert!(p.parallel, "{p:?}");
        assert_eq!(p.parts.len(), 2);
        assert_eq!(p.parts[0].paths, vec!["api"]);
    }

    #[test]
    fn bad_plans_stay_one_item() {
        let one = validate(raw(vec![part("API", &["api"])]), 4);
        assert!(!one.parallel && one.reason.contains("fewer than 2"));
        let many = validate(
            raw(vec![
                part("a", &["a"]),
                part("b", &["b"]),
                part("c", &["c"]),
            ]),
            2,
        );
        assert!(!many.parallel && many.reason.contains("max_parts"));
        let shared = validate(
            raw(vec![
                part("API", &["api", "Cargo.toml"]),
                part("Web", &["web", "Cargo.toml"]),
            ]),
            4,
        );
        assert!(
            !shared.parallel && shared.reason.contains("overlap"),
            "{shared:?}"
        );
        let pathless = validate(raw(vec![part("API", &["api"]), part("Web", &[])]), 4);
        assert!(!pathless.parallel && pathless.reason.contains("no paths"));
        let escape = validate(raw(vec![part("a", &["a"]), part("b", &["../b"])]), 4);
        assert!(!escape.parallel && escape.reason.contains("unusable"));
        let no = validate(
            RawPlan {
                parallel: false,
                reason: "one feature".into(),
                ..RawPlan::default()
            },
            4,
        );
        assert!(!no.parallel && no.ran);
        assert_eq!(no.reason, "one feature");
    }

    #[test]
    fn the_prompt_carries_the_request_and_limits() {
        let p = prompt(
            "shop",
            "  fix api and web  ",
            "Top level:\n  api/ (3 files)\n",
            3,
        );
        assert!(p.contains("<request>\nfix api and web\n</request>"));
        assert!(p.contains("2 to 3 parts"));
        assert!(p.contains("api/ (3 files)"));
    }

    #[test]
    fn the_schema_is_embedded() {
        let v: serde_json::Value =
            serde_json::from_str(crate::plugin::file("schemas/plan.json")).unwrap();
        assert_eq!(
            v["required"],
            serde_json::json!([
                "decision",
                "target",
                "parallel",
                "parts",
                "paths",
                "estimate_lines",
                "reason"
            ])
        );
        let story: serde_json::Value =
            serde_json::from_str(crate::plugin::file("schemas/story.json")).unwrap();
        assert!(story.get("$schema").is_none());
        assert_eq!(
            story["required"],
            serde_json::json!(["title", "criteria", "priority", "duplicate_of", "reason"])
        );
        // Claude Code's --json-schema validator rejects a draft 2020-12
        // `$schema` key ("no schema with key or ref"), and the run fails.
        assert!(v.get("$schema").is_none());
        let v: serde_json::Value =
            serde_json::from_str(crate::plugin::file("schemas/slices.json")).unwrap();
        assert!(v.get("$schema").is_none());
        assert_eq!(v["required"], serde_json::json!(["decisions"]));
        let cut = &v["properties"]["decisions"]["items"];
        assert_eq!(cut["required"], serde_json::json!(["decision", "slices"]));
        assert_eq!(
            cut["properties"]["slices"]["items"]["required"],
            serde_json::json!([
                "title",
                "criteria",
                "covers",
                "paths",
                "estimate_lines",
                "approach"
            ])
        );
        // A list's schemas: the fake runner reads none, so a renamed field
        // would only show in a real run.
        for (file, list, required) in [
            (
                "schemas/stories.json",
                "stories",
                serde_json::json!([
                    "title",
                    "criteria",
                    "priority",
                    "duplicate_of",
                    "reason",
                    "question",
                    "options",
                    "default"
                ]),
            ),
            (
                "schemas/decisions.json",
                "decisions",
                serde_json::json!([
                    "stories",
                    "decision",
                    "target",
                    "after",
                    "paths",
                    "estimate_lines",
                    "approach",
                    "reason"
                ]),
            ),
        ] {
            let v: serde_json::Value = serde_json::from_str(crate::plugin::file(file)).unwrap();
            assert!(v.get("$schema").is_none(), "{file}");
            assert_eq!(v["required"], serde_json::json!([list]), "{file}");
            assert_eq!(
                v["properties"][list]["items"]["required"], required,
                "{file}"
            );
        }
        // An agent with a `tools:` list must allow StructuredOutput, or a
        // --json-schema run answers in prose and has no structured_output.
        for a in ["agents/intake.md", "agents/pm.md"] {
            let agent = crate::plugin::file(a);
            let tools = agent.lines().find(|l| l.starts_with("tools:")).unwrap();
            assert!(tools.contains("StructuredOutput"), "{a}: {tools}");
        }
    }

    #[test]
    fn fast_model_preserves_direct_api_provider_models() {
        let dir = tempfile::tempdir().unwrap();
        let make_repo = |toml: &str| Repo {
            name: "app".into(),
            cwd: dir.path().to_path_buf(),
            toplevel: dir.path().to_path_buf(),
            main_root: dir.path().to_path_buf(),
            common_dir: dir.path().join(".git"),
            hall: crate::journal::Hall::new(&dir.path().join(".git")),
            config: crate::config::Config::parse(toml).unwrap(),
            config_path: None,
        };
        let ant = make_repo("[roles.intake]\nengine = \"anthropic\"\n");
        assert_eq!(fast_model(&ant), "claude-sonnet-4-5");
        let goo = make_repo("[roles.intake]\nengine = \"google\"\n");
        assert_eq!(fast_model(&goo), "gemini-2.5-pro");
        let cdx = make_repo("[roles.intake]\nengine = \"codex\"\n");
        assert_eq!(fast_model(&cdx), "gpt-5-mini");
    }
}

#[cfg(test)]
mod brief_tests {
    use serde_json::Value;

    /// `brief.json` is `stories.json` with each story's `request`.
    #[test]
    fn a_briefs_stories_have_the_same_fields_as_a_lists() {
        let load = |name| -> Value { serde_json::from_str(crate::plugin::file(name)).unwrap() };
        let item = |v: &Value| v["properties"]["stories"]["items"].clone();
        let mut brief = item(&load("schemas/brief.json"));
        let list = item(&load("schemas/stories.json"));
        assert!(
            brief["properties"]
                .as_object_mut()
                .unwrap()
                .remove("request")
                .is_some()
        );
        assert_eq!(
            brief["required"].as_array_mut().unwrap().remove(0),
            "request"
        );
        assert_eq!(brief, list);
    }
}
