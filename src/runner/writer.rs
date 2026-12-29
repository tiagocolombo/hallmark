//! Sandboxed writers (Codex, Antigravity) edit the worktree only. Hall owns
//! Git metadata and the journal.
use super::*;
use crate::{git, item::State, lease};
use serde_json::json;

pub(super) struct Writer {
    id: ItemId,
    head: String,
    git_dir: PathBuf,
    lease: lease::Lease,
}

fn git_dir(wt: &Path) -> Result<PathBuf> {
    let dot_git = wt.join(".git");
    if std::fs::symlink_metadata(&dot_git)
        .ok()
        .is_some_and(|m| m.file_type().is_symlink())
    {
        return Err(HallError::usage("worktree .git must not be a symlink"));
    }
    let raw = git::run(
        wt,
        &["-c", "core.fsmonitor=false", "rev-parse", "--git-dir"],
    )?;
    Ok(crate::paths::normalize(&wt.join(raw.trim_end())))
}

/// What Hall does itself after a mediated run, so the run never may.
const MEDIATED: [&str; 4] = [
    "Bash(git add:*)",
    "Bash(git commit:*)",
    "Bash(hall fixed:*)",
    "Bash(hall propose-ready:*)",
];

fn is_forbidden_tool(tool: &str) -> bool {
    let Some(spec) = tool.strip_prefix("Bash(").and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    let cmd = spec.strip_suffix(":*").unwrap_or(spec);
    let mut words = cmd.split_whitespace();
    match words.next() {
        Some("git") => matches!(words.next(), Some("add" | "commit")),
        Some("hall") => matches!(words.next(), Some("fixed" | "propose-ready")),
        _ => false,
    }
}

impl Writer {
    pub(super) fn prepare(
        repo: &Repo,
        item: Option<ItemId>,
        run: &mut RunRequest,
    ) -> Result<Option<Self>> {
        if !matches!(run.engine.as_deref(), Some("codex" | "antigravity"))
            || run.read_only
            || !matches!(run.role.as_str(), "builder" | "fixer")
        {
            return Ok(None);
        }
        let Some(id) = item else { return Ok(None) };
        let Some(held) = lease::current(&repo.hall, id).filter(|l| l.role == run.role) else {
            return Ok(None);
        };
        let mut schema = match &run.json_schema {
            Some(s) => serde_json::from_str(s)?,
            None => {
                json!({"type":"object","properties":{"summary":{"type":"string"},"tested":{"type":"string"},"ask":{"type":"boolean","description":"Request human confirmation before review."}},"required":["summary","tested","ask"],"additionalProperties":false})
            }
        };
        schema["properties"]["files"] = json!({"type":"array","items":{"type":"string"},"description":"Exact individual worktree-relative paths to commit, including deletions."});
        schema["properties"]["complete"] = json!({"type":"boolean","description":"True only when ready to submit. False leaves all edits for a retry, unless a fix report names a finding it fixed or disputes."});
        schema["required"]
            .as_array_mut()
            .ok_or_else(|| HallError::internal("missing writer schema"))?
            .extend([json!("files"), json!("complete")]);
        run.json_schema = Some(schema.to_string());
        run.allowed_tools.retain(|t| !is_forbidden_tool(t));
        run.denied_tools = MEDIATED.map(String::from).to_vec();
        run.prompt.push_str("\n\nMediated submission protocol (overrides instructions to commit or submit): edit files in the worktree and run tests where the sandbox allows. Do not stage, commit, or run hall fixed or propose-ready. Hall validates the worktree, commits the reported files, and runs the full gates after your report. List every changed file to commit, including deletions and earlier partial work for this task. Return complete=false if blocked.");
        if run.role == "fixer" {
            run.prompt.push_str(" Findings you fixed or dispute are submitted even when others stay open, so list only those whose edits are finished.");
        }
        Ok(Some(Self {
            id,
            head: git::head(&run.cwd)?,
            git_dir: git_dir(&run.cwd)?,
            lease: held,
        }))
    }

    pub(super) fn finish(
        &self,
        repo: &Repo,
        run: &RunRequest,
        report: &serde_json::Value,
    ) -> Result<()> {
        let summary = report["summary"].as_str().unwrap_or_default().trim();
        let tested = report["tested"].as_str().unwrap_or_default().trim();
        let builder = run.role == "builder";
        let wt = &run.cwd;
        let committed = repo.hall.with_repo_lock(|| {
            // Only claims that survive settlement justify committing a
            // partial fix. Other findings stay open for review (ADR 0107).
            if report["complete"] != true {
                let partial = if run.role == "fixer" {
                    let events = repo.hall.read_item(self.id)?;
                    let claims = serde_json::from_value(report.clone())?;
                    let (fixed, disputed) = crate::fixer::open_claims(claims, &events);
                    !fixed.is_empty() || !disputed.is_empty()
                } else {
                    false
                };
                if !partial {
                    let mut why = String::from("the writer did not finish the change");
                    if !summary.is_empty() {
                        why.push_str(": ");
                        why.push_str(&crate::output::clip(summary, 240));
                    }
                    return Err(HallError::usage(why));
                }
            }
            let files: Vec<String> = serde_json::from_value(report["files"].clone())?;
            if summary.is_empty() || (builder && tested.is_empty()) {
                return Err(HallError::usage("incomplete submission report"));
            }
            let item = repo.hall.load_item(self.id)?;
            let state = if builder {
                State::Development
            } else {
                State::Fixing
            };
            if !lease::current(&repo.hall, self.id).is_some_and(|l| {
                l.holder == self.lease.holder
                    && l.acquired == self.lease.acquired
                    && l.role == run.role
            }) || item.state != state
                || item.hold.is_some()
                || (builder && item.attended)
                || Path::new(&item.worktree) != wt
                || git_dir(wt)? != self.git_dir
                || git::place(wt)?.common_dir != repo.common_dir
                || git::current_branch(wt).as_deref() != Some(item.branch.as_str())
                || git::head(wt)? != self.head
            {
                return Err(HallError::usage(
                    "the lease, item or branch changed during the run",
                ));
            }
            // The worktree may supply hooks, including post-index-change.
            // Use only Hall's trusted gate and journal handlers on the host.
            let hooks = tempfile::tempdir()?;
            let config = format!("core.hooksPath={}", hooks.path().display());
            let trusted = |args: &[&str]| {
                let mut argv = vec!["-c", config.as_str(), "-c", "core.fsmonitor=false"];
                argv.extend_from_slice(args);
                git::run(wt, &argv)
            };
            let changed = trusted(&[
                "status",
                "--porcelain=v1",
                "--no-renames",
                "--untracked-files=all",
                "-z",
            ])?;
            let mut actual = changed
                .split_terminator('\0')
                .filter_map(|s| s.get(3..))
                .collect::<Vec<_>>();
            actual.sort_unstable();
            let mut named = files.iter().map(String::as_str).collect::<Vec<_>>();
            named.sort_unstable();
            if actual != named || trusted(&["diff", "--cached", "--quiet"]).is_err() {
                return Err(HallError::usage(
                    "the working changes do not match the writer report",
                ));
            }
            if !named.is_empty() {
                let mut add = vec!["--literal-pathspecs", "add", "--"];
                add.extend(named);
                let commit = trusted(&add)
                    .and_then(|_| crate::git_hooks::run_pre_commit(wt))
                    .and_then(|_| trusted(&["commit", "-m", summary]));
                if let Err(error) = commit {
                    // The index was clean on entry. Leave worktree edits intact.
                    if git::head(wt)? == self.head {
                        trusted(&["read-tree", "HEAD"])?;
                    }
                    return Err(error);
                }
                crate::git_hooks::record_commit_for(repo, self.id, wt, &run.role)?;
            }
            git::head(wt)
        })?;
        if builder {
            crate::commands::flow::propose_as(
                repo,
                crate::cli::ProposeReadyArgs {
                    id: Some(self.id.to_string()),
                    summary: Some(summary.into()),
                    foundation_head: None,
                    tested: Some(tested.into()),
                    why: None,
                    how: None,
                    revert: None,
                    ask: report["ask"].as_bool().unwrap_or(true),
                    allow_foundation_gates: false,
                },
                run.role.clone(),
                Some((&self.lease, &committed)),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn init_git_repo() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(tmp.path()).unwrap();
        git::run(&dir, &["init", "-q", "-b", "main"]).unwrap();
        git::run(&dir, &["config", "user.email", "test@hallmark.invalid"]).unwrap();
        git::run(&dir, &["config", "user.name", "Hallmark Test"]).unwrap();
        git::run(&dir, &["config", "commit.gpgSign", "false"]).unwrap();
        git::run(&dir, &["commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
        (tmp, dir)
    }

    #[test]
    fn mediated_proposal_rechecks_head_after_commit() {
        use crate::commands::flow::propose_as;

        let (_tmp, dir) = init_git_repo();
        let repo = Repo::discover(&dir).unwrap();
        repo.hall.create().unwrap();
        let id = ItemId(1);
        let created = Body::Created {
            title: "App".into(),
            branch: "main".into(),
            worktree: crate::paths::display(&dir),
            base: "main".into(),
            issue: None,
            request: None,
            adopted: false,
            parent: None,
            follow_up: None,
            pr_url: None,
            pr_head: None,
            own_worktree: Some(true),
            criteria: vec![],
            backlog: None,
        };
        repo.hall
            .append_item(id, &crate::journal::ev("you", Some(id), created))
            .unwrap();
        let ttl = SignedDuration::from_mins(5);
        let held = lease::claim(&repo.hall, id, "builder", "test", ttl).unwrap();
        git::run(&dir, &["commit", "-q", "--allow-empty", "-m", "build"]).unwrap();
        let committed = git::head(&dir).unwrap();
        git::run(&dir, &["commit", "-q", "--allow-empty", "-m", "takeover"]).unwrap();
        let args = crate::cli::ProposeReadyArgs {
            id: Some(id.to_string()),
            summary: Some("Built".into()),
            foundation_head: None,
            tested: Some("Smoke".into()),
            why: None,
            how: None,
            revert: None,
            ask: false,
            allow_foundation_gates: false,
        };
        let writer = Some((&held, committed.as_str()));
        let err = propose_as(&repo, args, "builder".into(), writer).unwrap_err();
        assert_eq!(err.message, "the lease, item or branch changed");
        assert_eq!(repo.hall.read_item(id).unwrap().len(), 1);
        assert!(repo.hall.ticket(id).is_none());
    }

    #[test]
    fn mediated_antigravity_writers_omit_commit_and_submit_command_allow_rules() {
        let (_tmp, dir) = init_git_repo();
        let repo = Repo::discover(&dir).unwrap();
        repo.hall.create().unwrap();
        let id = ItemId(1);
        let ttl = SignedDuration::from_mins(5);
        let commands = vec!["cargo test".to_string()];
        let fix_schema = crate::plugin::file("schemas/fix.json").to_string();

        for (role, tools) in [
            ("builder", crate::builder::tools(&commands)),
            ("fixer", crate::fixer::tools(&commands)),
        ] {
            lease::claim(&repo.hall, id, role, "test", ttl).unwrap();
            let schema = (role == "fixer").then(|| fix_schema.clone());

            let mut claude_run = RunRequest {
                role: role.into(),
                cwd: dir.clone(),
                json_schema: schema.clone(),
                allowed_tools: tools.clone(),
                ..Default::default()
            };
            let claude_writer = Writer::prepare(&repo, Some(id), &mut claude_run).unwrap();
            assert!(claude_writer.is_none());
            assert_eq!(claude_run.allowed_tools, tools);

            let mut agy_run = RunRequest {
                role: role.into(),
                engine: Some("antigravity".into()),
                cwd: dir.clone(),
                json_schema: schema.clone(),
                allowed_tools: tools.clone(),
                ..Default::default()
            };
            let agy_writer = Writer::prepare(&repo, Some(id), &mut agy_run).unwrap();
            assert!(agy_writer.is_some());
            let argv = crate::engine::antigravity::args(&agy_run, &agy_run.prompt, None);
            let settings_idx = argv.iter().position(|a| a == "--settings").unwrap();
            let settings: Value = serde_json::from_str(&argv[settings_idx + 1]).unwrap();
            let allow: Vec<&str> = settings["permissions"]["allow"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            for forbidden in [
                "command(git add",
                "command(git commit",
                "command(hall fixed",
                "command(hall propose-ready",
            ] {
                assert!(
                    !allow.iter().any(|rule| rule.starts_with(forbidden)),
                    "{role} unexpectedly emitted {forbidden} in {allow:?}"
                );
            }
            let deny = settings["permissions"]["deny"].as_array().unwrap();
            for rule in [
                "command(git add *)",
                "command(git commit *)",
                "command(hall fixed *)",
                "command(hall propose-ready *)",
            ] {
                assert!(deny.contains(&json!(rule)), "{rule} not in {deny:?}");
            }
            assert!(allow.contains(&"command(git status)"), "{allow:?}");
            assert!(allow.contains(&"command(git diff *)"), "{allow:?}");
            assert!(allow.contains(&"command(cargo test *)"), "{allow:?}");
            if role == "fixer" {
                assert!(allow.contains(&"command(hall findings *)"), "{allow:?}");
            } else {
                assert!(allow.contains(&"command(hall verify *)"), "{allow:?}");
            }

            let mut codex_run = RunRequest {
                role: role.into(),
                engine: Some("codex".into()),
                cwd: dir.clone(),
                json_schema: schema,
                allowed_tools: tools,
                ..Default::default()
            };
            let codex_writer = Writer::prepare(&repo, Some(id), &mut codex_run).unwrap();
            assert!(codex_writer.is_some());
            let kept = &codex_run.allowed_tools;
            assert!(!kept.iter().any(|t| is_forbidden_tool(t)), "{kept:?}");

            lease::release(&repo.hall, id, "test").unwrap();
        }
    }

    #[test]
    fn forbidden_tool_matcher_handles_exact_and_wildcard_specs() {
        for forbidden in [
            "Bash(git add:*)",
            "Bash(git add)",
            "Bash(git add -A:*)",
            "Bash(git commit:*)",
            "Bash(git commit -m fix)",
            "Bash(hall fixed:*)",
            "Bash(hall fixed)",
            "Bash(hall propose-ready:*)",
            "Bash(hall propose-ready)",
        ] {
            assert!(is_forbidden_tool(forbidden), "{forbidden}");
        }
        for allowed in [
            "Read",
            "Bash(git status:*)",
            "Bash(git diff:*)",
            "Bash(git add_note:*)",
            "Bash(hall findings:*)",
            "Bash(hall verify:*)",
            "Bash(cargo test:*)",
        ] {
            assert!(!is_forbidden_tool(allowed), "{allowed}");
        }
    }
}
