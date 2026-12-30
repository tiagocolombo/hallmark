//! `hall init`: set up a repository. Safe to repeat; it never overwrites.
//! On a terminal, a repo without `.hallmark.toml` is asked about every
//! setting first, or to skip for the defaults (ADR 0055); `--defaults`, or
//! no terminal, writes the defaults without a question.

use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cli::InitArgs;
use crate::config::{self, CaptureMode, Config};
use crate::error::{HallError, Result};
use crate::index::Index;
use crate::output::{Mode, Render, Response};
use crate::paths;
use crate::repo::{Repo, user_dir};
use crate::settings::Scope;
use crate::{detect, git};

use super::wizard;

pub const MARK_START: &str = "<!-- hallmark:start -->";
pub const MARK_END: &str = "<!-- hallmark:end -->";

pub const CLAUDE_SECTION: &str = "## Hallmark
Changes to this repo's code are tracked with Hallmark.
Only a clear, concise requirement to build or change
something in the app becomes an item: start it with
`hall new`, or `hall adopt` for an existing branch.
Questions, documents, architecture, requirements and
plans are not items: answer or write them directly.
Never push: work reaches GitHub only through review.
`hall help --json` lists every command.";

const REVIEW_STUB: &str = "# Review notes for Hallmark

The principal engineer reads this file from the base branch before every
review. Keep it short. Say what a failure looks like in this repo, which
paths get the deepest review and which to leave alone, and the invariants
that aren't written down elsewhere. To change how the reviewer, the fixer or
your sessions work here, add a skill under `.hallmark/skills/<name>/SKILL.md`
(`hall doctor` lists them).

## What failure looks like here

<!-- e.g. for docs: a claim that doesn't match the code; for config: a
request routed to the wrong service -->

## Sensitive paths

<!-- e.g. apps/api/src/billing/** gets the deepest review -->

## Paths to skip

<!-- e.g. docs/generated/** is built from the schema; the review leaves it out -->

## Invariants

<!-- e.g. every query goes through the tenant-scoped client -->
";

#[derive(Debug, Serialize, JsonSchema)]
pub struct InitOut {
    pub repo: String,
    pub root: String,
    /// Where the journal lives (never committed).
    pub journal: String,
    pub base: String,
    pub gates: Vec<String>,
    pub capture: CaptureMode,
    /// Files written by this run.
    pub created: Vec<String>,
    /// Files that already existed and were left alone.
    pub unchanged: Vec<String>,
    /// What the wizard set in `.hallmark.toml`, as `key = value`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
    /// Git hooks status when `--git-hooks` was requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_hooks: Option<crate::git_hooks::GitHooksStatus>,
}

impl Render for InitOut {
    fn render(&self) -> String {
        let mut s = format!("Hallmark is set up in {}.\n\n", self.repo);
        s.push_str(&format!("  base     {}\n", self.base));
        s.push_str(&format!("  capture  {}\n", self.capture.as_str()));
        if self.gates.is_empty() {
            s.push_str("  gates    none found; add them to .hallmark.toml\n");
        } else {
            s.push_str(&format!("  gates    {}\n", self.gates.join(" · ")));
        }
        s.push_str(&format!("  journal  {}\n", self.journal));
        if let Some(ref gh) = self.git_hooks {
            s.push_str(&format!("  hooks    {}\n", gh.detail));
        }
        for k in &self.settings {
            s.push_str(&format!("  set      {k}\n"));
        }
        for c in &self.created {
            s.push_str(&format!("  wrote    {c}\n"));
        }
        for u in &self.unchanged {
            s.push_str(&format!("  kept     {u}\n"));
        }
        s
    }
}

pub fn init(cwd: &Path, a: InitArgs, mode: Mode) -> Result<Response> {
    set_up(cwd, a, mode, true)
}

pub(super) fn adoption_command(created: &[String]) -> String {
    adoption_hint(created, cfg!(windows))
}

fn adoption_hint(created: &[String], windows: bool) -> String {
    // Neither cmd nor PowerShell treats arbitrary double-quoted paths literally.
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./".contains(c);
    if windows && created.iter().any(|p| !p.chars().all(safe)) {
        return "Stage the listed files manually and commit them to adopt Hallmark.".into();
    }
    let paths = created
        .iter()
        .map(|p| super::new::shell_quote(p))
        .collect::<Vec<_>>()
        .join(" ");
    format!("git --literal-pathspecs add -- {paths} && git commit -m \"Adopt Hallmark\"")
}

/// [`init`], with the choice of leaving the registry alone: `hall project`
/// writes its own entry once everything else has worked.
pub(super) fn set_up(cwd: &Path, a: InitArgs, mode: Mode, list: bool) -> Result<Response> {
    let repo = Repo::discover(cwd)?;
    let root = repo.toplevel.clone();
    let mut created = Vec::new();
    let mut unchanged = Vec::new();
    let mut settings = Vec::new();
    let mut refused = Vec::new();

    let config_path = root.join(config::FILE_NAME);
    let (base, gates, capture) = if config_path.is_file() {
        unchanged.push(config::FILE_NAME.to_string());
        let c = Config::parse(&fs::read_to_string(&config_path)?)?;
        (c.base.clone(), c.gate_commands(), c.capture.mode)
    } else {
        let base = a
            .base
            .clone()
            .unwrap_or_else(|| git::default_branch(&repo.main_root));
        let gates = detect::gates(&root);
        let capture = a.capture.unwrap_or_default();
        // The wizard asks before anything is written, so cancelling it
        // leaves the repo as it was.
        let plan = if !wizard::asks(false, a.defaults, true, wizard::can_ask(mode)) {
            None
        } else {
            let mut ctx = wizard::context(cwd);
            for e in ctx.entries.iter_mut().filter(|e| e.scope == Scope::Repo) {
                match e.key.as_str() {
                    "base" => e.value = base.clone().into(),
                    "capture.mode" => e.value = capture.as_str().into(),
                    _ => {}
                }
            }
            Some(wizard::run(
                &ctx,
                wizard::Ask::INIT,
                std::io::stdin().lock(),
                std::io::stderr(),
            )?)
        };
        created.push(config::FILE_NAME.to_string());
        let (b, g, c, done, failed) =
            write_initial(&config_path, &base, &gates, capture, plan.as_ref())?;
        settings = done;
        refused = failed;
        (b, g, c)
    };

    let review = root.join(".hallmark").join("review.md");
    if review.is_file() {
        unchanged.push(".hallmark/review.md".into());
    } else {
        fs::create_dir_all(review.parent().expect("has parent"))?;
        fs::write(&review, REVIEW_STUB)?;
        created.push(".hallmark/review.md".into());
    }

    if !a.no_claude_md {
        // Two of these names can be one file, through a link.
        let mut seen = std::collections::HashSet::new();
        let real_root = dunce::canonicalize(&root).unwrap_or_else(|_| root.clone());
        for name in ["CLAUDE.md", "AGENTS.md", "GEMINI.md"] {
            let path = crate::integrations::check_path(&root, &root.join(name))?;
            if !seen.insert(path.clone()) {
                continue;
            }
            // The file that changes is the one to commit, not the link.
            let target = path
                .strip_prefix(&real_root)
                .map_or_else(|_| name.to_string(), paths::display);
            let before = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e.into()),
            };
            let after =
                upsert_section(&before).map_err(|e| HallError::usage(format!("{target} {e}")))?;
            if after == before {
                unchanged.push(target);
            } else {
                crate::integrations::write_atomic(&path, &after)?;
                created.push(target);
            }
        }
    }

    repo.hall.create()?;
    Index::synced(&repo.hall)?;
    let git_hooks = if a.git_hooks {
        let exe = paths::normalize(&std::env::current_exe()?);
        Some(crate::git_hooks::install(&repo, &exe, false)?)
    } else {
        None
    };
    if list {
        register(&repo.main_root, &repo.name)?;
    }

    let out = InitOut {
        repo: repo.name.clone(),
        root: paths::display(&root),
        journal: paths::display(&repo.hall.root),
        base,
        gates,
        capture,
        created: created.clone(),
        unchanged,
        settings,
        git_hooks,
    };
    let mut next = Vec::new();
    if !created.is_empty() {
        next.push(adoption_command(&created));
    }
    for r in &refused {
        next.push(format!("hall config set {r}"));
    }
    next.extend(["hall doctor".to_string(), "hall new \"<request>\"".into()]);
    Ok(Response::new(out, next))
}

/// What [`write_initial`] did: the base, gates and capture mode the file now
/// has, the answers applied (`key = value`), and the answers refused
/// (`key <value>  # why`).
type Initial = (String, Vec<String>, CaptureMode, Vec<String>, Vec<String>);

/// Writes the initial `.hallmark.toml`, then applies the confirmed answers
/// through the code `hall config set` uses, so the file keeps its comments.
/// An answer that doesn't apply is reported, and the others still go in.
fn write_initial(
    path: &Path,
    base: &str,
    gates: &[String],
    capture: CaptureMode,
    plan: Option<&wizard::Plan>,
) -> Result<Initial> {
    fs::write(path, config::render_initial(base, gates, capture))?;
    let mut done = Vec::new();
    let mut refused = Vec::new();
    for c in plan.iter().flat_map(|p| &p.changes) {
        if c.scope != Scope::Repo {
            continue;
        }
        match super::config::write(Scope::Repo, path, &c.key, c.value.clone()) {
            Ok(_) => done.push(c.shown()),
            Err(e) => {
                let v = c.value.as_ref().map(|v| v.to_string()).unwrap_or_default();
                refused.push(format!(
                    "{} {}  # not applied: {}",
                    c.key,
                    v.trim(),
                    e.message
                ));
            }
        }
    }
    let c = Config::parse(&fs::read_to_string(path)?)?;
    Ok((
        c.base.clone(),
        c.gate_commands(),
        c.capture.mode,
        done,
        refused,
    ))
}

/// Adds or refreshes the Hallmark section between its markers.
pub fn upsert_section(text: &str) -> std::result::Result<String, String> {
    upsert(text, CLAUDE_SECTION)
}

/// [`upsert_section`] with another `body`.
pub fn upsert(text: &str, body: &str) -> std::result::Result<String, String> {
    let block = format!("{MARK_START}\n{body}\n{MARK_END}");
    let mut starts = text.match_indices(MARK_START);
    let mut ends = text.match_indices(MARK_END);
    match (starts.next(), ends.next()) {
        (None, None) => {}
        (Some((s, _)), Some((e, _)))
            if s < e && starts.next().is_none() && ends.next().is_none() =>
        {
            return Ok(format!(
                "{}{block}{}",
                &text[..s],
                &text[e + MARK_END.len()..]
            ));
        }
        _ => return Err("has unmatched, reversed or duplicate Hallmark markers".into()),
    }
    if text.trim().is_empty() {
        return Ok(format!("{block}\n"));
    }
    let sep = if text.ends_with("\n\n") {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    Ok(format!("{text}{sep}{block}\n"))
}

/// The project registry (`<user data dir>/hallmark/repos.json`, ADR 0080):
/// every folder hall builds in. The daemon, the terminal app and hall web
/// read it; `hall init` and `hall project` write it.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    pub repos: Vec<RegisteredRepo>,
}

/// One project. Entries written before 0.4 carry only `name` and `path`, and
/// read as an added project shipping to GitHub, on Assisted, with local
/// memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RegisteredRepo {
    pub name: String,
    /// The main checkout.
    pub path: String,
    /// Where finished work goes (ADR 0083).
    #[serde(default)]
    pub target: Target,
    /// You set `target` yourself (`hall config set target`). `hall project
    /// add` only infers one from the remotes, which changes nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub target_chosen: bool,
    /// Who starts items, says "ready" and merges (ADR 0084).
    #[serde(default = "Autopilot::unrecorded")]
    pub autopilot: Autopilot,
    /// Where the project memory is kept (ADR 0077).
    #[serde(default)]
    pub memory: MemoryPlace,
    /// Made by `hall project new`, or an existing repository added.
    #[serde(default)]
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<jiff::Timestamp>,
    /// The name before the last `hall project rename`, so running that
    /// rename again is recognised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_name: Option<String>,
}

/// Where finished work goes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// Merged into the base on this machine.
    Local,
    /// A pull request on GitHub.
    #[default]
    Github,
}

/// Who starts items, says "ready" and merges.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum Autopilot {
    /// You do all three.
    Manual,
    /// You start items; the agent says "ready"; you or the merger merge.
    Assisted,
    /// The backlog starts within the WIP limit; the agent says "ready"; the
    /// merger merges. Every project registers with it (ADR 0102).
    #[default]
    Autopilot,
}

impl Autopilot {
    /// The level where the registry has none: an entry from before 0.4, or a
    /// repository that isn't registered. Not the default, so an update never
    /// starts a backlog (ADR 0102).
    pub fn unrecorded() -> Autopilot {
        Autopilot::Assisted
    }
}

impl Target {
    /// Where the work of the project at `root` goes until someone chooses.
    pub fn inferred(root: &Path) -> Target {
        if git::has_github_remote(root) {
            Target::Github
        } else {
            Target::Local
        }
    }
}

/// Where the project memory is kept.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPlace {
    /// Next to the journal, on this machine.
    #[default]
    Local,
    /// In the repository too, through records items.
    Repo,
}

/// How the project came to be registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Made by `hall project new`.
    Created,
    /// An existing repository: `hall project add` or `hall init`.
    #[default]
    Added,
}

impl Registry {
    pub fn path() -> std::path::PathBuf {
        user_dir().join("repos.json")
    }

    /// The registry, or an empty one when the file is missing or unreadable.
    pub fn load() -> Registry {
        fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Writes it whole, through a temporary file, so a reader never sees half
    /// of it. A file there that doesn't parse is kept as `repos.json.bak`.
    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        fs::create_dir_all(path.parent().expect("has parent"))?;
        if let Ok(old) = fs::read_to_string(&path)
            && serde_json::from_str::<Registry>(&old).is_err()
        {
            fs::write(path.with_extension("json.bak"), old)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn by_path(&self, root: &Path) -> Option<&RegisteredRepo> {
        let p = paths::display(root);
        self.repos.iter().find(|r| r.path == p)
    }

    /// Whether finished work at `root` is merged on this machine (ADR 0083):
    /// you chose that or `hall project new` made it, and it has no `origin`.
    /// `hall project add` only infers `local`, so an added repository ships as it did.
    pub fn ships_locally(&self, root: &Path) -> bool {
        self.by_path(root)
            .filter(|r| r.target == Target::Local)
            .is_some_and(|r| {
                // Items start from, and are reviewed against, `origin/<base>`
                // when there is an origin, so local merges need none.
                (r.target_chosen || r.origin == Origin::Created)
                    && !git::ok(root, &["remote", "get-url", "origin"])
            })
    }

    /// Changes the project at `root` with `f`; true when that changed it.
    /// None when it isn't registered.
    pub fn update(root: &Path, f: impl FnOnce(&mut RegisteredRepo)) -> Result<Option<bool>> {
        let mut reg = Registry::load();
        let p = paths::display(root);
        let Some(r) = reg.repos.iter_mut().find(|r| r.path == p) else {
            return Ok(None);
        };
        let before = r.clone();
        f(r);
        let changed = *r != before;
        if changed {
            reg.save()?;
        }
        Ok(Some(changed))
    }
}

/// Records the repo in the user registry, so the terminal app can list
/// every repository that uses Hallmark. An entry already there is kept as
/// it is.
fn register(root: &Path, name: &str) -> Result<()> {
    let mut reg = Registry::load();
    if reg.by_path(root).is_none() {
        reg.repos.push(RegisteredRepo {
            name: name.into(),
            path: paths::display(root),
            target: Target::default(),
            target_chosen: false,
            autopilot: Autopilot::default(),
            memory: MemoryPlace::default(),
            origin: Origin::Added,
            created_at: Some(jiff::Timestamp::now()),
            previous_name: None,
        });
        reg.save()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_adoption_omits_unsafe_commands() {
        let hint = adoption_hint(&["team $(Get-Date).md".into()], true);
        assert!(!hint.contains("Get-Date"));
        assert!(!hint.contains("git commit"));
    }

    #[test]
    fn section_is_added_once_and_refreshed() {
        let once = upsert_section("# Repo\n\nRules.\n").unwrap();
        assert!(once.starts_with("# Repo\n\nRules.\n\n<!-- hallmark:start -->"));
        assert_eq!(upsert_section(&once).unwrap(), once);
        let stale = once.replace("Never push", "Push freely");
        assert_eq!(upsert_section(&stale).unwrap(), once);
        assert_eq!(
            upsert_section("").unwrap(),
            format!("{MARK_START}\n{CLAUDE_SECTION}\n{MARK_END}\n")
        );
    }

    fn change(key: &str, v: toml_edit::Value) -> wizard::Change {
        wizard::Change {
            scope: Scope::Repo,
            key: key.into(),
            value: Some(v),
        }
    }

    #[test]
    fn the_confirmed_answers_are_written_and_a_refused_one_stops_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(config::FILE_NAME);
        let plan = wizard::Plan {
            changes: vec![
                change("base", "trunk".into()),
                change("claude_args", {
                    let mut a = toml_edit::Array::new();
                    a.push("--mcp-config");
                    a.push(".mcp.json");
                    toml_edit::Value::Array(a)
                }),
                change("capture.mode", "ask".into()),
                change("gates", {
                    let mut a = toml_edit::Array::new();
                    a.push("nix develop --command make test");
                    toml_edit::Value::Array(a)
                }),
            ],
            daemon: true,
            phone: wizard::Phone::Keep,
            skipped: false,
        };
        let (base, gates, capture, done, refused) = write_initial(
            &path,
            "main",
            &["make test".to_string()],
            CaptureMode::default(),
            Some(&plan),
        )
        .unwrap();
        assert_eq!(base, "trunk");
        assert_eq!(gates, vec!["nix develop --command make test"]);
        assert_eq!(capture.as_str(), "ask");
        assert_eq!(done.len(), 3, "{done:?}");
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].starts_with("claude_args "), "{refused:?}");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains('#'), "comments are kept:\n{text}");
        assert!(!text.contains("mcp-config"), "{text}");
    }
}
