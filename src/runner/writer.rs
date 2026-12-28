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
        schema["properties"]["complete"] = json!({"type":"boolean","description":"True only when ready to submit. False leaves all edits for a retry."});
        schema["required"]
            .as_array_mut()
            .ok_or_else(|| HallError::internal("missing writer schema"))?
            .extend([json!("files"), json!("complete")]);
        run.json_schema = Some(schema.to_string());
        run.prompt.push_str("\n\nMediated submission protocol (overrides instructions to commit or submit): edit files in the worktree and run tests where the sandbox allows. Do not stage, commit, or run hall fixed or propose-ready. Hall validates the worktree, commits the reported files, and runs the full gates after your report. List every changed file to commit, including deletions and earlier partial work for this task. Return complete=false if blocked.");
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
        if report["complete"] != true {
            return Err(HallError::usage("the writer did not finish the change"));
        }
        let files: Vec<String> = serde_json::from_value(report["files"].clone())?;
        let summary = report["summary"].as_str().unwrap_or_default().trim();
        let tested = report["tested"].as_str().unwrap_or_default().trim();
        let builder = run.role == "builder";
        if summary.is_empty() || (builder && tested.is_empty()) {
            return Err(HallError::usage("incomplete submission report"));
        }
        let wt = &run.cwd;
        repo.hall.with_repo_lock(|| {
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
            if builder {
                crate::commands::flow::propose_as(
                    repo,
                    crate::cli::ProposeReadyArgs {
                        id: Some(self.id.to_string()),
                        summary: summary.into(),
                        tested: Some(tested.into()),
                        why: None,
                        how: None,
                        revert: None,
                        ask: report["ask"].as_bool().unwrap_or(true),
                    },
                    run.role.clone(),
                )?;
            }
            Ok(())
        })
    }
}
