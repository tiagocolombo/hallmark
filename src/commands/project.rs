//! `hall project`: the folders hall builds in (ADR 0080). `new` makes one
//! from nothing, `add` registers a repository you already have, and `list`,
//! `remove` and `rename` keep the registry. Every command is idempotent and
//! never prompts; `remove` never deletes files.

use std::fs;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::{InitArgs, ProjectAction, ProjectArgs};
use crate::commands::new::shell_quote;
use crate::commands::plan::{PlanOut, next_steps};
use crate::config::UserConfig;
use crate::error::{ErrorCode, HallError, Result};
use crate::git;
use crate::intake;
use crate::output::{Mode, Render, Response};
use crate::paths;
use crate::plans::{self, Plan};
use crate::repo::{Repo, actor};
use crate::settings::Scope;

use super::init::{Autopilot, MemoryPlace, Origin, RegisteredRepo, Registry, Target};

/// Where `hall project new` keeps the brief, under the journal's directory:
/// the first entry of the project memory (ADR 0077).
pub const BRIEF: &str = "memory/product/vision.md";

/// Marks, inside `.git`, a project `hall project new` hasn't finished, so
/// running it again picks up where it stopped.
const UNFINISHED: &str = "hallmark-new";

/// The identity a new project's first commit uses when git has none.
const FALLBACK_NAME: &str = "Hallmark";
const FALLBACK_EMAIL: &str = "hallmark@localhost";

/// The reply of every `hall project` command.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct ProjectOut {
    /// `new`, `add`, `list`, `remove` or `rename`.
    pub action: String,
    /// Whether this call changed anything: false when it was already so.
    pub changed: bool,
    /// The project this call is about (not for `list`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectLine>,
    /// Every registered project (`list` only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectLine>,
    /// Where the brief is kept (`new` with a brief).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
    /// The plan made from the brief: the foundation, then the stories in it,
    /// or the Product Manager's questions (`new` with a brief). Nothing is
    /// created from it until `hall plan apply`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// Why the brief isn't planned. The project and the brief are kept, and
    /// the same `hall project new` plans it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planning_failed: Option<String>,
    /// The projects root new projects go in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// A registered project, and whether its folder is still there.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectLine {
    #[serde(flatten)]
    pub entry: RegisteredRepo,
    /// `ok`, `missing` (the folder is gone), `not_initialized` or `error` (it
    /// can't be read, such as a `.hallmark.toml` that doesn't parse).
    pub status: String,
}

impl Render for ProjectOut {
    fn render(&self) -> String {
        let line = |p: &ProjectLine| {
            format!(
                "{:16} {:9} {:9} {:7} {}{}",
                p.entry.name,
                as_str(&p.entry.target),
                as_str(&p.entry.autopilot),
                as_str(&p.entry.origin),
                p.entry.path,
                if p.status == "ok" {
                    String::new()
                } else {
                    format!("  ({})", p.status)
                }
            )
        };
        let mut s = String::new();
        match self.action.as_str() {
            "list" if self.projects.is_empty() => s.push_str("No projects yet.\n"),
            "list" => {
                for p in &self.projects {
                    s.push_str(&line(p));
                    s.push('\n');
                }
            }
            a => {
                if let Some(p) = &self.project {
                    let verb = match (a, self.changed) {
                        ("new", true) => "Created",
                        ("add", true) => "Added",
                        ("remove", true) => "Removed from the registry (files kept):",
                        ("rename", true) => "Renamed:",
                        _ => "Already so:",
                    };
                    s.push_str(&format!("{verb} {}\n", line(p).trim_end()));
                }
                if let Some(b) = &self.brief {
                    s.push_str(&format!("Brief: {b}\n"));
                }
                if let Some(p) = &self.plan {
                    s.push('\n');
                    s.push_str(
                        &PlanOut {
                            created: true,
                            plan: p.clone(),
                        }
                        .render(),
                    );
                }
                if let Some(why) = &self.planning_failed {
                    s.push_str(&format!("The brief isn't planned: {why}\n"));
                }
            }
        }
        s
    }
}

fn as_str<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn project(cwd: &Path, a: ProjectArgs) -> Result<Response> {
    match a.action {
        ProjectAction::New {
            name,
            path,
            brief,
            brief_file,
            autopilot,
            memory,
        } => new(
            cwd,
            &name,
            path,
            brief_text(brief, brief_file)?,
            autopilot.unwrap_or(Autopilot::Autopilot),
            memory.unwrap_or_default(),
        ),
        ProjectAction::Add {
            path,
            name,
            autopilot,
            memory,
        } => add(cwd, &path, name, autopilot, memory),
        ProjectAction::List => list(),
        ProjectAction::Remove { name } => remove(&name),
        ProjectAction::Rename { name, new } => rename(&name, &new),
    }
}

fn brief_text(brief: Option<String>, file: Option<PathBuf>) -> Result<Option<String>> {
    match (brief, file) {
        (Some(_), Some(_)) => Err(HallError::usage("give --brief or --brief-file, not both")),
        (Some(b), None) => Ok(Some(b)),
        (None, Some(f)) => fs::read_to_string(&f).map(Some).map_err(|e| {
            HallError::usage(format!("can't read the brief {}: {e}", paths::display(&f)))
        }),
        (None, None) => Ok(None),
    }
}

/// A project name is one folder name: no separators, no `.` or `..`.
fn check_name(name: &str) -> Result<()> {
    let bad = name.trim().is_empty()
        || name != name.trim()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':']);
    if bad {
        return Err(HallError::usage(format!(
            "`{name}` isn't a project name: use one folder name, such as recipe-box"
        )));
    }
    Ok(())
}

fn status_of(entry: &RegisteredRepo) -> String {
    let t = crate::daemon::targets::Target {
        name: entry.name.clone(),
        path: PathBuf::from(&entry.path),
    };
    match crate::daemon::targets::open(&t) {
        Ok(_) => "ok".into(),
        Err(skip) => skip.result().into(),
    }
}

fn line(entry: &RegisteredRepo) -> ProjectLine {
    ProjectLine {
        status: status_of(entry),
        entry: entry.clone(),
    }
}

fn reply(action: &str, changed: bool, entry: &RegisteredRepo, next: Vec<String>) -> Response {
    Response::new(
        ProjectOut {
            action: action.into(),
            changed,
            project: Some(line(entry)),
            ..Default::default()
        },
        next,
    )
}

/// The reply of `new`, once the project is registered: with a brief, its
/// plan, made now if it has none. Whatever stops the planning, the project
/// and the brief stay, and the reply says how to plan it again.
fn made(entry: &RegisteredRepo, changed: bool) -> Result<Response> {
    let mut out = ProjectOut {
        action: "new".into(),
        changed,
        project: Some(line(entry)),
        ..Default::default()
    };
    let mut next = next_for(entry);
    // A project that can't be read says so in its status.
    let Ok(repo) = Repo::discover(Path::new(&entry.path)) else {
        return Ok(Response::new(out, next));
    };
    let path = repo.hall.root.join(BRIEF);
    let Ok(brief) = fs::read_to_string(&path) else {
        return Ok(Response::new(out, next));
    };
    out.brief = Some(paths::display(&path));
    if !brief.trim().is_empty() {
        let cd = next.remove(0);
        match plan_brief(&repo, &brief) {
            Ok((plan, planned_now)) => {
                out.changed |= planned_now;
                next = next_steps(&plan);
                out.plan = Some(plan);
            }
            Err(e) => {
                next = e.next;
                next.retain(|n| !n.starts_with("hall plan"));
                next.push(again(entry));
                out.planning_failed = Some(e.message);
            }
        }
        next.insert(0, cd);
    }
    Ok(Response::new(out, next))
}

/// The plan made from a project's brief: the one plan with a foundation.
pub fn brief_plan(repo: &Repo) -> Option<Plan> {
    plans::all(&repo.hall)
        .into_iter()
        .find(|p| p.decisions.iter().any(|d| d.foundation))
}

/// The plan of a project's brief, and whether this call made it. A second
/// call finds it, and no model runs.
fn plan_brief(repo: &Repo, brief: &str) -> Result<(Plan, bool)> {
    // Two calls at once would both pay for a plan.
    let lock = plans::claim_brief(&repo.hall)?;
    if let Some(p) = brief_plan(repo) {
        return Ok((plans::with_answers(&repo.index()?, p)?, false));
    }
    if lock.is_none() {
        return Err(HallError::new(
            ErrorCode::WrongState,
            "another `hall project new` is planning it now",
        ));
    }
    let made = intake::plan_list(repo, &[brief.to_string()], intake::Source::Brief)
        .map_err(|stop| stop.error)?;
    Ok((plans::record(&repo.hall, &actor(), made)?, true))
}

/// The command that plans a project's brief again.
fn again(e: &RegisteredRepo) -> String {
    let path = shell_quote(&e.path);
    format!("hall project new {} --path {path}", shell_quote(&e.name))
}

fn not_found(name: &str) -> HallError {
    HallError::new(
        ErrorCode::ProjectNotFound,
        format!("no project named `{name}` is registered"),
    )
    .next(["hall project list", "hall project add <path>"])
}

/// Whether `dir` has something in it that isn't this project, half made.
fn occupied(dir: &Path, name: &str) -> Result<bool> {
    let unfinished = dir.join(".git").join(UNFINISHED);
    let resumes = fs::read_to_string(unfinished).is_ok_and(|n| n == name);
    Ok(!resumes && dir.exists() && fs::read_dir(dir)?.next().is_some())
}

/// The folder a new project of this name gets, when the name is good and
/// both are free: what Welcome asks before anything is made.
pub fn vacant(name: &str) -> Result<PathBuf> {
    check_name(name)?;
    let root = UserConfig::load()?.projects.root_dir();
    let dir = paths::normalize(&root.join(name));
    let path = paths::display(&dir);
    let reg = Registry::load();
    let by = match reg.repos.iter().find(|r| r.name == name || r.path == path) {
        Some(r) => format!("the project at {}", r.path),
        None if occupied(&dir, name).unwrap_or(true) => format!("the folder {path}"),
        None => return Ok(dir),
    };
    Err(HallError::usage(format!(
        "The name `{name}` is taken by {by}. Choose another one."
    )))
}

fn new(
    cwd: &Path,
    name: &str,
    path: Option<PathBuf>,
    brief: Option<String>,
    autopilot: Autopilot,
    memory: MemoryPlace,
) -> Result<Response> {
    check_name(name)?;
    let projects_root = UserConfig::load()?.projects.root_dir();
    let dir = match path {
        Some(p) if p.is_absolute() => p,
        Some(p) => cwd.join(p),
        None => projects_root.join(name),
    };
    let dir = paths::normalize(&dir);
    let reg = Registry::load();

    if let Some(e) = reg.repos.iter().find(|r| r.name == name) {
        if matches!(status_of(e).as_str(), "missing" | "not_initialized") {
            return Err(HallError::usage(format!(
                "a project named `{name}` is registered at {}, \
                 but that folder is gone or no longer set up",
                e.path
            ))
            .next([
                format!("hall project remove {}", shell_quote(name)),
                "hall project list".into(),
            ]));
        }
        // Already made: the same reply. Only a brief with no plan is planned.
        if e.origin == Origin::Created && e.path == paths::display(&dir) {
            return made(e, false);
        }
        return Err(HallError::usage(format!(
            "a project named `{name}` is already registered at {}",
            e.path
        ))
        .next([
            format!("hall project rename {} <new name>", shell_quote(name)),
            "hall project list".into(),
        ]));
    }
    let unfinished = dir.join(".git").join(UNFINISHED);
    if occupied(&dir, name)? {
        return Err(HallError::usage(format!(
            "{} exists and isn't empty, so it isn't a new project",
            paths::display(&dir)
        ))
        .next([
            format!("hall project add {}", shell_quote(&paths::display(&dir))),
            format!(
                "hall project new {} --path <an empty folder>",
                shell_quote(name)
            ),
        ]));
    }

    fs::create_dir_all(&dir)?;
    git::run(&dir, &["init", "-q", "-b", "main"])?;
    fs::write(&unfinished, name)?;
    if git::run(&dir, &["config", "user.email"])
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
    {
        git::run(&dir, &["config", "user.name", FALLBACK_NAME])?;
        git::run(&dir, &["config", "user.email", FALLBACK_EMAIL])?;
    }
    let readme = dir.join("README.md");
    if !readme.is_file() {
        fs::write(&readme, format!("# {name}\n"))?;
    }
    super::init::set_up(
        &dir,
        InitArgs {
            capture: None,
            base: Some("main".into()),
            no_claude_md: false,
            defaults: true,
            git_hooks: false,
        },
        Mode::Json,
        false,
    )?;
    // A project hall made builds its own backlog (ADR 0084). A build can
    // spend the default cap before its first review, so an item gets more.
    let config = dir.join(crate::config::FILE_NAME);
    for (key, value) in [("builder", true.into()), ("budget.per_item", "2M".into())] {
        let value: toml_edit::Value = value;
        super::config::write(Scope::Repo, &config, key, Some(value))?;
    }
    let repo = Repo::discover(&dir)?;
    if let Some(b) = &brief {
        let path = repo.hall.root.join(BRIEF);
        fs::create_dir_all(path.parent().expect("has parent"))?;
        fs::write(&path, b)?;
    }
    if git::run(&dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
        git::run(&dir, &["add", "-A"])?;
        git::run(
            &dir,
            &["commit", "-q", "-m", &format!("Start {name} with Hallmark")],
        )?;
    }

    let entry = RegisteredRepo {
        name: name.into(),
        path: paths::display(&repo.main_root),
        target: Target::Local,
        target_chosen: false,
        autopilot,
        memory,
        origin: Origin::Created,
        created_at: Some(jiff::Timestamp::now()),
        previous_name: None,
    };
    upsert(entry.clone())?;
    fs::remove_file(&unfinished)?;
    made(&entry, true)
}

fn next_for(e: &RegisteredRepo) -> Vec<String> {
    vec![
        format!("cd {}", shell_quote(&e.path)),
        "hall new \"<request>\"".into(),
        "hall project list".into(),
    ]
}

/// Puts `entry` in the registry, in place of any entry for the same path.
fn upsert(entry: RegisteredRepo) -> Result<()> {
    let mut reg = Registry::load();
    match reg.repos.iter_mut().find(|r| r.path == entry.path) {
        Some(e) => *e = entry,
        None => reg.repos.push(entry),
    }
    reg.save()
}

fn add(
    cwd: &Path,
    path: &Path,
    name: Option<String>,
    autopilot: Option<Autopilot>,
    memory: Option<MemoryPlace>,
) -> Result<Response> {
    let dir = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    if !dir.is_dir() {
        return Err(HallError::new(
            ErrorCode::NotARepo,
            format!("{} doesn't exist", paths::display(&dir)),
        )
        .next([format!(
            "hall project new {}",
            dir.file_name()
                .map(|n| shell_quote(&n.to_string_lossy()))
                .unwrap_or_else(|| "<name>".into())
        )]));
    }
    let repo = Repo::discover(&dir)?;
    if let Some(n) = &name {
        check_name(n)?;
    }
    // Read before `hall init`, which registers the repo itself.
    let before = Registry::load().by_path(&repo.main_root).cloned();
    let name = name
        .or_else(|| before.as_ref().map(|b| b.name.clone()))
        .unwrap_or_else(|| repo.name.clone());
    // Checked before anything is written, so a refusal changes nothing.
    let reg = Registry::load();
    if let Some(other) = reg
        .repos
        .iter()
        .find(|r| r.name == name && r.path != paths::display(&repo.main_root))
    {
        return Err(HallError::usage(format!(
            "a project named `{name}` is already registered at {}",
            other.path
        ))
        .next([format!(
            "hall project add {} --name <another name>",
            shell_quote(&paths::display(&dir))
        )]));
    }
    if !repo.initialized() {
        super::init::set_up(
            &repo.main_root,
            InitArgs {
                capture: None,
                base: None,
                no_claude_md: false,
                defaults: true,
                git_hooks: false,
            },
            Mode::Json,
            false,
        )?;
    }
    // Fill in what this repository really is, keeping what was chosen before.
    let previous_name = before
        .as_ref()
        .filter(|b| b.name == name)
        .and_then(|b| b.previous_name.clone());
    let chosen = before.as_ref().filter(|b| b.target_chosen);
    let entry = RegisteredRepo {
        name,
        path: paths::display(&repo.main_root),
        target: chosen.map_or_else(|| Target::inferred(&repo.main_root), |b| b.target),
        target_chosen: chosen.is_some(),
        autopilot: autopilot
            .or_else(|| before.as_ref().map(|b| b.autopilot))
            .unwrap_or(Autopilot::Assisted),
        memory: memory
            .or_else(|| before.as_ref().map(|b| b.memory))
            .unwrap_or_default(),
        origin: before.as_ref().map(|b| b.origin).unwrap_or(Origin::Added),
        created_at: before
            .as_ref()
            .and_then(|b| b.created_at)
            .or_else(|| Some(jiff::Timestamp::now())),
        previous_name,
    };
    let changed = before.as_ref() != Some(&entry);
    if changed {
        upsert(entry.clone())?;
    }
    Ok(reply("add", changed, &entry, next_for(&entry)))
}

fn list() -> Result<Response> {
    let reg = Registry::load();
    let root = UserConfig::load()?.projects.root_dir();
    let out = ProjectOut {
        action: "list".into(),
        projects: reg.repos.iter().map(line).collect(),
        root: Some(paths::display(&root)),
        ..Default::default()
    };
    let next = if reg.repos.is_empty() {
        vec![
            "hall project new <name> --brief \"<your idea>\"".into(),
            "hall project add <path>".into(),
        ]
    } else {
        vec![
            "hall project new <name>".into(),
            "hall project add <path>".into(),
        ]
    };
    Ok(Response::new(out, next))
}

fn remove(name: &str) -> Result<Response> {
    let mut reg = Registry::load();
    let Some(i) = reg.repos.iter().position(|r| r.name == name) else {
        return Err(not_found(name));
    };
    let entry = reg.repos.remove(i);
    reg.save()?;
    Ok(reply(
        "remove",
        true,
        &entry,
        vec![
            format!("hall project add {}", shell_quote(&entry.path)),
            "hall project list".into(),
        ],
    ))
}

fn rename(name: &str, new: &str) -> Result<Response> {
    check_name(new)?;
    let mut reg = Registry::load();
    if !reg.repos.iter().any(|r| r.name == name) {
        // Already renamed: the same reply.
        return match reg
            .repos
            .iter()
            .filter(|r| r.name == new)
            .find(|r| r.previous_name.as_deref() == Some(name))
        {
            Some(e) => Ok(reply("rename", false, e, vec!["hall project list".into()])),
            None => Err(not_found(name)),
        };
    }
    if name != new && reg.repos.iter().any(|r| r.name == new) {
        return Err(
            HallError::usage(format!("a project named `{new}` is already registered"))
                .next(["hall project list"]),
        );
    }
    let Some(e) = reg.repos.iter_mut().find(|r| r.name == name) else {
        return Err(not_found(name));
    };
    let changed = e.name != new;
    if changed {
        e.previous_name = Some(std::mem::replace(&mut e.name, new.into()));
    }
    let entry = e.clone();
    if changed {
        reg.save()?;
    }
    Ok(reply(
        "rename",
        changed,
        &entry,
        vec!["hall project list".into()],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_name_is_one_folder_name() {
        for ok in ["recipe-box", "app", "my_app.2"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", " ", "a/b", "a\\b", "..", ".", " app", "c:"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_old_registry_entry_reads_with_the_defaults() {
        let e: RegisteredRepo =
            serde_json::from_str(r#"{"name":"app","path":"/repos/app"}"#).unwrap();
        assert_eq!(e.target, Target::Github);
        assert_eq!(e.autopilot, Autopilot::Assisted);
        assert_eq!(e.memory, MemoryPlace::Local);
        assert_eq!(e.origin, Origin::Added);
        assert_eq!(e.created_at, None);
    }

    #[test]
    fn the_text_replies_are_pinned() {
        let entry: RegisteredRepo =
            serde_json::from_str(r#"{"name":"app","path":"/repos/app"}"#).unwrap();
        let out = |action: &str, changed: bool| ProjectOut {
            action: action.into(),
            changed,
            project: Some(ProjectLine {
                entry: entry.clone(),
                status: "missing".into(),
            }),
            ..Default::default()
        };
        let row = format!(
            "{:16} {:9} {:9} {:7} /repos/app  (missing)",
            "app", "github", "assisted", "added"
        );
        assert_eq!(out("new", true).render(), format!("Created {row}\n"));
        assert_eq!(out("add", false).render(), format!("Already so: {row}\n"));

        // With a brief: its file, then the plan or why there is none.
        let mut with_brief = out("new", true);
        with_brief.brief = Some("/repos/app/.git/hallmark/brief.md".into());
        with_brief.planning_failed = Some("the Product Manager's run failed".into());
        assert_eq!(
            with_brief.render(),
            format!(
                "Created {row}\nBrief: /repos/app/.git/hallmark/brief.md\n\
                 The brief isn't planned: the Product Manager's run failed\n"
            )
        );

        // And with its plan: the plan's own text, after a blank line.
        use crate::plans::{Plan, PlanState, Planned, Step};
        let mut planned = out("new", true);
        planned.brief = with_brief.brief.clone();
        planned.plan = Some(Plan {
            id: crate::plans::PlanId(1),
            state: PlanState::Proposed,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            stories: vec![Planned {
                n: 1,
                request: "the brief".into(),
                question: None,
                story: crate::intake::Story {
                    title: "Set up".into(),
                    criteria: vec!["It starts".into()],
                    priority: "now".into(),
                    reason: String::new(),
                    duplicate_of: None,
                },
            }],
            decisions: vec![Step {
                n: 1,
                decision: crate::intake::Decision::New,
                target: None,
                stories: vec![1],
                after: vec![],
                paths: vec![],
                estimate_lines: None,
                approach: String::new(),
                reason: String::new(),
                slice: None,
                foundation: true,
            }],
            changed: vec![],
            cost_usd: 0.0,
            shares: Default::default(),
            applied: vec![],
            held: vec![],
            replan_failed: vec![],
        });
        let text = planned.render();
        let head = format!("Created {row}\nBrief: /repos/app/.git/hallmark/brief.md\n\nP-0001");
        assert!(text.starts_with(&head), "{text}");
        assert!(
            text.contains("1 story in 1 decision · proposed, nothing is created yet"),
            "{text}"
        );
        assert!(!text.contains("isn't planned"), "{text}");

        let mut list = out("list", false);
        assert_eq!(list.render(), "No projects yet.\n");
        list.projects = vec![ProjectLine {
            entry: entry.clone(),
            status: "ok".into(),
        }];
        assert_eq!(
            list.render(),
            format!(
                "{:16} {:9} {:9} {:7} /repos/app\n",
                "app", "github", "assisted", "added"
            )
        );
    }
}
