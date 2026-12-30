//! `hall bench`: runs a scenario of the whole factory in a throwaway project
//! and scores it (ADR 0087).
//!
//! The set (`scenarios.json`) is embedded: an idea, and the checks that say
//! what it must have become. The bench does what a person would, with the
//! same commands, and code reads the result from the project's journal; no
//! model judges it. Between them it runs the daemon's workers one pass at a
//! time, each the one its item waits for, so nothing waits for a poll.
//!
//! It runs on the fake runner, which tests the flow and spends nothing, or,
//! only when a person asks for it, on Claude, under their review budget
//! ([`Bench::metered`]).
//!
//! Every command is a process of its own, because its environment is what
//! keeps the person's projects out of reach ([`Bench::command`]).

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use jiff::{SignedDuration, Timestamp};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::budget::Stop;
use crate::cli::{BenchArgs, BenchEngine};
use crate::config::{Role, Tool};
use crate::error::{ErrorCode, HallError, Result};
use crate::event::{Body, Event, Usage, criteria_of};
use crate::index::{Index, UsageBy};
use crate::item::{ItemId, State};
use crate::journal::Hall;
use crate::output::{Render, Response, clip};
use crate::planner_eval::{Project, plain};
use crate::plans::{self, Plan};
use crate::repo::Repo;
use crate::runner::FakeScript;

/// The role that a run on a real engine books its usage under, which counts
/// against the review budget (`budget::role_of`).
pub const ROLE: &str = "bench";

/// How many passes an item gets before the scenario stops: every review
/// round with its retries takes about half.
const PASSES: usize = 40;

/// The embedded set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    scenarios: Vec<Scenario>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    name: String,
    /// The new project's name.
    project: String,
    /// What the person types.
    idea: String,
    checks: Vec<Check>,
    /// What each Builder run that doesn't fail leaves on the fake runner,
    /// oldest first. It ships with hall, so that a script never brings files
    /// or commands of its own.
    builds: Vec<Build>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Build {
    files: BTreeMap<String, String>,
    run: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    name: String,
    check: Rule,
}

/// What a check asks of the items the scenario made.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Rule {
    /// The foundation waits for nothing, and every other item for something.
    FoundationFirst,
    /// The plan put at least this many items in the backlog.
    Backlog { at_least: usize },
    /// Every item has acceptance criteria.
    Criteria,
    /// An item's title or criteria say it, in any one of these wordings.
    Keeps(Vec<String>),
    /// The foundation is on the project's base.
    FoundationMerged,
    /// An item other than the foundation is merged and accepted.
    StoryAccepted,
}

fn set() -> Result<Set> {
    serde_json::from_str(include_str!("scenarios.json"))
        .map_err(|e| HallError::internal(format!("the benchmark's scenarios don't parse: {e}")))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BenchOut {
    pub scenario: String,
    /// It ran to its end and every check passes. Otherwise the exit code is
    /// 6.
    pub passed: bool,
    /// Where the scenario stopped, when it didn't run to its end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
    /// The scenario's own checks.
    pub checks: Vec<CheckOut>,
    /// What its model runs cost at list prices, failed ones too.
    pub cost_usd: f64,
    /// How long its steps took.
    pub wall_ms: u64,
    /// How often a person had to step in: the questions put to them, and
    /// the items that stopped to wait for them (held, escalated, or not
    /// sent to review). The acceptance that ends the scenario isn't one.
    pub stepped_in: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Stopped {
    /// `create`, `plan` or `apply`; then `foundation` and after it `story`,
    /// each with `start`, `build`, `review` or `merge` (`story review`);
    /// then `accept`.
    pub step: String,
    pub why: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CheckOut {
    pub name: String,
    pub passed: bool,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl Render for BenchOut {
    fn render(&self) -> String {
        let mut s = String::new();
        let verdict = if self.passed { "passed" } else { "failed" };
        let _ = writeln!(s, "{} {verdict}\n", self.scenario);
        if let Some(x) = &self.stopped {
            let _ = writeln!(s, "stopped at {}: {}", x.step, x.why);
        }
        for c in &self.checks {
            let _ = match &c.why {
                Some(why) => writeln!(s, "FAIL  {}: {why}", c.name),
                None => writeln!(s, "ok    {}", c.name),
            };
        }
        let passed = self.checks.iter().filter(|c| c.passed).count();
        let _ = writeln!(
            s,
            "\n{passed} of {} checks · ${:.2} · {:.1}s · a person stepped in {}×",
            self.checks.len(),
            self.cost_usd,
            self.wall_ms as f64 / 1000.0,
            self.stepped_in
        );
        s
    }
}

pub fn bench(cwd: &Path, a: BenchArgs) -> Result<Response> {
    let mut scenarios = set()?.scenarios;
    let i = match &a.scenario {
        None => 0,
        Some(name) => scenarios
            .iter()
            .position(|s| s.name == *name)
            .ok_or_else(|| {
                let names: Vec<&str> = scenarios.iter().map(|s| s.name.as_str()).collect();
                HallError::usage(format!(
                    "there is no scenario {name}; the set has {}",
                    names.join(", ")
                ))
                .next(["hall bench"])
            })?,
    };
    let scenario = scenarios.swap_remove(i);
    match a.engine {
        None => {
            let script = fake_script(&scenario)?;
            let b = Bench::create(scenario, Some(script))?;
            execute(&b, |args| b.hall(args))
        }
        Some(BenchEngine::Claude) => {
            let person = asked_by_a_person(cwd)?;
            let mut b = Bench::create(scenario, None)?;
            b.payer = Some(person.cwd.clone());
            execute(&b, |args| b.metered(&person, args))
        }
    }
}

/// The repository whose review budget pays for a run on a real engine.
/// Neither CI nor a run of the loop's own may start one.
fn asked_by_a_person(cwd: &Path) -> Result<Repo> {
    let set = |k: &str| std::env::var(k).unwrap_or_default();
    if set("HALL_RUNNER").starts_with("fake:") {
        return Err(HallError::usage(
            "--engine and HALL_RUNNER=fake: exclude each other: choose one",
        )
        .next(["hall help --json"]));
    }
    let ci = !matches!(set("CI").trim(), "" | "0" | "false");
    if ci || crate::repo::headless() {
        return Err(HallError::new(
            ErrorCode::GateDenied,
            "hall bench --engine spends usage, so only a person starts it: never CI, and never a \
             run of Hallmark's own",
        )
        .next(["hall help --json"]));
    }
    let repo = Repo::discover(cwd)?;
    repo.require_init()?;
    Ok(repo)
}

/// Names, to the commands of a run on a real engine, the repository that
/// pays for their model runs.
const PAYER: &str = "HALL_BENCH_PAYER";

/// The repository whose review budget pays for this process's model runs,
/// besides the made-up project's own. One command can start several runs, so
/// the runner asks it before each one and books each one as it ends.
pub struct Payer(Repo);

impl Payer {
    /// None outside a benchmark on a real engine. One that can't be read is
    /// an error, because its runs would go unpaid.
    pub fn from_env() -> Result<Option<Payer>> {
        std::env::var_os(PAYER)
            .map(|p| Repo::discover(Path::new(&p)).map(Payer))
            .transpose()
    }

    pub fn check(&self) -> std::result::Result<(), Stop> {
        crate::budget::check(&self.0, None, ROLE)
    }

    pub fn book(&self, usage: &Usage) -> Result<()> {
        let u = Usage {
            role: ROLE.into(),
            room: Role::Reviewer.room().into(),
            ..usage.clone()
        };
        let hall = &self.0.hall;
        hall.append(&hall.repo_events(), &Event::new(ROLE, None, Body::Usage(u)))
    }
}

type CommandReply = std::result::Result<Value, String>;

fn execute(b: &Bench, hall: impl Fn(&[&str]) -> CommandReply) -> Result<Response> {
    let start = Instant::now();
    let stopped = b.run(hall);
    let wall_ms = start.elapsed().as_millis() as u64;
    let out = b.report(stopped, wall_ms)?;

    let passed = out.passed;
    let again = match b.fake {
        true => format!("hall bench --scenario {}", out.scenario),
        // Running it again would spend as much again.
        false => "hall usage --by role".into(),
    };
    let mut resp = Response::new(out, vec![again, "hall help --json".into()]);
    if !passed {
        resp.exit = ErrorCode::ChecksFailed.exit_code();
    }
    Ok(resp)
}

/// The fake runner's script, or a refusal: without `--engine`, nothing else
/// may answer a run. Its Builder runs leave what the scenario says.
fn fake_script(scenario: &Scenario) -> Result<FakeScript> {
    let refuse = |why: String| {
        HallError::usage(why).next([format!(
            "HALL_RUNNER=fake:<script.json> hall bench --scenario {}",
            scenario.name
        )])
    };
    let runner = std::env::var("HALL_RUNNER").unwrap_or_default();
    let path = match runner.strip_prefix("fake:") {
        Some(p) if !p.is_empty() => std::path::absolute(p)?,
        _ => {
            return Err(refuse(
                "without --engine, hall bench runs only on the fake runner: name its script in \
                 HALL_RUNNER"
                    .into(),
            ));
        }
    };
    let bad = |e: String| refuse(format!("the script {}: {e}", crate::paths::display(&path)));
    let text = std::fs::read_to_string(&path).map_err(|e| bad(e.to_string()))?;
    let mut script: FakeScript = serde_json::from_str(&text).map_err(|e| bad(e.to_string()))?;
    // The bench runs a copy, and a fixture is relative to the original.
    let mut builds = scenario.builds.iter().cloned();
    for step in &mut script.steps {
        if !step.files.is_empty() || !step.run.is_empty() {
            return Err(bad("hall bench forbids nonempty files or run fields".into()));
        }
        if let Some(f) = &mut step.fixture {
            *f = crate::paths::display(&path.with_file_name(&*f));
        }
        if step.role == crate::builder::ACTOR
            && step.fail.is_none()
            && let Some(b) = builds.next()
        {
            step.files = b.files;
            step.run = b.run;
        }
    }
    Ok(script)
}

/// A scenario and the folder it runs in, which has everything it writes:
/// hall's home with its registry and settings, the engines' settings, the
/// projects root and the fake runner's script with its state.
struct Bench {
    scenario: Scenario,
    folder: Project,
    /// Whether the fake runner answers its runs, or Claude.
    fake: bool,
    /// Where the person started a run on Claude ([`Payer`]).
    payer: Option<PathBuf>,
}

impl Bench {
    /// Without a `script`, its runs go to Claude.
    fn create(scenario: Scenario, script: Option<FakeScript>) -> Result<Bench> {
        // Both the projects config and the child's HALL_RUNNER need Unicode.
        // An unreadable HALL_RUNNER would select the real engine.
        let check_root = |root: &std::path::Path| {
            root.to_str()
                .map(|_| ())
                .ok_or_else(|| HallError::usage("hall bench needs a Unicode temporary directory"))
        };
        check_root(&std::env::temp_dir())?;
        let folder = Project::empty("bench")?;
        check_root(&folder.0)?;
        let b = Bench {
            scenario,
            folder,
            fake: script.is_some(),
            payer: None,
        };
        std::fs::create_dir(b.at("home"))?;
        std::fs::create_dir_all(b.project())?;
        let mut config = toml_edit::DocumentMut::new();
        config["projects"]["root"] = toml_edit::value(crate::paths::display(&b.at("projects")));
        std::fs::write(b.at("home").join("config.toml"), config.to_string())?;
        // Git starts no upkeep that would outlive the run, and the Builder's
        // commits need an author.
        let git = "[gc]\n\tauto = 0\n[maintenance]\n\tauto = false\n\
                   [user]\n\tname = hall bench\n\temail = bench@hallmark.invalid\n";
        std::fs::write(b.at("gitconfig"), git)?;
        std::fs::write(b.at("ignore"), "")?;
        if let Some(script) = script {
            let script = serde_json::to_string(&script)
                .map_err(|e| HallError::internal(format!("the script doesn't serialize: {e}")))?;
            std::fs::write(b.at("script.json"), script)?;
        }
        Ok(b)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.0.join(name)
    }

    fn project(&self) -> PathBuf {
        self.at("projects").join(&self.scenario.project)
    }

    fn journal(&self) -> Hall {
        Hall::new(&self.project().join(".git"))
    }

    /// `program` in the project's folder. It sees none of the person's
    /// `HALL_*` and `GIT_*` variables, which name their home, their
    /// repository or an agent's role, only the bench's own.
    fn command(&self, program: impl AsRef<OsStr>) -> std::process::Command {
        let mut cmd = crate::process::command(program);
        for (k, _) in std::env::vars_os() {
            let name = k.to_string_lossy();
            if name.starts_with("HALL_") || name.starts_with("GIT_") {
                cmd.env_remove(&k);
            }
        }
        for k in crate::web::SCRUB {
            cmd.env_remove(k);
        }
        if self.fake {
            let mut runner = std::ffi::OsString::from("fake:");
            runner.push(self.at("script.json"));
            cmd.env("HALL_RUNNER", runner);
        } else {
            // The person's settings may name it, and the child has its own.
            cmd.env(Tool::Claude.env(), claude());
        }
        if let Some(payer) = &self.payer {
            cmd.env(PAYER, payer);
        }
        // The Builder leaves an item alone in its first minute, in case a
        // session joins it. None does here.
        let now = Timestamp::now() + SignedDuration::from_mins(2);
        cmd.current_dir(self.project())
            .stdin(std::process::Stdio::null())
            .env("HALL_WORKER_NOW", now.to_string())
            .env("HALL_HOME", self.at("home"))
            .env("HALL_ENGINE_HOME", self.at("engines"))
            .env("HALL_NOTIFY_LOG", self.at("notify.log"))
            .env("HALL_UPDATE_CHECK", "off")
            .env("XDG_CONFIG_HOME", self.at("xdg"))
            .env("GIT_CONFIG_GLOBAL", self.at("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.excludesFile")
            .env("GIT_CONFIG_VALUE_0", self.at("ignore"));
        cmd
    }

    /// Runs `hall <args>` as a person would, and returns its reply, or why
    /// it failed.
    fn hall(&self, args: &[&str]) -> CommandReply {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let out = self
            .command(exe)
            .args(args)
            .arg("--json")
            .output()
            .map_err(|e| format!("could not run hall: {e}"))?;
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        if out.status.success() && reply.is_object() {
            if cfg!(windows) && self.fake && args.starts_with(&["project", "new"]) {
                self.require_sandbox().map_err(|e| e.to_string())?;
            }
            return Ok(reply);
        }
        Err(match reply["error"]["message"].as_str() {
            Some(m) => m.to_string(),
            None => format!(
                "hall {} ended with {}: {}",
                args[0],
                out.status,
                clip(&String::from_utf8_lossy(&out.stderr), 300)
            ),
        })
    }

    /// Native Windows has no command sandbox unless the project requires
    /// one, and without it no foundation is built (ADR 0109). The fake
    /// runner starts no agent to confine, so there the project requires one.
    fn require_sandbox(&self) -> Result<()> {
        let path = self.project().join(crate::config::FILE_NAME);
        let mut config: toml_edit::DocumentMut = std::fs::read_to_string(&path)?
            .parse()
            .map_err(|e| HallError::internal(format!("the project's config: {e}")))?;
        config["sandbox"]["mode"] = toml_edit::value("required");
        std::fs::write(&path, config.to_string())?;
        let out = self
            .command("git")
            .args(["commit", "--quiet", "--all", "-m", "chore: a sandbox"])
            .output()?;
        if !out.status.success() {
            let why = clip(&String::from_utf8_lossy(&out.stderr), 300);
            return Err(HallError::internal(format!("git commit: {why}")));
        }
        Ok(())
    }

    /// [`Bench::hall`] on a real engine: a command that may start a run is
    /// refused once a cap of the `person`'s repository is reached. Within a
    /// command, [`Payer`] keeps to the same caps.
    fn metered(&self, person: &Repo, args: &[&str]) -> CommandReply {
        let spends = matches!(
            args,
            ["project", ..] | [.., "builder" | "assayer" | "fixer"]
        );
        if spends {
            crate::budget::check(person, None, ROLE).map_err(|stop| stop.reason)?;
        }
        self.hall(args)
    }

    /// The idea becomes a project, a plan and its items, and the first two
    /// of them, the foundation and a story, are built, reviewed and merged.
    /// Returns the step that didn't get done, if one didn't.
    fn run(&self, hall: impl Fn(&[&str]) -> CommandReply) -> Option<Stopped> {
        let stop = |step: &str, why: String| {
            Some(Stopped {
                step: step.into(),
                why,
            })
        };
        let Scenario { project, idea, .. } = &self.scenario;
        let made = match hall(&["project", "new", project, "--brief", idea]) {
            Ok(r) => r,
            Err(why) => return stop("create", why),
        };
        let Some(plan) = made["plan"]["id"].as_str() else {
            let why = made["planning_failed"].as_str().unwrap_or("it has no plan");
            return stop("plan", why.into());
        };
        let applied = match hall(&["plan", "apply", plan]) {
            Ok(r) => r,
            Err(why) => return stop("apply", why),
        };
        // What a question holds is made only once a person answers it.
        let stories = applied["plan"]["stories"].as_array();
        let asked: Vec<&str> = stories
            .into_iter()
            .flatten()
            .filter_map(|s| s["question"]["text"].as_str())
            .collect();
        if !asked.is_empty() {
            return stop(
                "apply",
                format!("a person has to answer: {}", asked.join(" ")),
            );
        }
        let story = match self
            .deliver("foundation", &hall)
            .and_then(|_| self.deliver("story", &hall))
        {
            Ok(id) => id.to_string(),
            Err(stopped) => return Some(stopped),
        };
        let accepted = hall(&["accept", &story, "--note", "The benchmark's scenario ends"]);
        accepted.err().and_then(|why| stop("accept", why))
    }

    /// The autopilot starts the next item, and the worker it waits for gets
    /// a pass until it is merged. `which` names it in the step that stops.
    fn deliver(
        &self,
        which: &str,
        hall: &impl Fn(&[&str]) -> CommandReply,
    ) -> std::result::Result<ItemId, Stopped> {
        let stop = |step: &str, why: String| Stopped {
            step: format!("{which} {step}"),
            why,
        };
        let journal = self.journal();
        let did = pass(hall, "autopilot").map_err(|why| stop("start", why))?;
        let started = || -> Result<Option<ItemId>> {
            for id in journal.item_ids()? {
                let state = journal.load_item(id)?.state;
                if state != State::Backlog && !state.is_terminal() {
                    return Ok(Some(id));
                }
            }
            Ok(None)
        };
        let id = started()
            .map_err(|e| stop("start", e.to_string()))?
            .ok_or_else(|| {
                let none = || "no item of the backlog can start".into();
                stop("start", did.unwrap_or_else(none))
            })?;
        let mut step = "build";
        for _ in 0..PASSES {
            let item = journal
                .load_item(id)
                .map_err(|e| stop(step, e.to_string()))?;
            let worker;
            (step, worker) = match item.state {
                State::Closed if item.delivered.as_deref() == Some("merged") => return Ok(id),
                State::Development => ("build", "builder"),
                State::Checks | State::Review => ("review", "assayer"),
                State::Fixing => ("review", "fixer"),
                State::Hallmarked => ("merge", "shipper"),
                State::AwaitingYou => {
                    let why = format!("{id} waits for a person to send it to review");
                    return Err(stop("build", why));
                }
                State::Escalated => {
                    let why = item.escalation.unwrap_or_default();
                    return Err(stop("review", format!("{id} waits for a person: {why}")));
                }
                s => return Err(stop("merge", format!("{id} is {s}, and not merged"))),
            };
            if let Some(hold) = item.hold {
                return Err(stop(step, format!("{id} is held: {}", hold.reason)));
            }
            if pass(hall, worker).map_err(|why| stop(step, why))?.is_none() {
                return Err(stop(step, format!("the {worker} leaves {id} alone")));
            }
        }
        Err(stop(step, format!("{id} isn't done after {PASSES} passes")))
    }

    /// Scores the project from its journal, however far the scenario got.
    fn report(&self, stopped: Option<Stopped>, wall_ms: u64) -> Result<BenchOut> {
        let hall = self.journal();
        let mut cost_usd = 0.0;
        let mut stepped_in = 0;
        let mut made = Made::default();
        if hall.exists() {
            for row in Index::synced(&hall)?.usage(UsageBy::Role, None, None)? {
                cost_usd += row.cost_usd;
            }
            for (_, journal) in hall.journal_files()? {
                let events = hall.read(&journal)?;
                let asked = |e: &&Event| matches!(e.body, Body::Question { .. });
                stepped_in += events.iter().filter(asked).count() as u32;
            }
            made = Made::read(&hall)?;
            stepped_in += made.items.iter().filter(|i| i.waits).count() as u32;
        }
        let checks: Vec<CheckOut> = self
            .scenario
            .checks
            .iter()
            .map(|c| {
                let why = made.fails(&c.check);
                CheckOut {
                    name: c.name.clone(),
                    passed: why.is_none(),
                    why,
                }
            })
            .collect();
        Ok(BenchOut {
            scenario: self.scenario.name.clone(),
            passed: stopped.is_none() && checks.iter().all(|c| c.passed),
            stopped,
            checks,
            cost_usd,
            wall_ms,
            stepped_in,
        })
    }
}

/// The person's `claude`. The commands run in another folder, so a relative
/// path is made absolute; a bare name is found on PATH there too.
fn claude() -> PathBuf {
    let bin = PathBuf::from(Tool::Claude.command());
    match bin.components().count() {
        0 | 1 => bin,
        _ => std::path::absolute(&bin).unwrap_or(bin),
    }
}

/// One pass of `worker`: what it did, None when it had nothing to do, or why
/// it can't go on.
fn pass(
    hall: &impl Fn(&[&str]) -> CommandReply,
    worker: &str,
) -> std::result::Result<Option<String>, String> {
    let reply = hall(&["daemon", "run", "--once", "--only", worker])?;
    let step = &reply["steps"][0];
    let text = |k: &str| step[k].as_str().unwrap_or_default().to_string();
    if step["error"].is_string() {
        return Err(text("error"));
    }
    match step["progress"].as_str() {
        Some("worked") => Ok(Some(text("what"))),
        Some("pause") => Err(text("reason")),
        _ => Ok(None),
    }
}

/// What the scenario made: its items, and which one is the foundation.
#[derive(Default)]
struct Made {
    items: Vec<MadeItem>,
    foundation: Option<ItemId>,
}

/// An item, as far as the checks look at it.
struct MadeItem {
    id: ItemId,
    title: String,
    after: Vec<ItemId>,
    criteria: Vec<String>,
    merged: bool,
    accepted: bool,
    /// It stopped until a person does something.
    waits: bool,
}

impl Made {
    fn read(hall: &Hall) -> Result<Made> {
        let mut items = Vec::new();
        for id in hall.item_ids()? {
            let item = hall.load_item(id)?;
            items.push(MadeItem {
                id,
                title: item.title,
                after: item.after,
                criteria: criteria_of(&hall.read_item(id)?),
                merged: item.delivered.as_deref() == Some("merged"),
                accepted: item.accepted.is_some(),
                waits: item.hold.is_some()
                    || matches!(item.state, State::AwaitingYou | State::Escalated),
            });
        }
        let foundation = plans::all(hall).iter().find_map(foundation);
        Ok(Made { items, foundation })
    }

    /// Why the items don't pass a check, or None when they do.
    fn fails(&self, rule: &Rule) -> Option<String> {
        let named = |wrong: &dyn Fn(&MadeItem) -> bool| {
            let ids: Vec<String> = self
                .items
                .iter()
                .filter(|i| wrong(i))
                .map(|i| format!("{} \"{}\"", i.id, i.title))
                .collect();
            (!ids.is_empty()).then(|| ids.join(", "))
        };
        if self.items.is_empty() {
            return Some("no item was made".into());
        }
        match rule {
            Rule::FoundationFirst => {
                let Some(first) = self.foundation else {
                    return Some("no foundation was made".into());
                };
                // Nothing waits in a circle, so all but one waiting means
                // that all of them end up waiting for that one.
                named(&|i| i.after.is_empty() != (i.id == first))
                    .map(|ids| format!("out of order: {ids}"))
            }
            Rule::Backlog { at_least } => {
                // Each one went there first, whatever became of it since.
                let n = self.items.len();
                (n < *at_least).then(|| format!("it has {n}, not {at_least} or more"))
            }
            Rule::Criteria => named(&|i| i.criteria.is_empty()).map(|ids| format!("none in {ids}")),
            Rule::Keeps(wordings) => {
                let says = |i: &MadeItem| {
                    let text = plain(&format!("{}\n{}", i.title, i.criteria.join("\n")));
                    wordings.iter().any(|w| text.contains(&plain(w)))
                };
                (!self.items.iter().any(says))
                    .then(|| format!("no item says any of: {}", wordings.join(" | ")))
            }
            Rule::FoundationMerged => {
                let merged = |i: &MadeItem| Some(i.id) == self.foundation && i.merged;
                (!self.items.iter().any(merged)).then(|| "it isn't on the base".into())
            }
            Rule::StoryAccepted => {
                let accepted =
                    |i: &MadeItem| Some(i.id) != self.foundation && i.merged && i.accepted;
                (!self.items.iter().any(accepted)).then(|| "no story is".into())
            }
        }
    }
}

/// The item a plan's foundation became.
fn foundation(plan: &Plan) -> Option<ItemId> {
    let n = plan.decisions.iter().find(|d| d.foundation)?.n;
    let a = plan.applied.iter().find(|a| a.decision == n)?;
    Some(a.item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;

    fn on_fake() -> Bench {
        let scenario = set().unwrap().scenarios.remove(0);
        Bench::create(scenario, Some(FakeScript::default())).unwrap()
    }

    #[test]
    fn command_errors_stop_at_the_failed_step_with_a_full_report() {
        let b = on_fake();
        let checks: Vec<_> = b
            .scenario
            .checks
            .iter()
            .map(|c| json!({"name": c.name, "passed": false, "why": "no item was made"}))
            .collect();
        for (step, why) in [("create", "cannot create"), ("apply", "cannot apply")] {
            let reply = execute(&b, |args| match args {
                ["project", "new", ..] if step == "create" => Err(why.into()),
                ["project", "new", ..] => Ok(json!({"plan": {"id": "P1"}})),
                ["plan", "apply", "P1"] => Err(why.into()),
                _ => panic!("unexpected command: {args:?}"),
            })
            .unwrap();
            assert_eq!(reply.exit, 6);
            assert_eq!(
                reply.value,
                json!({
                    "scenario": "idea-to-story", "passed": false,
                    "stopped": {"step": step, "why": why}, "checks": checks,
                    "cost_usd": 0.0, "wall_ms": reply.value["wall_ms"].as_u64().unwrap(),
                    "stepped_in": 0,
                    "next": ["hall bench --scenario idea-to-story", "hall help --json"]
                })
            );
        }
    }

    /// Runs the scenario on two items whose journals the commands move on.
    /// `instead` may answer a command itself: it gets the worker's name,
    /// which call of it this is, and a way to add an event to the item.
    fn simulate(
        b: &Bench,
        instead: impl Fn(&str, usize, &dyn Fn(Value)) -> Option<CommandReply>,
    ) -> Option<Stopped> {
        let sha = "a".repeat(40);
        let journal = b.journal();
        let add = |id: u32, body: Value| {
            let mut e = json!({"v": 1, "t": Timestamp::now(), "actor": "t",
                               "item": ItemId(id).to_string()});
            e.as_object_mut()
                .unwrap()
                .extend(body.as_object().unwrap().clone());
            let e: Event = serde_json::from_value(e).unwrap();
            journal.append_item(ItemId(id), &e).unwrap();
        };
        let calls = RefCell::new(BTreeMap::<String, usize>::new());
        let item = Cell::new(0);
        b.run(|args| {
            let name = match args {
                ["accept", ..] => "accept",
                _ => args[args.len() - 1],
            };
            let mut calls = calls.borrow_mut();
            let n = calls.entry(name.into()).or_default();
            *n += 1;
            let id = item.get();
            if let Some(reply) = instead(name, *n, &|body| add(id, body)) {
                return reply;
            }
            match name {
                "autopilot" => {
                    item.set(id + 1);
                    add(
                        id + 1,
                        json!({"event": "started", "branch": "b", "worktree": "/w",
                               "base": "main", "reason": "next"}),
                    );
                }
                "builder" => add(id, json!({"event": "ready", "sha": sha, "round": 1})),
                "assayer" if *n % 2 == 1 => add(
                    id,
                    json!({"event": "checks", "sha": sha, "round": 1, "passed": true}),
                ),
                "assayer" => {
                    add(
                        id,
                        json!({"event": "verdict", "sha": sha, "round": 1,
                               "verdict": "approve", "summary": ""}),
                    );
                    add(id, json!({"event": "hallmarked", "sha": sha, "round": 1}));
                }
                "fixer" => add(id, json!({"event": "fix_submitted", "sha": sha})),
                "shipper" => {
                    add(
                        id,
                        json!({"event": "merged_locally", "sha": sha, "base": "main"}),
                    );
                    add(id, json!({"event": "shipped", "sha": sha}));
                }
                "accept" => assert_eq!(args[1], "H-0002"),
                "P1" => {
                    for id in [1, 2] {
                        add(
                            id,
                            json!({"event": "created", "title": "T", "branch": "",
                                   "worktree": "", "base": "main", "backlog": {}}),
                        );
                    }
                    return Ok(json!({"plan": {"stories": []}}));
                }
                _ => return Ok(json!({"plan": {"id": "P1"}})),
            }
            worked()
        })
    }

    fn worked() -> CommandReply {
        Ok(json!({"steps": [{"progress": "worked", "what": "it"}]}))
    }

    /// The first review asks for changes: the fixer gets the item, and then
    /// the assayer again.
    #[test]
    fn a_rejected_review_goes_to_the_fixer_and_no_person_steps_in() {
        for broken in [false, true] {
            let b = on_fake();
            let passes = RefCell::new(Vec::new());
            let stopped = simulate(&b, |name, n, add| {
                passes.borrow_mut().push(name.to_string());
                match name {
                    "assayer" if n == 2 => {
                        add(json!({"event": "verdict", "sha": "a", "round": 1,
                                   "verdict": "changes", "summary": "No test"}));
                        Some(worked())
                    }
                    "fixer" if broken => Some(Err("it broke".into())),
                    _ => None,
                }
            });
            let passes = passes.into_inner();
            // After the project and its plan.
            let want = ["autopilot", "builder", "assayer", "assayer", "fixer"];
            assert_eq!(passes[2..7], want);
            if !broken {
                assert_eq!(passes[7..10], ["assayer", "assayer", "shipper"]);
            }
            let out = b.report(stopped, 0).unwrap();
            assert_eq!(out.stepped_in, 0);
            assert_eq!(
                out.stopped.map(|s| (s.step, s.why)),
                broken.then(|| ("foundation review".into(), "it broke".into()))
            );
        }
    }

    #[test]
    fn an_item_that_waits_for_a_person_stops_the_run_and_counts() {
        for (worker, nth, event, step, why) in [
            (
                "builder",
                1,
                json!({"event": "proposed_ready", "sha": "a", "summary": "Built"}),
                "foundation build",
                "H-0001 waits for a person to send it to review",
            ),
            (
                "assayer",
                2,
                json!({"event": "verdict", "sha": "a", "round": 1, "verdict": "changes",
                       "escalated": true, "summary": "Rejected too often"}),
                "foundation review",
                "H-0001 waits for a person: Rejected too often",
            ),
        ] {
            let b = on_fake();
            let stopped = simulate(&b, |name, n, add| {
                (name == worker && n == nth).then(|| {
                    add(event.clone());
                    worked()
                })
            });
            let out = b.report(stopped, 0).unwrap();
            assert_eq!(out.stepped_in, 1, "{step}");
            let stopped = out.stopped.expect(step);
            assert_eq!((stopped.step.as_str(), &*stopped.why), (step, why));
        }
    }

    /// Every step after the plan, stopped in turn by a command that fails or
    /// by one that does nothing.
    #[test]
    fn a_stop_is_named_at_every_step_after_the_plan() {
        let steps = [
            ("foundation start", "autopilot", 0),
            ("foundation build", "builder", 0),
            ("foundation review", "assayer", 0),
            ("foundation merge", "shipper", 0),
            ("story start", "autopilot", 1),
            ("story build", "builder", 1),
            ("story review", "assayer", 3),
            ("story merge", "shipper", 1),
            ("accept", "accept", 0),
        ];
        // Stops after `at` calls of `broken`: with an error, or idle.
        let scenario = |broken: &str, at: usize, idle: bool| {
            simulate(&on_fake(), |name, n, _| {
                (name == broken && n == at + 1).then(|| match idle {
                    true => Ok(json!({"steps": [{"progress": "idle"}]})),
                    false => Err("it broke".into()),
                })
            })
        };
        let stopped = scenario("nothing", 0, false).map(|s| (s.step, s.why));
        assert_eq!(stopped, None);
        for (step, broken, at) in steps {
            let stopped = scenario(broken, at, false).expect(step);
            assert_eq!((stopped.step.as_str(), &*stopped.why), (step, "it broke"));
            if broken != "accept" {
                let stopped = scenario(broken, at, true).expect(step);
                assert_eq!(stopped.step, step);
                assert!(!stopped.why.is_empty());
            }
        }
    }

    #[test]
    fn the_set_is_consistent() {
        let set = set().unwrap();
        assert_eq!(set.scenarios[0].name, "idea-to-story");
        let names: BTreeSet<&str> = set.scenarios.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names.len(), set.scenarios.len(), "names are unique");
        for s in &set.scenarios {
            assert!(!s.checks.is_empty(), "{}", s.name);
            let checks: BTreeSet<&str> = s.checks.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(checks.len(), s.checks.len(), "{}: names are unique", s.name);
            for c in &s.checks {
                if let Rule::Keeps(w) = &c.check {
                    assert!(!w.is_empty(), "{}: no wording", c.name);
                }
            }
        }
    }

    #[test]
    fn a_failed_rule_names_the_items() {
        let item = |n: u32, after: &[u32], criteria: &[&str]| MadeItem {
            id: ItemId(n),
            title: format!("Story {n}"),
            merged: false,
            accepted: false,
            waits: false,
            after: after.iter().map(|n| ItemId(*n)).collect(),
            criteria: criteria.iter().map(|c| c.to_string()).collect(),
        };
        let mut made = Made {
            items: vec![item(1, &[], &["a"]), item(2, &[1], &["b"])],
            foundation: Some(ItemId(1)),
        };
        assert_eq!(made.fails(&Rule::FoundationFirst), None);
        assert_eq!(made.fails(&Rule::Criteria), None);
        made.items.push(item(3, &[], &[]));
        for rule in [Rule::FoundationFirst, Rule::Criteria] {
            let why = made.fails(&rule).unwrap();
            assert!(why.ends_with(" H-0003 \"Story 3\""), "{why}");
        }
        // Accepting the foundation is not accepting a story.
        made.items[0].merged = true;
        made.items[0].accepted = true;
        assert_eq!(made.fails(&Rule::FoundationMerged), None);
        assert!(made.fails(&Rule::StoryAccepted).is_some());
        made.items[1].accepted = true;
        assert!(made.fails(&Rule::StoryAccepted).is_some(), "not merged");
        made.items[1].merged = true;
        assert_eq!(made.fails(&Rule::StoryAccepted), None);
        made.items[1].accepted = false;
        assert!(made.fails(&Rule::StoryAccepted).is_some(), "not accepted");
        made.foundation = None;
        assert!(made.fails(&Rule::FoundationMerged).is_some());
        assert!(made.fails(&Rule::FoundationFirst).is_some());
        // Nothing made passes nothing.
        let none = Made::default();
        assert!(none.fails(&Rule::Criteria).is_some());
        assert!(none.fails(&Rule::Backlog { at_least: 0 }).is_some());
    }

    #[test]
    fn the_text_report_is_pinned() {
        let check = |name: &str, why: Option<&str>| CheckOut {
            name: name.into(),
            passed: why.is_none(),
            why: why.map(String::from),
        };
        let mut out = BenchOut {
            scenario: "idea-to-story".into(),
            passed: true,
            stopped: None,
            checks: vec![check("one", None)],
            cost_usd: 0.05,
            wall_ms: 1240,
            stepped_in: 0,
        };
        assert_eq!(
            out.render(),
            "idea-to-story passed\n\nok    one\n\n\
             1 of 1 checks · $0.05 · 1.2s · a person stepped in 0×\n"
        );
        out.passed = false;
        out.stepped_in = 1;
        out.stopped = Some(Stopped {
            step: "apply".into(),
            why: "a person has to answer: Why?".into(),
        });
        out.checks.push(check("two", Some("it has 2")));
        assert_eq!(
            out.render(),
            "idea-to-story failed\n\nstopped at apply: a person has to answer: Why?\n\
             ok    one\nFAIL  two: it has 2\n\n\
             1 of 2 checks · $0.05 · 1.2s · a person stepped in 1×\n"
        );
    }
}
