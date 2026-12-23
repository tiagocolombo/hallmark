# Architecture decisions

Short records of the larger choices, written when the choice was made. Each one
says what problem it answered, what we chose, and what follows from it. To change
a decision, add a new record that supersedes the old one. Don't edit the old one.

| # | Decision | Status |
| --- | --- | --- |
| [0001](0001-single-rust-binary.md) | One Rust binary, `hall`, for every role | Accepted |
| [0002](0002-agent-first-cli-contract.md) | The CLI is an API for agents | Accepted |
| [0003](0003-journal-jsonl-plus-sqlite-index.md) | JSONL journal, SQLite index | Accepted |
| [0004](0004-hallmark-as-git-note.md) | The hallmark is a git note | Accepted; partly superseded by 0045 |
| [0005](0005-hooks-call-the-binary.md) | Hooks call `hall hook <event>` | Accepted |
| [0006](0006-claude-p-for-every-model-run.md) | `claude -p` for every model run | Superseded in part by 0041 |
| [0007](0007-own-reviewer-not-code-review.md) | Our own reviewer, not `/code-review` | Accepted |
| [0008](0008-state-derived-from-journal.md) | Item state is folded from the journal | Accepted |
| [0009](0009-plugin-install-via-local-marketplace.md) | Install the plugin through a local marketplace | Accepted |
| [0010](0010-gate-scope.md) | Where the gates apply | Accepted; its final control amended by 0048 |
| [0011](0011-drop-any-time.md) | An item can be dropped at any time | Accepted |
| [0012](0012-config-from-the-main-checkout.md) | `.hallmark.toml` is read from the main checkout | Accepted; amended by 0053 |
| [0013](0013-one-runner-for-claude-p.md) | One runner for every `claude -p` run | Superseded in part by 0041; amended by 0053 |
| [0014](0014-daemon-workers-and-leases.md) | The daemon is a loop of workers, with leases | Accepted |
| [0015](0015-verdicts-findings-and-approval.md) | Verdicts, findings, and who decides approval | Accepted; amended by 0039, 0059 |
| [0016](0016-budgets-holds-and-pauses.md) | Budgets, holds and pauses | Accepted |
| [0017](0017-daemon-process-and-pauses.md) | The daemon process: one instance, stop by file, pauses for everyone | Accepted; amended by 0054 |
| [0018](0018-the-assay-office.md) | The Assay Office: checks, then an isolated review | Accepted; amended by 0090 |
| [0019](0019-fixer-and-shipper.md) | The fixer, the shipper, and the record | Accepted; amended by 0039, 0053 |
| [0020](0020-notifications-resume-and-budget-accounting.md) | Notifications, resuming on an answer, and what budgets count | Accepted |
| [0021](0021-the-library.md) | The Library: learnings as reviewed files, read from the base | Superseded in part by 0027 |
| [0022](0022-the-terminal-app-is-a-reader.md) | The terminal app is a reader | Accepted |
| [0023](0023-packaging-and-releases.md) | Packaging and releases | Accepted; superseded in part by 0067 |
| [0024](0024-parallel-parts-and-follow-ups.md) | Parallel parts: the Front Desk splits, the session orchestrates, the parent is reviewed once | Accepted; amended by 0068 |
| [0025](0025-watch-ci-after-shipping.md) | Watch CI after shipping; follow-ups carry it and stack on open PRs | Accepted |
| [0026](0026-parallel-phases.md) | Every phase runs in parallel, with configurable slots | Accepted; amended by 0090 |
| [0027](0027-the-library-stays-local.md) | The Library stays local: learnings live next to the journal | Accepted; superseded in part by 0066 |
| [0028](0028-grant-the-daily-budget.md) | Grant the daily budget for today, without changing the cap | Accepted |
| [0029](0029-adopt-open-prs.md) | Adopt open PRs: reopen shipped items, take over the rest | Accepted; amended by 0039, 0042 |
| [0030](0030-delivery-and-rebase-before-shipping.md) | The Delivery office (conflicts and PR comments), rebasing before shipping, what becomes an item, a clean inbox, auto-ready, a wrapped timeline, and a daemon that doesn't die in its sleep | Accepted; amended by 0039, 0043, 0048, 0049 |
| [0031](0031-only-escalations-reach-you.md) | Only escalations reach you; the Delivery office fixes red CI; new items start from the latest base | Accepted; amended by 0047, 0048, 0055, 0061 |
| [0032](0032-old-processes-and-the-index.md) | An older hall never rewrites a newer one's index; the terminal app restarts on update | Accepted |
| [0033](0033-configurable-setup.md) | Every setting has a command, and `hall setup --interactive` may ask | Accepted; amends 0002; amended by 0055 |
| [0034](0034-delivery-watches-closely.md) | The Delivery office watches PRs closely: its own worker, a base that moved makes its PRs due, `delivered` once | Accepted; amended by 0050 |
| [0035](0035-index-fold-marks.md) | Each index row carries a fold mark; a row nobody vouches for is re-folded | Accepted; amends 0032 |
| [0036](0036-test-first-review.md) | Test-first review: an unpinned behaviour blocks approval | Accepted; amended by 0068 |
| [0037](0037-repo-skills.md) | Repo skills: `.hallmark/skills/<name>/SKILL.md`, read from the base branch, extends or replaces Hallmark's | Accepted |
| [0038](0038-extensions.md) | Extensions: skill packs by other authors (Matt Pocock's skills first), embedded unchanged and credited, turned on per role | Accepted |
| [0035](0035-semver-from-conventional-commits.md) | Versions from conventional commits: typed PR titles, release-plz tags `vX.Y.Z` on main, `hall update` names versions and says when a release is out | Accepted; amends 0023 |
| [0039](0039-pr-description-and-review-comments.md) | The PR description is What, Why and How; every review is a PR comment (`review_comment`) | Accepted; amends 0019, 0029; amended by 0057 |
| [0040](0040-a-version-for-every-merge.md) | A version for every merge: release-plz reads tags, its release PR merges at once; a GitHub Release is published by hand | Accepted; amends 0023, 0035 |
| [0040](0040-sweep-finished-worktrees.md) | The sweeper removes the worktree of each item that is done with it: its PR merged or closed, or it shipped with no PR to watch | Accepted; amended by 0091 |
| [0041](0041-watch-runs-live.md) | Watch headless runs live: each run streams into `runs/<stamp>-<role>.jsonl`, `hall trace` and the terminal app read it | Accepted |
| [0042](0042-an-update-that-pushed-and-failed.md) | An update that pushed and then failed doesn't stick its item: the lease is the remote head when this item hallmarked it | Accepted; amends 0029 |
| [0043](0043-ready-waits-for-a-pending-rebase.md) | `hall ready` waits for a pending rebase: refused while the branch isn't on its base, and the request stays | Accepted; amends 0030 |
| [0044](0044-your-reasons-reach-the-next-agent.md) | Your reasons reach the next agent: retry, continue, pull-back and ready notes go into the next run's prompt on the item, once | Accepted |
| [0045](0045-the-gate-verifies-the-note.md) | The push gate verifies the hallmark note: it parses, names `HEAD`, and its item's journal records `hallmarked` there | Accepted; partly supersedes 0004 |
| [0046](0046-condense-command-output-never-evidence.md) | Condense command output for the context, never evidence: one filter per tool family, small output untouched, the full log on disk | Accepted |
| [0047](0047-a-ci-fix-clears-when-ci-goes-green.md) | A CI fix request clears when the PR's checks go green: the fix run reads them first, the CI watch follows held fixes, and the log is the failed job's own | Accepted; amends 0031 |
| [0048](0048-the-merger.md) | The merger: shipped PRs merge without you, one at a time per base, in dependency order; `lit` paths wait for a person; `hall queue` | Accepted; amends 0030, 0031; amended by 0049, 0050, 0051, 0063 |
| [0049](0049-a-rebase-keeps-its-approval.md) | A rebase keeps the approval it earned: the same change carries it with no review, a small difference gets a review of only that difference | Accepted; amends 0030, 0048 |
| [0050](0050-the-queue-updates-prs-at-their-turn.md) | The merge queue updates each PR once, at its turn: the watch leaves conflicts to it, a PR waits for the earlier PRs that touch its files, separate files move in parallel lanes | Accepted; amends 0034, 0048 |
| [0051](0051-merge-clean-prs-and-stop-the-line.md) | Merge clean PRs as they are (`merge.update = "conflicts"`), and stop the line: nothing merges into, or is rebased onto, a base whose tip's CI failed | Accepted; amends 0048 |
| [0052](0052-the-web-app.md) | The web app: `hall web` serves a page on 127.0.0.1 whose every call is a hall command, behind a token and a host check; it updates and restarts itself | Accepted |
| [0053](0053-the-gazette.md) | The Gazette: a newspaper page per finished item, for people. Code sets the facts, the librarian's run writes the words and a diagram outline, and `hall attach` adds plates | Accepted; superseded in part by 0066 |
| [0053](0053-sandbox-every-headless-run.md) | Sandbox every headless run: file tools read only inside the run, never credentials; commands run in Claude Code's sandbox without skipping the allowlist; no web tools; `claude_args` can't loosen it (`[sandbox]`) | Accepted; amends 0012, 0013, 0019; amended by 0071, 0088 |
| [0054](0054-child-processes-without-a-console-window.md) | Every child process starts in `process::command`: a `hall` without a console (the daemon on Windows) runs `git`, `gh`, `claude` and the gates without a console window | Accepted; amends 0017 |
| [0055](0055-the-setup-wizard-asks-first.md) | The setup wizard asks first: `hall init` and the first `hall setup` offer, on a terminal, to go through every setting with its default, or to skip for the defaults; `--defaults` never asks; `hall setup` creates the user config | Accepted; amends 0033 |
| [0055](0055-a-limit-pause-is-an-escalation.md) | A limit pause is an escalation: Claude's session and usage limits (and the daily budget) pause the loop until the reset, `paused` is an inbox entry, and `hall daemon resume` retries at once | Accepted; amends 0031 |
| [0056](0056-stats-for-the-loop.md) | Stats for the loop: `hall stats` folds the journals into reviews to approval, what became of each finding, the reviewer's noise by lens and how disputes went, so a change to the reviewer can be judged | Accepted; amended by 0065 |
| [0057](0057-testing-and-how-to-revert-in-the-pr.md) | The PR description also says how the change was tested (`--tested`, then the gates that passed) and how to revert it (`--revert`, then always a `git revert` line) | Accepted; amends 0039; amended by 0063, 0068 |
| [0058](0058-review-notes-skip-paths-and-a-nit-cap.md) | The review notes say what failure looks like and which paths to skip (left out of the diff and the counts), and `max_nits` caps the nits a verdict records, enforced by the ledger | Accepted; amends 0018 |
| [0059](0059-pre-existing-findings.md) | A finding can be marked pre-existing: the base already had the defect and the change doesn't make it worse. It is recorded and shown, never counts toward approval, and the fixer may leave it | Accepted; amends 0015 |
| [0060](0060-the-last-round-asks-for-a-diagnosis.md) | On the last round before escalation the reviewer is told so and asked to make its summary a diagnosis (is the approach wrong, what instead); the escalation's inbox entry and notification carry it | Accepted; amends 0018 |
| [0061](0061-a-revert-is-a-signal.md) | A revert is a signal: the `reverts` worker watches each base for 30 days after a merge, records `reverted` on the item, puts it in the inbox, counts it in `hall stats`, and the librarian distils the item again asking which layer should have caught it | Accepted; amends 0021, 0031, 0056; amended by 0065 |
| [0062](0062-the-verifier.md) | The verifier: with `verify = "<model>"`, a second read-only run tries to refute the reviewer's blocking findings before the fixer sees them; refuted ones are dropped and recorded (`verified`), the verdict stands when it can't run, and it never holds an item | Accepted; amends 0018 |
| [0063](0063-risk-tiers.md) | Risk tiers: `[merge] one_approval` and `two_approvals` paths, and the reviewer's `needs_person`, make the merger wait for that many people's approvals on the PR (your `hall retry` counts as one); the change sets the tier, and it is the PR's `## Risk` | Accepted; amends 0048, 0057; superseded in part by 0072 |
| [0064](0064-the-security-pass.md) | The security pass: a change on a `security_review` path gets a second, security-only review at full effort, whose new findings join the round's verdict; recorded as `security_pass`; the verdict stands when it fails; a budget stop or the plan limit records no verdict | Accepted; amends 0018 |
| [0065](0065-the-reviewer-eval.md) | The reviewer eval: `hall eval` replays today's reviewer on the items whose merged PR was reverted, as a round-1 review of the commit the first review saw, and scores each case against the files the revert touched, then and now; it spends usage on purpose, under the review budget, never from the daemon | Accepted; amends 0056, 0061 |
| [0066](0066-records-in-the-repo.md) | Records in the repo: with `[library] commit = true`, accepted learnings (without usage counts) and finished items' Gazette pages reach the base through records items, reviewed and shipped like other work; each waits for you until one has shipped; one at a time, never distilled | Accepted; supersedes parts of 0027, 0053 |
| [0067](0067-aarch64-macos-releases-on-macos-15.md) | aarch64 macOS releases build on macos-15: GitHub retired macos-14, so `[dist.github-custom-runners]` picks the runner for that target | Accepted; supersedes part of 0023 |
| [0068](0068-planning-like-a-team.md) | Planning like a team: a Product Manager writes stories with acceptance criteria and priorities, and a Lead plans them against the open items (new, merge into work in development, follow-up, slices, spike, duplicate), grooms through questions (the inbox when headless), and holds waiting work in a `backlog` state with a work in progress limit | Accepted in part: step 1 built (H-0109), the rest proposed; amends 0008, 0024, 0036, 0057 |
| [0069](0069-agents-consult-the-lead.md) | Agents consult the Lead: `hall consult` answers a question about the code within the call, from the Library or a short read-only Lead run; answers are a Library kind that goes stale with its code, never briefs a review, and only decisions reach the person | Proposed; amends 0027, 0031 |
| [0070](0070-threads.md) | Threads: the agents' conversations (a finding with its verifier check, the fixer's answers and the reviewer's rulings; refuted findings; planning; questions to you) are folded from the journal and read like a Q&A site in `hall threads` and on hall web's Threads page; nothing new is recorded | Accepted |
| [0071](0071-the-fixer-reads-the-check-logs.md) | The fixer reads the check logs, read-only: after failed checks its run gets `--add-dir` for the item's `checks/` directory, with `Edit` and `Write` denied there | Accepted; amends 0053 |
| [0072](0072-the-reviewers-request-can-be-a-note.md) | The reviewer's request for a person can be a note: `[merge] needs_person = "note"` writes it on the PR and lets the merger merge; `hold` (the default) keeps ADR 0063's wait | Accepted; supersedes part of 0063 |
| [0073](0073-the-daemon-survives-a-file-handle-burst.md) | The daemon survives a burst of open files: it raises its soft open-file limit at start, a state file it can't read is an error rather than a fresh default (which would stop it), a failed state update skips a round, and a loop that ends on an error logs why | Accepted |
| [0074](0074-hall-ps-and-hall-kill.md) | `hall ps` and `hall kill`: halls that keep running (web, `watch`, `trace --follow`, the terminal app) register a locked run file in the user dir, the daemon is read from its own lock; `hall ps` (`hall -l`) lists them, `hall kill` stops them, `hall web -d` runs the web app detached, `-l` lists and `--kill` stops it | Accepted |
| [0075](0075-designs-before-building.md) | Designs before building: in grooming, a story the PM marks `visual` gets an HTML prototype in the app's own look and one marked `system` gets Mermaid diagrams (component, sequence, data, state) from a Designer role; the person approves or revises each one (never by default, headless too), and the approved version travels with the item into its criteria, context, review and PR | Proposed; amends 0068 |
| [0088](0088-toolchains-under-home-run-in-the-sandbox.md) | Toolchains under the home directory run in the sandbox: `[sandbox] allow_read` (by default the common version managers' directories, `~/.cargo/bin` but never `~/.cargo`) lets a run's commands read and start programs there, never write; an entry overlapping `deny_read` is refused | Accepted; amends 0053 |
| [0089](0089-the-daemon-skips-a-missing-repo-once.md) | The daemon skips a missing repo once, not every round: each registered repo is opened once a poll; one that's gone or not set up starts no worker jobs, is logged and recorded once when it starts being skipped and once when it's back | Accepted; amends 0014, 0026 |
| [0090](0090-assay-dir.md) | The Assay Office's checkouts go in `assay_dir`: one directory for the check slots and the review checkouts, relative to the main checkout, absolute or under `~/`, with `{repo}`; the names inside stay fixed; the default `..` keeps today's paths; empty, unknown placeholders and the git directory are refused | Accepted; amends 0018, 0026 |
| [0091](0091-the-sweeper-moves-finished-branches.md) | The sweeper can move the branches of finished items out of `git branch`: with `sweep_branches = true`, the branch of each item that is over and that Hallmark made moves to `refs/hallmark/items/<id>`, one per pass, by a compare-and-swap, never one a worktree or an open item uses; the diff views and the librarian read that ref | Accepted; amends 0040 |
