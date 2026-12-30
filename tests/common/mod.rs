//! Drives the real `hall` binary against temporary git repositories.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command as Std;

use assert_cmd::Command;
use serde_json::Value;

pub struct Env {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
    /// The main checkout, on branch `main`, with one commit.
    pub repo: PathBuf,
    pub home: PathBuf,
}

pub struct Reply {
    pub json: Value,
    pub code: i32,
    pub stdout: String,
}

/// `hall`'s own code run in this process is yours, not a fixer's or an
/// agent's, and asks about a daemon under a private `HALL_HOME`, never the
/// real one.
fn as_you() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let home = std::env::temp_dir().join(format!("hall-tests-{}", std::process::id()));
        // SAFETY: set once, by the first `Env`; every test that reads them
        // makes its `Env` first, and so waits here.
        unsafe {
            std::env::set_var("HALL_HOME", home);
            for k in ["HALL_HEADLESS", "HALL_ACTOR", "CLAUDECODE"] {
                std::env::remove_var(k);
            }
        }
    });
}

impl Env {
    pub fn new() -> Env {
        as_you();
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let repo = root.join("app");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "# app\n").unwrap();
        std::fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        let home = root.join("home");
        Env {
            _dir: dir,
            root,
            repo,
            home,
        }
    }

    /// A repo that has run `hall init`, with its init files committed: a copy
    /// of one made once per test program, which starts no process.
    pub fn initialized() -> Env {
        // Held in memory: a static is never dropped, so a `TempDir` in one
        // would be left behind by every run.
        static MADE: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
        let made = MADE.get_or_init(|| {
            let env = Env::new();
            let r = env.hall(&env.repo, &["init"]);
            assert_eq!(r.code, 0, "{}", r.stdout);
            git(&env.repo, &["add", "."]);
            git(&env.repo, &["commit", "-q", "-m", "Adopt Hallmark"]);
            // Git's sample hooks: a dozen files no test reads.
            let hooks = env.repo.join(".git/hooks");
            let _ = std::fs::remove_dir_all(&hooks);
            std::fs::create_dir(&hooks).unwrap();
            let mut entries = Vec::new();
            read_tree(&env.root, Path::new(""), &mut entries);
            entries
        });
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        write_tree(made, &root);
        let env = Env {
            repo: root.join("app"),
            home: root.join("home"),
            root,
            _dir: dir,
        };
        // The registry is the only file that names the directory.
        let registry = env.home.join("repos.json");
        let text = std::fs::read_to_string(&registry).unwrap();
        let mut v: Value = serde_json::from_str(&text).unwrap();
        v["repos"][0]["path"] = p(&env.repo).into();
        std::fs::write(&registry, serde_json::to_string_pretty(&v).unwrap()).unwrap();
        env
    }

    pub fn cmd(&self, dir: &Path) -> Command {
        self.cmd_exe(Path::new(env!("CARGO_BIN_EXE_hall")), dir)
    }

    /// [`Env::cmd`] for another copy of `hall`, such as an installed one.
    pub fn cmd_exe(&self, exe: &Path, dir: &Path) -> Command {
        Command::from_std(self.std_cmd_exe(exe, dir))
    }

    /// [`Env::cmd`] as a std `Command`, for a `hall` the test spawns and
    /// talks to while it runs (`hall web`).
    pub fn std_cmd(&self, dir: &Path) -> Std {
        self.std_cmd_exe(Path::new(env!("CARGO_BIN_EXE_hall")), dir)
    }

    fn std_cmd_exe(&self, exe: &Path, dir: &Path) -> Std {
        let mut c = Std::new(exe);
        c.current_dir(dir)
            .env("HALL_HOME", &self.home)
            .env("HALL_ACTOR", "you")
            .env("HALL_CLAUDE", self.root.join("no-claude-here"))
            // The engines' settings, never yours.
            .env("HALL_ENGINE_HOME", self.root.join("engines"))
            // No real `gh` either: tests that need one pass a fake in HALL_GH.
            .env("HALL_GH", self.root.join("no-gh-here"))
            // Desktop notifications go to a file, never to the screen.
            .env("HALL_NOTIFY_LOG", self.root.join("notify.log"))
            // The login service, for a hall that would touch yours.
            .env("HALL_DAEMON_SERVICE_DIR", self.root.join("login"))
            // Sessions never look up hall's releases on the network.
            .env("HALL_UPDATE_CHECK", "off")
            .env_remove("HALL_RUNNER")
            .env_remove("HALL_WORKER_NOW")
            .env_remove("HALL_NO_HOOKS")
            .env_remove("HALL_HEADLESS")
            .env_remove("HALL_ACTOR")
            .env_remove("CLAUDECODE")
            .env_remove("CLAUDE_SESSION_ID")
            .env_remove("CLAUDE_CODE_SESSION_ID");
        c.envs(git_env());
        c
    }

    pub fn hall(&self, dir: &Path, args: &[&str]) -> Reply {
        let out = self.cmd(dir).args(args).output().unwrap();
        reply(out)
    }

    /// Writes a fake-runner script (ADR 0013) and returns its path. Pass it
    /// to [`Env::hall_fake`].
    pub fn script(&self, steps: Value) -> PathBuf {
        let p = self.root.join("script.json");
        std::fs::write(&p, serde_json::json!({ "steps": steps }).to_string()).unwrap();
        let _ = std::fs::remove_file(self.root.join("script.state.json"));
        p
    }

    /// Runs `hall` with the fake runner replaying `script`.
    pub fn hall_fake(&self, dir: &Path, script: &Path, args: &[&str]) -> Reply {
        let out = self
            .cmd(dir)
            .env("HALL_RUNNER", format!("fake:{}", script.display()))
            .env("HALL_PLUGIN_DIR", self.root.join("plugin"))
            .args(args)
            .output()
            .unwrap();
        reply(out)
    }

    /// [`Env::hall_fake`] with the workers' clock pinned at `now`
    /// (`HALL_WORKER_NOW`), so a "not yet" doesn't race a slow machine.
    pub fn hall_fake_at(
        &self,
        dir: &Path,
        script: &Path,
        now: jiff::Timestamp,
        args: &[&str],
    ) -> Reply {
        let out = self
            .cmd(dir)
            .env("HALL_RUNNER", format!("fake:{}", script.display()))
            .env("HALL_PLUGIN_DIR", self.root.join("plugin"))
            .env(
                "HALL_WORKER_NOW",
                now.display_with_offset(jiff::tz::Offset::UTC).to_string(),
            )
            .args(args)
            .output()
            .unwrap();
        reply(out)
    }

    /// The requests the fake runner received, oldest first.
    pub fn fake_calls(&self) -> Vec<Value> {
        std::fs::read_to_string(self.root.join("script.calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Runs `hall hook <event>` with `input` on stdin.
    pub fn hook(&self, event: &str, input: &Value) -> Reply {
        let out = self
            .cmd(&self.repo)
            .args(["hook", event])
            .write_stdin(input.to_string())
            .output()
            .unwrap();
        reply(out)
    }

    /// Creates an item and returns (id, worktree).
    pub fn new_item(&self, title: &str) -> (String, PathBuf) {
        let r = self.hall(&self.repo, &["new", "--title", title]);
        assert_eq!(r.code, 0, "{}", r.stdout);
        let id = r.json["id"].as_str().unwrap().to_string();
        let wt = PathBuf::from(r.json["worktree"].as_str().unwrap());
        (id, wt)
    }

    pub fn journal(&self, id: &str) -> Vec<Value> {
        let p = self
            .repo
            .join(".git/hallmark/items")
            .join(id)
            .join("events.jsonl");
        std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    pub fn repo_journal(&self) -> Vec<Value> {
        let p = self.repo.join(".git/hallmark/events.jsonl");
        std::fs::read_to_string(p)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

pub fn reply(out: std::process::Output) -> Reply {
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let json = serde_json::from_str(stdout.trim()).unwrap_or(Value::Null);
    Reply {
        json,
        code: out.status.code().unwrap_or(-1),
        stdout,
    }
}

/// A directory, or a file with its contents, by its path in a tree.
struct Entry {
    path: PathBuf,
    file: Option<(Vec<u8>, std::fs::Permissions)>,
}

/// What is under `root.join(at)`, each directory before what is in it.
fn read_tree(root: &Path, at: &Path, into: &mut Vec<Entry>) {
    for e in std::fs::read_dir(root.join(at)).unwrap() {
        let e = e.unwrap();
        let path = at.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            into.push(Entry {
                path: path.clone(),
                file: None,
            });
            read_tree(root, &path, into);
        } else {
            let bytes = std::fs::read(e.path()).unwrap();
            let permissions = e.metadata().unwrap().permissions();
            into.push(Entry {
                path,
                file: Some((bytes, permissions)),
            });
        }
    }
}

/// Writes what [`read_tree`] read into `to`, which exists.
fn write_tree(entries: &[Entry], to: &Path) {
    for e in entries {
        let dest = to.join(&e.path);
        match &e.file {
            None => std::fs::create_dir(dest).unwrap(),
            Some((bytes, permissions)) => {
                std::fs::write(&dest, bytes).unwrap();
                std::fs::set_permissions(dest, permissions.clone()).unwrap();
            }
        }
    }
}

/// Who commits, and no housekeeping: a repository that lives for a second
/// needs no garbage collection and no flush to the disk.
fn git_env() -> [(&'static str, &'static str); 13] {
    [
        ("GIT_CONFIG_COUNT", "4"),
        ("GIT_CONFIG_KEY_0", "gc.auto"),
        ("GIT_CONFIG_VALUE_0", "0"),
        ("GIT_CONFIG_KEY_1", "maintenance.auto"),
        ("GIT_CONFIG_VALUE_1", "false"),
        ("GIT_CONFIG_KEY_2", "receive.autogc"),
        ("GIT_CONFIG_VALUE_2", "false"),
        ("GIT_CONFIG_KEY_3", "core.fsync"),
        ("GIT_CONFIG_VALUE_3", "none"),
        ("GIT_AUTHOR_NAME", "Hallmark Test"),
        ("GIT_AUTHOR_EMAIL", "test@hallmark.invalid"),
        ("GIT_COMMITTER_NAME", "Hallmark Test"),
        ("GIT_COMMITTER_EMAIL", "test@hallmark.invalid"),
    ]
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Std::new("git")
        .current_dir(dir)
        .args(args)
        .env_remove("GIT_EDITOR")
        .envs(git_env())
        .env_remove("GIT_EDITOR")
        .env_remove("GIT_SEQUENCE_EDITOR")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn commit_file(dir: &Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, body).unwrap();
    git(dir, &["add", name]);
    git(dir, &["commit", "-q", "-m", &format!("change {name}")]);
    git(dir, &["rev-parse", "HEAD"])
}

pub fn fixture(rel: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{rel}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// The `--settings` a recorded run was given, parsed.
pub fn run_settings(call: &Value) -> Value {
    let args = call["args"].as_array().unwrap();
    let i = args
        .iter()
        .position(|a| a == "--settings")
        .expect("--settings");
    serde_json::from_str(args[i + 1].as_str().unwrap()).unwrap()
}

/// A recorded run is confined (ADR 0053): file tools read only inside its
/// directories and never credentials, its commands run in the sandbox
/// (where there is one) without skipping the allowlist, no web tools, no
/// bare `Edit`/`Write` rule, and no credentials in its environment.
pub fn assert_confined(call: &Value) {
    let s = run_settings(call);
    assert_eq!(
        s["permissions"]["blockReadsOutsideWorkingDirectories"], true,
        "{s}"
    );
    let deny = s["permissions"]["deny"].to_string();
    assert!(deny.contains("Read(~/.ssh/**)"), "{deny}");
    // Windows has a sandbox only when the config requires one.
    if !cfg!(windows) || s.get("sandbox").is_some() {
        assert_eq!(s["sandbox"]["enabled"], true, "{s}");
        assert_eq!(s["sandbox"]["autoAllowBashIfSandboxed"], false, "{s}");
        assert_eq!(s["sandbox"]["allowUnsandboxedCommands"], false, "{s}");
    }
    let args: Vec<&str> = call["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let i = args.iter().position(|a| *a == "--disallowedTools").unwrap();
    assert_eq!(args[i + 1], "WebFetch,WebSearch");
    assert!(args.contains(&"--strict-mcp-config"));
    let tools = call["allowed_tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        !tools.iter().any(|t| t == "Edit" || t == "Write"),
        "{tools:?}"
    );
    let removed = call["env_remove"].to_string();
    for v in ["SSH_AUTH_SOCK", "GH_TOKEN", "GITHUB_TOKEN"] {
        assert!(removed.contains(v), "{v} in {removed}");
    }
}

pub fn p(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Creates `/tmp/spike`, where the fixture streams say their run began.
/// `hall` resolves it against the drive of the directory it runs in, which
/// on Windows isn't always the drive the tests run from, so create it there.
pub fn make_spike_dir(env: &Env) {
    let root = env.root.ancestors().last().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(root.join("tmp/spike")).unwrap();
}
