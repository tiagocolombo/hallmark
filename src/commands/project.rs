//! `hall project`: the folders hall builds in (ADR 0080). `new` makes one
//! from nothing, `add` registers a repository you already have, and `list`,
//! `remove` and `rename` keep the registry. Every command is idempotent and
//! never prompts; `remove` never deletes files.

use std::fs;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::{InitArgs, ProjectAction, ProjectArgs};
use crate::config::UserConfig;
use crate::error::{ErrorCode, HallError, Result};
use crate::git;
use crate::output::{Mode, Render, Response};
use crate::paths;
use crate::repo::Repo;

use super::init::{Autopilot, MemoryPlace, Origin, RegisteredRepo, Registry, Target};

/// Where `hall project new` keeps the brief, under the journal's directory:
/// the first entry of the project memory (ADR 0077).
pub const BRIEF: &str = "memory/product/vision.md";

/// The identity a new project's first commit uses when git has none.
const FALLBACK_NAME: &str = "Hallmark";
const FALLBACK_EMAIL: &str = "hallmark@localhost";

/// The reply of every `hall project` command.
#[derive(Debug, Serialize, JsonSchema)]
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
    /// The projects root new projects go in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// A registered project, and whether its folder is still there.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectLine {
    #[serde(flatten)]
    pub entry: RegisteredRepo,
    /// `ok`, `missing` (the folder is gone) or `not_initialized`.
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
            projects: vec![],
            brief: None,
            root: None,
        },
        next,
    )
}

fn not_found(name: &str) -> HallError {
    HallError::new(
        ErrorCode::ProjectNotFound,
        format!("no project named `{name}` is registered"),
    )
    .next(["hall project list", "hall project add <path>"])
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

    // Already made: the same reply, nothing touched.
    if let Some(e) = reg.by_path(&dir)
        && e.origin == Origin::Created
        && e.name == name
    {
        let mut r = reply("new", false, e, next_for(e));
        if dir_of_brief(&dir).is_some_and(|b| b.is_file()) {
            r = with_brief(r, &dir);
        }
        return Ok(r);
    }
    if let Some(other) = reg.repos.iter().find(|r| r.name == name) {
        return Err(HallError::usage(format!(
            "a project named `{name}` is already registered at {}",
            other.path
        ))
        .next([
            format!("hall project rename {name} <new name>"),
            "hall project list".into(),
        ]));
    }
    if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
        return Err(HallError::usage(format!(
            "{} exists and isn't empty, so it isn't a new project",
            paths::display(&dir)
        ))
        .next([
            format!("hall project add {}", paths::display(&dir)),
            format!("hall project new {name} --path <an empty folder>"),
        ]));
    }

    fs::create_dir_all(&dir)?;
    git::run(&dir, &["init", "-q", "-b", "main"])?;
    if git::run(&dir, &["config", "user.email"])
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
    {
        git::run(&dir, &["config", "user.name", FALLBACK_NAME])?;
        git::run(&dir, &["config", "user.email", FALLBACK_EMAIL])?;
    }
    fs::write(dir.join("README.md"), format!("# {name}\n"))?;
    super::init::init(
        &dir,
        InitArgs {
            capture: None,
            base: Some("main".into()),
            no_claude_md: false,
            defaults: true,
        },
        Mode::Json,
    )?;
    let repo = Repo::discover(&dir)?;
    if let Some(b) = &brief {
        let path = repo.hall.root.join(BRIEF);
        fs::create_dir_all(path.parent().expect("has parent"))?;
        fs::write(&path, b)?;
    }
    git::run(&dir, &["add", "-A"])?;
    git::run(
        &dir,
        &["commit", "-q", "-m", &format!("Start {name} with Hallmark")],
    )?;

    let entry = RegisteredRepo {
        name: name.into(),
        path: paths::display(&repo.main_root),
        target: Target::Local,
        autopilot,
        memory,
        origin: Origin::Created,
        created_at: Some(chrono::Utc::now()),
    };
    upsert(entry.clone())?;
    let mut r = reply("new", true, &entry, next_for(&entry));
    if brief.is_some() {
        r = with_brief(r, &repo.main_root);
    }
    Ok(r)
}

fn dir_of_brief(dir: &Path) -> Option<PathBuf> {
    Repo::discover(dir).ok().map(|r| r.hall.root.join(BRIEF))
}

/// Adds the brief's path to a reply.
fn with_brief(mut r: Response, dir: &Path) -> Response {
    if let Some(b) = dir_of_brief(dir) {
        let shown = paths::display(&b);
        r.value["brief"] = serde_json::Value::String(shown.clone());
        r.text = r
            .text
            .replacen("\nnext:", &format!("Brief: {shown}\n\nnext:"), 1);
    }
    r
}

fn next_for(e: &RegisteredRepo) -> Vec<String> {
    vec![
        format!("cd {}", e.path),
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

fn has_github_remote(dir: &Path) -> bool {
    git::run(dir, &["remote", "-v"])
        .map(|s| s.lines().any(|l| l.contains("github.com")))
        .unwrap_or(false)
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
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "<name>".into())
        )]));
    }
    let repo = Repo::discover(&dir)?;
    if let Some(n) = &name {
        check_name(n)?;
    }
    // Read before `hall init`, which registers the repo itself.
    let before = Registry::load().by_path(&repo.main_root).cloned();
    if !repo.initialized() {
        super::init::init(
            &repo.main_root,
            InitArgs {
                capture: None,
                base: None,
                no_claude_md: false,
                defaults: true,
            },
            Mode::Json,
        )?;
    }
    let reg = Registry::load();
    let name = name
        .or_else(|| before.as_ref().map(|b| b.name.clone()))
        .unwrap_or_else(|| repo.name.clone());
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
            paths::display(&dir)
        )]));
    }
    // What `hall init` registered is an added project with defaults: fill in
    // what this repository really is, keeping a created project's origin.
    let entry = RegisteredRepo {
        name,
        path: paths::display(&repo.main_root),
        target: if has_github_remote(&repo.main_root) {
            Target::Github
        } else {
            Target::Local
        },
        autopilot: autopilot
            .or_else(|| {
                before
                    .as_ref()
                    .filter(|b| b.origin == Origin::Created)
                    .map(|b| b.autopilot)
            })
            .unwrap_or(Autopilot::Assisted),
        memory: memory
            .or_else(|| before.as_ref().map(|b| b.memory))
            .unwrap_or_default(),
        origin: before.as_ref().map(|b| b.origin).unwrap_or(Origin::Added),
        created_at: before
            .as_ref()
            .and_then(|b| b.created_at)
            .or_else(|| Some(chrono::Utc::now())),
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
        changed: false,
        project: None,
        projects: reg.repos.iter().map(line).collect(),
        brief: None,
        root: Some(paths::display(&root)),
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
            format!("hall project add {}", entry.path),
            "hall project list".into(),
        ],
    ))
}

fn rename(name: &str, new: &str) -> Result<Response> {
    check_name(new)?;
    let mut reg = Registry::load();
    // Already renamed: the same reply.
    if name != new
        && !reg.repos.iter().any(|r| r.name == name)
        && let Some(e) = reg.repos.iter().find(|r| r.name == new)
    {
        return Ok(reply("rename", false, e, vec!["hall project list".into()]));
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
    e.name = new.into();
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
}
