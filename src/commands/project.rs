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

/// Marks, inside `.git`, a project `hall project new` hasn't finished, so
/// running it again picks up where it stopped.
const UNFINISHED: &str = "hallmark-new";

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
        // Already made: the same reply, nothing touched.
        if e.origin == Origin::Created && e.path == paths::display(&dir) {
            let mut r = reply("new", false, e, next_for(e));
            if dir_of_brief(&dir).is_some_and(|b| b.is_file()) {
                r = with_brief(r, &dir);
            }
            return Ok(r);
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
    let resumes = fs::read_to_string(&unfinished).is_ok_and(|n| n == name);
    if !resumes && dir.exists() && fs::read_dir(&dir)?.next().is_some() {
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
        },
        Mode::Json,
        false,
    )?;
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
        autopilot,
        memory,
        origin: Origin::Created,
        created_at: Some(jiff::Timestamp::now()),
        previous_name: None,
    };
    upsert(entry.clone())?;
    fs::remove_file(&unfinished)?;
    let mut r = reply("new", true, &entry, next_for(&entry));
    if repo.hall.root.join(BRIEF).is_file() {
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
    let entry = RegisteredRepo {
        name,
        path: paths::display(&repo.main_root),
        target: if has_github_remote(&repo.main_root) {
            Target::Github
        } else {
            Target::Local
        },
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
            projects: vec![],
            brief: None,
            root: None,
        };
        let row = format!(
            "{:16} {:9} {:9} {:7} /repos/app  (missing)",
            "app", "github", "assisted", "added"
        );
        assert_eq!(out("new", true).render(), format!("Created {row}\n"));
        assert_eq!(out("add", false).render(), format!("Already so: {row}\n"));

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

    #[test]
    fn the_brief_line_goes_before_next() {
        let dir = tempfile::tempdir().unwrap();
        git::run(dir.path(), &["init", "-q"]).unwrap();
        let r = Response::new(
            ProjectOut {
                action: "list".into(),
                changed: false,
                project: None,
                projects: vec![],
                brief: None,
                root: None,
            },
            vec!["hall project list".into()],
        );
        let r = with_brief(r, dir.path());
        let brief = r.value["brief"].as_str().unwrap().to_string();
        assert!(brief.ends_with(BRIEF), "{brief}");
        let (before, after) = r.text.split_once("\nnext:").unwrap();
        assert!(before.contains(&format!("Brief: {brief}\n")), "{}", r.text);
        assert!(after.contains("hall project list"), "{}", r.text);
    }
}
