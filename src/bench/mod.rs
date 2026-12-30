//! `hall bench`: runs a scenario of the whole factory in a throwaway project
//! and scores it (ADR 0087).
//!
//! The set (`scenarios.json`) is embedded: an idea, and the checks that say
//! what it must have become. The bench does what a person would, with the
//! same commands, and code reads the result from the project's journal; no
//! model judges it. For now a scenario ends once its plan is applied, and
//! runs only on the fake runner, which tests the flow and spends nothing.
//!
//! Every command is a process of its own, because its environment is what
//! keeps the person's projects out of reach ([`Bench::hall`]).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cli::BenchArgs;
use crate::error::{ErrorCode, HallError, Result};
use crate::event::{Body, criteria_of};
use crate::index::{Index, UsageBy};
use crate::item::{ItemId, State};
use crate::journal::Hall;
use crate::output::{Render, Response, clip};
use crate::planner_eval::{Project, plain};
use crate::plans::{self, Plan};
use crate::runner::FakeScript;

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
    /// At least this many items wait in the backlog.
    Backlog { at_least: usize },
    /// Every item has acceptance criteria.
    Criteria,
    /// An item's title or criteria say it, in any one of these wordings.
    Keeps(Vec<String>),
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
    /// How often a person had to step in: the questions put to them.
    pub stepped_in: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Stopped {
    /// `create`, `plan` or `apply`.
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

pub fn bench(a: BenchArgs) -> Result<Response> {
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
    let script = fake_script(&scenario.name)?;
    let b = Bench::create(scenario, script)?;
    execute(&b, |args| b.hall(args))
}

type CommandReply = std::result::Result<Value, String>;

fn execute(b: &Bench, hall: impl Fn(&[&str]) -> CommandReply) -> Result<Response> {
    let start = Instant::now();
    let stopped = b.run(hall);
    let wall_ms = start.elapsed().as_millis() as u64;
    let out = b.report(stopped, wall_ms)?;

    let passed = out.passed;
    let again = format!("hall bench --scenario {}", out.scenario);
    let mut resp = Response::new(out, vec![again, "hall help --json".into()]);
    if !passed {
        resp.exit = ErrorCode::ChecksFailed.exit_code();
    }
    Ok(resp)
}

/// The fake runner's script, or a refusal: nothing else may answer a run.
fn fake_script(scenario: &str) -> Result<FakeScript> {
    let refuse = |why: String| {
        HallError::usage(why).next([format!(
            "HALL_RUNNER=fake:<script.json> hall bench --scenario {scenario}"
        )])
    };
    let runner = std::env::var("HALL_RUNNER").unwrap_or_default();
    let path = match runner.strip_prefix("fake:") {
        Some(p) if !p.is_empty() => std::path::absolute(p)?,
        _ => {
            return Err(refuse(
                "hall bench runs only on the fake runner: name its script in HALL_RUNNER".into(),
            ));
        }
    };
    let bad = |e: String| refuse(format!("the script {}: {e}", crate::paths::display(&path)));
    let text = std::fs::read_to_string(&path).map_err(|e| bad(e.to_string()))?;
    let mut script: FakeScript = serde_json::from_str(&text).map_err(|e| bad(e.to_string()))?;
    // The bench runs a copy, and a fixture is relative to the original.
    for step in &mut script.steps {
        if !step.files.is_empty() || !step.run.is_empty() {
            return Err(bad("hall bench forbids nonempty files or run fields".into()));
        }
        if let Some(f) = &mut step.fixture {
            *f = crate::paths::display(&path.with_file_name(&*f));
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
}

impl Bench {
    fn create(scenario: Scenario, script: FakeScript) -> Result<Bench> {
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
        let b = Bench { scenario, folder };
        std::fs::create_dir(b.at("home"))?;
        std::fs::create_dir_all(b.project())?;
        let mut config = toml_edit::DocumentMut::new();
        config["projects"]["root"] = toml_edit::value(crate::paths::display(&b.at("projects")));
        std::fs::write(b.at("home").join("config.toml"), config.to_string())?;
        // Git starts no upkeep that would outlive the run.
        let git = "[gc]\n\tauto = 0\n[maintenance]\n\tauto = false\n";
        std::fs::write(b.at("gitconfig"), git)?;
        std::fs::write(b.at("ignore"), "")?;
        let script = serde_json::to_string(&script)
            .map_err(|e| HallError::internal(format!("the script doesn't serialize: {e}")))?;
        std::fs::write(b.at("script.json"), script)?;
        Ok(b)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.0.join(name)
    }

    fn project(&self) -> PathBuf {
        self.at("projects").join(&self.scenario.project)
    }

    /// Runs `hall <args>` as a person would, in the empty folder, and
    /// returns its reply, or why it failed. It sees none of the person's
    /// `HALL_*` and `GIT_*` variables, which name their home, their
    /// repository or an agent's role, only the bench's own.
    fn hall(&self, args: &[&str]) -> CommandReply {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = crate::process::command(exe);
        for (k, _) in std::env::vars_os() {
            let name = k.to_string_lossy();
            if name.starts_with("HALL_") || name.starts_with("GIT_") {
                cmd.env_remove(&k);
            }
        }
        for k in crate::web::SCRUB {
            cmd.env_remove(k);
        }
        let mut runner = std::ffi::OsString::from("fake:");
        runner.push(self.at("script.json"));
        let out = cmd
            .args(args)
            .arg("--json")
            .current_dir(self.project())
            .stdin(std::process::Stdio::null())
            .env("HALL_RUNNER", runner)
            .env("HALL_HOME", self.at("home"))
            .env("HALL_ENGINE_HOME", self.at("engines"))
            .env("HALL_NOTIFY_LOG", self.at("notify.log"))
            .env("HALL_UPDATE_CHECK", "off")
            .env("XDG_CONFIG_HOME", self.at("xdg"))
            .env("GIT_CONFIG_GLOBAL", self.at("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.excludesFile")
            .env("GIT_CONFIG_VALUE_0", self.at("ignore"))
            .output()
            .map_err(|e| format!("could not run hall: {e}"))?;
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        if out.status.success() && reply.is_object() {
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

    /// The idea becomes a project, a plan and its items. Returns the step
    /// that didn't get done, if one didn't.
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
        if asked.is_empty() {
            return None;
        }
        stop(
            "apply",
            format!("a person has to answer: {}", asked.join(" ")),
        )
    }

    /// Scores the project from its journal, however far the scenario got.
    fn report(&self, stopped: Option<Stopped>, wall_ms: u64) -> Result<BenchOut> {
        let hall = Hall::new(&self.project().join(".git"));
        let mut cost_usd = 0.0;
        let mut stepped_in = 0;
        let mut made = Made::default();
        if hall.exists() {
            for row in Index::synced(&hall)?.usage(UsageBy::Role, None, None)? {
                cost_usd += row.cost_usd;
            }
            for (_, journal) in hall.journal_files()? {
                let events = hall.read(&journal)?;
                let asked = |e: &&crate::event::Event| matches!(e.body, Body::Question { .. });
                stepped_in += events.iter().filter(asked).count() as u32;
            }
            made = Made::read(&hall)?;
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
    state: State,
    after: Vec<ItemId>,
    criteria: Vec<String>,
}

impl Made {
    fn read(hall: &Hall) -> Result<Made> {
        let mut items = Vec::new();
        for id in hall.item_ids()? {
            let item = hall.load_item(id)?;
            items.push(MadeItem {
                id,
                title: item.title,
                state: item.state,
                after: item.after,
                criteria: criteria_of(&hall.read_item(id)?),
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
                let n = self
                    .items
                    .iter()
                    .filter(|i| i.state == State::Backlog)
                    .count();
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
    use std::collections::BTreeSet;

    #[test]
    fn command_errors_stop_at_the_failed_step_with_a_full_report() {
        use serde_json::json;

        let scenario = set().unwrap().scenarios.remove(0);
        let b = Bench::create(scenario, FakeScript::default()).unwrap();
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
            state: State::Backlog,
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
        made.foundation = None;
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
