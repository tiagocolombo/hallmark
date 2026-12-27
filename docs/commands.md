# Command reference

`hall` is one binary. Run it with no arguments on a terminal to open the
terminal app. Everything else is a subcommand. `hall <command> --help` shows
every flag, `hall help --json` lists the commands for agents, and
`hall schema <name>` prints the JSON Schema of a command's output.

## The agent contract

Agents are the main users of `hall`, so every command follows these rules
([ADR 0002](decisions/0002-agent-first-cli-contract.md)):

- **Output.** JSON when stdout isn't a TTY; `--json` forces it.
- **No prompts.** `hall` never prompts. The one exception is the setup
  wizard, on a terminal: `hall init` and `hall setup` ask about every
  setting, or to skip, the first time, and `hall setup --interactive`
  whenever asked; `--defaults` writes the defaults instead
  ([ADR 0055](decisions/0055-the-setup-wizard-asks-first.md)). Destructive
  actions need explicit flags, such as `--reason`.
- **Idempotent.** Repeating a command returns the current result.
- **`next`.** Every reply includes `next`: the commands that make sense now.
- **Errors.** They are data, with a documented exit code.
- **Self-describing.** `hall help --json` lists the commands, and
  `hall schema <command>` prints the output shape.
- **Location-aware.** Inside an item's worktree, the item ID is optional.

```json
{"error":{"code":"ITEM_IN_REVIEW","message":"H-0042 is in review, round 2.","next":["hall pull-back H-0042"]}}
```

| Exit | Meaning |
| --- | --- |
| 0 | done |
| 1 | internal error |
| 2 | bad arguments |
| 3 | not found |
| 4 | not allowed in the item's current state |
| 5 | denied by the gate |
| 6 | checks failed |
| 7 | claimed by another agent |

## Setup

| Command | Does |
| --- | --- |
| `hall setup` | One-time setup: the Claude Code plugin and status line, this repo, your user config, the daemon at login, a phone topic, then `hall doctor`. Safe to repeat. The first time on a terminal (no user config yet, or a repo without `.hallmark.toml`) it asks about every setting first, or to skip for the defaults; `--interactive` (`-i`) asks again, `--defaults` never asks. `--dry-run`, `--no-statusline`, `--no-daemon`, `--no-notify`, `--force` |
| `hall config` | Reads and changes settings without editing TOML: `list [prefix]`, `get <key>`, `set <key> <value>…`, `unset <key>`. `--user` for your user config (`tools.*`, notifications). Keeps comments and checks values. |
| `hall setup claude` | Installs only the Claude Code plugin. `--statusline`, `--dry-run` |
| `hall init` | Sets up a repo. On a terminal, a repo without `.hallmark.toml` is asked about every setting first, or to skip for the defaults. `--defaults`, `--capture gate\|ask\|off`, `--base`, `--no-claude-md` |
| `hall project new <name>` | Makes a project from nothing: the folder `<projects root>/<name>` (`projects.root` in your user config, default `~/hallmark`) or `--path <dir>`, which must be empty or not exist; `git init` on `main`, with a local fallback identity (`Hallmark <hallmark@localhost>`) when git has none; `hall init` with the defaults; your brief kept verbatim as `<git-common-dir>/hallmark/memory/product/vision.md` (`--brief "<text>"` or `--brief-file <path>`); one first commit. Registered as `created`, target `local`, autopilot `autopilot` unless `--autopilot manual\|assisted\|autopilot`, memory `local` unless `--memory repo`. Run again, it returns the same project and changes nothing; after a failure partway (such as a commit that couldn't be made), it finishes the job. A registered project whose folder is gone or no longer set up is refused until you `hall project remove` it (ADR 0080). |
| `hall project add <path>` | Registers a repository you already have, running `hall init --defaults` there only when it isn't set up. Target `github` when it has a GitHub remote, else `local`; autopilot `assisted` unless `--autopilot`; `--name` to register it under another name; a name another project has is refused before anything is written. Run again, it keeps what you chose and changes nothing. |
| `hall project list` | Every registered project with its target, autopilot, memory, origin and `status` (`ok`, `missing`: the folder is gone, `not_initialized`, or `error`: it can't be read, such as a `.hallmark.toml` that doesn't parse), and the projects root. |
| `hall project remove <name>` | Unregisters a project. Its files are never deleted. An unknown name is `PROJECT_NOT_FOUND`. |
| `hall project rename <name> <new>` | Changes a project's registered name; run again, it says it's already so. An unknown name is `PROJECT_NOT_FOUND`. |
| `hall doctor` | Checks the install. Each failed check names the command that fixes it. |
| `hall update` | Installs the latest `hall` from main, or says it's already current, naming the installed version and the latest version tagged on main ([ADR 0035](decisions/0035-semver-from-conventional-commits.md), [ADR 0040](decisions/0040-a-version-for-every-merge.md)). `--check`, `--source`, `--branch`, `--no-setup` |

## Extensions

Skill packs by other authors, embedded in `hall` unchanged and turned on per
role ([ADR 0038](decisions/0038-extensions.md)).

| Command | Does |
| --- | --- |
| `hall extensions [list]` | Every extension with its credit (author, source, license, the upstream commit) and, for each role it serves, the skills and whether they're on here. Works outside a repo too. |
| `hall extensions enable\|disable <name>` | Turns an extension on or off for every role it serves, or only `--role planner\|developer\|reviewer\|fixer` (repeatable). Writes `[extensions]` in the main checkout's `.hallmark.toml` and is idempotent. The reviewer reads that file from the base branch: the reply's `note` says so until it's committed there. Refused inside headless runs. |
| `hall extensions show <name> [<skill>]` | The extension's credits and full license, or one skill as Hallmark's agents read it. Development sessions use it to read a skill when the work calls for it. |

The extensions, and what each role gets:

| Extension | Credit | planner | developer | reviewer | fixer |
| --- | --- | --- | --- | --- | --- |
| `mattpocock` | [Matt Pocock's skills](https://github.com/mattpocock/skills) by Matt Pocock, MIT | `to-tickets` | `tdd`, `diagnosing-bugs`, `codebase-design` | `code-review` | `tdd` (an open `correctness` or `evidence` finding), `diagnosing-bugs` (a failed gate) |

## Items

| Command | Does |
| --- | --- |
| `hall new [<request>]` | Plans the request, then creates an item and its worktree. The Front Desk's Product Manager writes acceptance criteria and a priority (`plan.criteria`, `plan.priority`, kept on the item); its Lead, seeing every open item, decides `plan.decision`: `new` (split into parallel parts when it can), `merge` (added to an open item in development, which the reply returns with `created: false`), `follow_up` (a new item that builds on `plan.target`) or `duplicate` (an item already covers it: nothing is created). `--no-merge` always makes a new item, and so do `--issue`, `--branch` and `--title`: they ask for a specific item, so the Lead's `merge` or `duplicate` becomes a new one (`--open` only applies to a new item). `--title`, `--issue <n>` (an issue a live item already tracks returns that item, `created: false`; `--again` starts another), `--no-split` (skips the Front Desk: one item, no criteria), `--no-merge`, `--parent <id>`, `--follow-up <pr>`, `--open`, `--branch` |
| `hall plan "<request>" "<request>"…` | Plans a list of requests together, against the open items, and creates nothing. The Product Manager writes a story for each (title, acceptance criteria, priority, a duplicate when an open item covers it); the Lead puts every story in one decision: `new`, `merge`, `follow_up` or `duplicate`, alone or grouped, with what it waits for (`after`: `D1` is this plan's first decision, `H-0042` an open item) an estimate in lines, and its `approach`: the simplest way in, what to reuse and the cost to avoid. Both roles plan for few tokens, simple code and little CPU and memory without being asked. Hallmark checks it: a decision that breaks a rule becomes one new item per story, and `changed` says why. The plan is recorded as `P-0001`. `--file <path>` (`-` for stdin) reads one request per paragraph; at most 30. It spends usage under the intake budget; a run that fails or is blocked is an error and records no plan ([ADR 0068](decisions/0068-planning-like-a-team.md)). |
| `hall plan P-<n>` | Shows a plan: its decisions in order, and their stories. An unknown one is `PLAN_NOT_FOUND`. |
| `hall plan --open` | Lists the plans that aren't applied. |
| `hall plan prioritize <id> now\|next\|later` | Sets an open item's priority. It's your call: a later plan never changes it. |
| `hall new … --backlog [--after H-0001,H-0002]` | Plans the request and leaves it in the `backlog`: its request, criteria, priority, estimate and what it waits for (`after`: what you name, and what the Lead has it follow), with no branch or worktree. A request the Lead would split stays one item, and one it would merge into an open item becomes its own item, waiting for that one. |
| `hall start <id> [--force]` | Starts a backlog item: it moves to `development` and its branch and worktree are made then. Hallmark decides from what, with no model run: when the item waits for one whose PR is open and still at the commit Hallmark reviewed, the branch stacks on that PR's branch and targets it (`stacked_on`); otherwise, and when that item merged, was dropped or its PR was closed or pointed at another branch, it starts from the latest base. `reason` says which and why. When one thing it waits for has merged and another's PR is still open, it stacks only if that PR's branch already has the merged work (the merged item's hallmarked commit, or the commit its PR merged as), and is refused (`WAITING`) otherwise. A stacked PR merged into the branch below it, not into the configured base, counts as merged once the item that branch belongs to is. The reply carries the item's `request` and `criteria`, to build to. A start that fails removes the branch and worktree it made, so it can be run again. An item that waits for one not finished is refused (`WAITING`, exit 4). So is any start with `[plan] wip` items in `development` or `awaiting_you` (`WIP_FULL`, exit 4; parallel parts aren't counted); `--force` passes that limit only. |
| `hall next --start` | Starts the first backlog item that waits for nothing, by priority, then oldest first, within the same limit. With none, it lists what each one waits for. |
| `hall adopt [--pr] [--base]` | Turns the current branch and worktree, or an open PR, into an item. A shipped item whose PR is still open is reopened: rebase it, resolve conflicts or change it, and the shipper updates the PR after review ([ADR 0029](decisions/0029-adopt-open-prs.md)). A checkout you made yourself is never removed when the item closes; only worktrees Hallmark made are swept ([ADR 0040](decisions/0040-sweep-finished-worktrees.md)). |
| `hall merge [<child>]` | Merges a parallel part into its parent's branch and closes it. |
| `hall ready [<id>]` | Freezes the commit and queues the item for review. While the Delivery office has a rebase pending and the branch isn't on its base yet, it refuses (`WRONG_STATE`) and keeps the request: release a hold so the office rebases it, or rebase yourself and run it again ([ADR 0043](decisions/0043-ready-waits-for-a-pending-rebase.md)). `hall propose-ready` waits the same way. Refused (`GATE_DENIED`) inside the fixer's headless run. |
| `hall propose-ready [<id>] --summary <s> [--why <w>] [--how <h>] [--tested <t>] [--revert <r>] [--ask]` | The agent says the work is done. With nothing left to confirm (no open question, a clean worktree, no open parts) it goes straight to review; `--ask` (or `auto_ready = false`) waits for your call. `--summary`, `--why` and `--how` become the PR description's What, Why and How ([ADR 0039](decisions/0039-pr-description-and-review-comments.md)); `--tested` (what was run or tried beyond the gates) and `--revert` (what to do beyond a `git revert`) its Testing and How to revert. An item with acceptance criteria (the Product Manager's, from `hall new`) is refused with `USAGE` (exit 2) until `--tested` says how each one is met; its `next` hints already carry `--tested`. The gates that passed are always listed after `--tested`, and the plain `git revert` line always ends How to revert ([ADR 0057](decisions/0057-testing-and-how-to-revert-in-the-pr.md)). |
| `hall pull-back [<id>]` | Returns the item to development. `--reason` goes to the development session's next prompt. |
| `hall drop [<id>] --reason <r>` | Abandons the item. The branch and journal stay. `--keep-worktree`. Refused (`GATE_DENIED`) inside the fixer's headless run. |
| `hall retry [<id>] --reason <r> [--tokens <n>]` | Allows an escalated item one more round, or releases a held item. A budget hold also grants that item another `per_item` (or `--tokens`); the budget is unchanged. On a shipped item the merger held, it lets the merger try again (`merge_failed`), or merge a PR that touches a `[merge] lit` path at its current head (`lit`) ([ADR 0048](decisions/0048-the-merger.md)). On a PR waiting for approvals by risk tier, it counts as one person's approval at that head; the merger lifts the wait when the rest arrive ([ADR 0063](decisions/0063-risk-tiers.md)). Refused (`GATE_DENIED`) inside the fixer's headless run. |
| `hall continue [<id>]` | Moves an item on from wherever it waits: releases a hold, retries an escalation, sends "ready?" to review, starts a backlog item (as `hall start` does, within the `[plan] wip` limit), or reopens its Claude session. |
| `hall attach <file\|url> [--item <id>] [--caption <text>]` | Attaches a mockup, a screenshot, a diagram or a link to the item (default: the one whose worktree this is) for its Gazette. A file is copied into the item's journal, `items/<id>/attachments/`, up to 5 MB. Images become plates on the page and other files and links are listed, each with its caption. Attaching the same file or link with the same caption again changes nothing (`added: false`) ([ADR 0053](decisions/0053-the-gazette.md)). |

A reason or note you give (`hall retry --reason`, `hall continue --reason` when it releases a hold, retries an escalation or sends the item to review (in development or while it moves on its own it keeps nothing: say it in the session; likewise `hall ready --note` on an item already in review, so `hall pull-back` it first), `hall pull-back --reason`, `hall ready --note`) goes into the next agent's prompt on that item, once, as your words: the reviewer's, the fixer's, a Delivery office run's, a resume run's, or the development session's ([ADR 0044](decisions/0044-your-reasons-reach-the-next-agent.md)).

## Seeing what's happening

| Command | Does |
| --- | --- |
| `hall` | Opens the terminal app on a TTY; prints the status as JSON otherwise. |
| `hall status [<id>]` | Lists items by state, or shows one item with a **now** block: queued (and what is ahead), the gate running, the reviewer's run, the fixer, a hold, and what you can do. While a model run is going, it shows the run's last step and offers `hall trace <id> --follow`; on a hold after failed runs, once the last run has ended, it offers that run's `claude --resume` command and `hall trace <id>`. In an item's worktree it shows that item: `--open` lists the open items anyway, and `--all` lists them with the closed and dropped ones. |
| `hall log [<id>]` | Prints the journal. `--kind <event>[,<event>…]` keeps only those event kinds (`review` means `verdict`, `check` `checks`, `fix` `fix_submitted`, `all` every event); `--limit <n>` keeps the last n. In a headless run (`HALL_HEADLESS=1`, as the reviewer and fixer run) it defaults to `--kind verdict,fix_submitted,checks`, leaving out the prompts and turn summaries; `--kind all` prints everything. A filtered reply lists the kinds it kept in `kinds`. |
| `hall watch [<id>]` | Follows an item live until it leaves the loop or needs you. `--timeout` (default 30m); `--trace` also prints the steps of the item's run while one is going. |
| `hall trace [<id>]` | A headless run (reviewer, fixer, intake, librarian, resume) step by step: what the agent read, ran and said, and how it ended. The latest run by default; `--role <role>` takes that role's latest, `--run <n>` the n-th (1 = oldest), and `--list` numbers them. `--follow` keeps printing until the run ends or `--timeout` (default 30m) passes. `--open` prints the `claude --resume` command for an ended run (with `cd <dir> &&` only while the run's directory still exists; a review checkout is removed when its run ends); it never starts anything, and a run still going is `WRONG_STATE`. A stream with no end line is *interrupted* once its writer's `<stamp>-<role>.lock` is free (older streams without that file fall back to: a newer run exists or no live lease began before it), as when the daemon died mid-run: `--list` and the terminal app say so, `--follow` stops, and `--open` works. Off a terminal each step is a JSON line (`hall schema trace-line`) and the reply is the last line ([ADR 0041](decisions/0041-watch-runs-live.md)). |
| `hall history` | Closed and dropped items, and why things were rejected. `--rejected`, `--lens`, `--since`, `--all` |
| `hall stats` | How the review loop is doing, folded from the journals of the items that ended: reviews to approval (mean, median, the share approved by the first review and the share that needed three or more), reviews, fixes and failed checks, findings raised by severity and what became of each (fixed, withdrawn, open), the reviewer's noise (withdrawn findings as a share of those raised, overall and by lens), disputes upheld, rejected or not yet ruled on (a dispute counts as ruled only once a later review has judged the finding), and the blocking findings the verifier dropped (`verifier_dropped`, the "Verifier dropped N" line; [ADR 0062](decisions/0062-the-verifier.md)); items whose journal can't be read are left out and named in `items.unreadable`. These are the numbers to watch when the reviewer's skill, lenses or model change ([ADR 0056](decisions/0056-stats-for-the-loop.md)). `--since 30d`; `--all` counts live items too |
| `hall queue` | The merge queue: every open shipped PR, by base, in the order the merger merges them, with its status (`ready`, `queued`, `merging`, `waits_for`, `behind`, `ci_pending`, `ci_red`, `conflicting`, `unknown`, `lit`, `changes_requested`, `held`, `not_ours`, `unreadable`, `updating`) and why. `waits_for` names the PRs it waits for: ones it depends on, or earlier ones that touch the same files; `updating` is an item reopened through its PR and not shipped again yet; `lit` is a PR waiting for a person: a `[merge] lit` path, or approvals its risk tier asks for ([ADR 0063](decisions/0063-risk-tiers.md)). It shows exactly what the merger will do, reads each PR from GitHub and never acts; it works with the merger off too. While the merger is on, the terminal app shows the plan of its last pass on <kbd>m</kbd>, without reading GitHub ([ADR 0048](decisions/0048-the-merger.md), [ADR 0050](decisions/0050-the-queue-updates-prs-at-their-turn.md)). |
| `hall eval` | The reviewer eval: today's reviewer replayed on the items whose merged PR was reverted (ADR 0061), as a round-1 review of the commit the first review saw, with today's skill, rules, model and agent, in a review checkout removed afterwards. Each case is scored against the revert: *rejected* when the verdict has a blocker or major, *caught* when one sits in a file the revert touched (any blocking finding when the revert's files aren't known); the verdict recorded at the time is scored the same way, so each case reads then and now. Totals give caught then and now, rejected now, and the cost. It spends usage under the review budget (role `eval`), on purpose and never from the daemon; runs are booked to the repository, so nothing is recorded on the closed item. `hall eval H-0012 H-0015` names the cases; `--since 90d`; `--limit 10` (the default); `--dry-run` lists the cases and the then-scores with no model. Run it on a branch that changes the reviewer and keep the change when the score goes up ([ADR 0065](decisions/0065-the-reviewer-eval.md)) |
| `hall eval --role pm` | The planners' eval: today's Product Manager and Lead on 40 labelled requests that ship with hall, of every type (feature, bug, question, research, design, docs, chore, ops). Each is planned as `hall new` would, with your models, but against a small made-up project and board, so scores compare across repositories; nothing is created. Code scores each answer against its labels: `duplicate` (the right one, or rightly none), `priority`, `details` (what the title and criteria keep of the request; `lost` names the rest), `unclear` (no criteria only when the request is too vague for any) and `decision` (the Lead's, after hall's checks, and its target). A check a case doesn't label is left out. The expected type and planning method are listed too, as `not_answered`: the planners don't return them yet. It spends usage under the review budget (role `eval`), about two short runs a case; a failed run is said in its case, and a budget cap or Claude's limit stops the cases that haven't started. `hall eval --role pm bug-outage docs-typo` names the cases; `--limit 5`; `--jobs 4` (the default) is how many run at once; `--dry-run` lists them with no model. Run it before and after a change to planning ([ADR 0087](decisions/0087-measured-quality.md)) |
| `hall export [<id>]` | The item's whole record as Markdown, with every model run's steps. `--out` |
| `hall threads [<id>\|<thread>]` | The agents' conversations as Q&A threads, folded from the journals; nothing new is recorded. A review finding is a question from the reviewer, with the verifier's check, the fixer's answers (`Fixed in <sha>`, `Disputed: <reason>`) and the reviewer's rulings in later rounds; a finding the verifier refuted, the request and the Front Desk's plan, and an agent's `hall ask` with its answer are threads too. Each has a status (`open`, `answered`, `resolved`, `withdrawn`, `refuted`, `closed` when its item ended with it still open) and an accepted answer when it settled. With no argument it lists every item's threads, live ones first, with a tally; an item ID lists that item's; a thread ID (`H-0042/F3`, `H-0042/R2.1`, `H-0042/plan`, `H-0042/q-<qid>`) shows one whole. `--kind finding,refuted,planning,question`, `--status open,answered,…`, `--limit` (50). An unknown thread is `THREAD_NOT_FOUND` ([ADR 0070](decisions/0070-threads.md)). |
| `hall gazette [<id>]` | The item's Gazette: its story as a newspaper page for people, `items/<id>/gazette.html` in the journal. The librarian prints it when the item is closed, escalated or dropped, and writes its words: the headline, the story, each finding in plain words and, when it helps, a diagram. Hallmark sets every fact itself: the verdicts round by round, the checks, the timeline, what was fixed and what is still open, the learnings, the cost by role. Before the librarian runs it uses the item's own words. The reply says whether this call printed it (`printed`: the page was missing, or the item moved on since, or another hall printed it) and whether the librarian's words are on it (`prose`). `--open` opens it in the browser, `--html` includes the page, `--list` lists every edition, newest first. An item still in the loop with no page is `WRONG_STATE` ([ADR 0053](decisions/0053-the-gazette.md)). |
| `hall usage` | Tokens and list-price cost. `--by item\|room\|role\|model\|day`, `--since`, `--item` |
| `hall statusline` | One line for Claude Code's status line. |
| `hall hud` | Everything the Claude Code heads-up display shows, in one call. `--session`, `--lines` |
| `hall ps` | The halls that keep running: the web app, the daemon, `hall watch`, `hall trace --follow`, the terminal app. Each has its pid, kind, start time, directory and arguments; a web server also has its port and address. `hall -l` is the same. `--kind web\|daemon\|watch\|trace\|app` ([ADR 0074](decisions/0074-hall-ps-and-hall-kill.md)). |
| `hall kill <pid>…` | Stops halls that `hall ps` lists, and never any other process: by pid, every one of a kind (`--kind web`), or `--all`. SIGTERM on Unix, `taskkill` on Windows; the daemon is asked to stop the way `hall daemon stop` does. An unknown pid is a note, not an error. |
| `hall web` | The web app, in a browser on this machine: the floor, as cards or as a Kanban board with a column per stage (Backlog, by priority; Development; Checks, Review, Fixing; Hallmarked, Shipped, Merged today), each item (its story: the request, acceptance criteria, priority, estimate and what it waits for; journal, findings, threads, diff, runs, usage, Gazette) with the actions that fit it, your office, the merge queue, records, the Gazette's editions, the Threads page (the agents' conversations), the Library, usage and budgets, settings, the daemon, `doctor`, extensions, new items, and an update button when a newer hall is out. An item's diff is its own changes only, against `origin/<base>` when the local base is behind it, and still shown after `origin/<base>` has merged it, or fast-forwarded it while its branch still exists (once `sweep_branches` has moved the branch, a fast-forwarded item shows no changes); the open diff and Gazette tabs stay as they are while you read (the diff has a Refresh button), and the other live views are read again every few seconds. It listens on 127.0.0.1, port 4747 or a free one when that's taken (`--port <n>` asks for one and fails when it's taken), opens the browser unless `--no-open`, and runs until stopped. `-d` (`--detach`) runs it in the background instead: it waits until the server listens, opens the browser, prints the address, the port, the pid and its log, and returns. `-l` (`--list`) lists the running `hall web` servers (`hall ps --kind web`), and `--kill [<pid>]` stops one, or every one without a pid ([ADR 0074](decisions/0074-hall-ps-and-hall-kill.md)). The address it prints carries a token. Every call the page makes runs a hall command in the repo you picked, so it can do what you'd do in a terminal, but never an agent's or a hook's command, and nothing that needs a terminal (`watch`, `trace --follow`, `new --open`, `setup`). Off a terminal it prints the address as one JSON line (`hall schema web-line`) ([ADR 0052](decisions/0052-the-web-app.md)). |

## Your inbox

| Command | Does |
| --- | --- |
| `hall inbox [<n>]` | Only escalations: questions, "ready?", escalations, holds, CI that never ran, a base whose own CI failed (`base_red`), a paused loop (`paused`: Claude's usage or session limit, or the daily budget; `hall daemon resume` retries now), a merged PR that was reverted on its base (`reverted`; dismiss it once you know which layer should have caught it, or `hall new --follow-up <pr>`, [ADR 0061](decisions/0061-a-revert-is-a-signal.md)). `hall inbox --notices` lists what the loop handles on its own (stuck items, waiting sessions, red CI being fixed, proposed learnings). `hall inbox 1` explains one: why it waits, the evidence, and each action. `hall inbox 1 --dismiss` hides one, `--clear` hides them all (each comes back if it changes), `--all` shows them. |
| `hall ask <question>` | Asks you a question. `--options a,b`, `--default`, `--wait 4h`, `--item`, `--session` |
| `hall answer <qid> <answer>` | Answers; the daemon resumes the asking session with it. |

## The daemon, budgets and notifications

| Command | Does |
| --- | --- |
| `hall daemon start\|stop\|status\|run` | The review loop for every registered repo. `start --at-login`; `run --once --only <workers>`. Each poll it opens every registered repo once; one whose directory is gone or that isn't set up (`hall init`) gets no worker jobs until it's back. `daemon.log` says so once when that starts (`<name>: skipped until it's back: …`) and once when it ends (`<name>: back`), and `status` shows it as `missing` or `not_initialized`. `hall daemon run --once` reports it as a skipped repo ([ADR 0089](decisions/0089-the-daemon-skips-a-missing-repo-once.md)). |
| `hall daemon resume` | Lifts a pause (Claude's usage or session limit, or the daily budget) before its time: the loop retries now. |
| `hall budget` | The caps at four levels, with today's spend. `--set key=value`; `--grant [<tokens>]` lets the loop go past the daily cap today without changing it ([ADR 0028](decisions/0028-grant-the-daily-budget.md)) |
| `hall notify test` | Sends a test notification to every channel. `--channel` |
| `hall library search\|review\|retire\|distill\|import\|export` | The Library of learnings, kept locally next to the journal; in the repo only with `[library] commit = true` (ADR 0066). Distilling an item also prints its Gazette (`hall gazette`). |

## For agents and hooks

| Command | Does |
| --- | --- |
| `hall next --role assayer\|fixer\|shipper` | Claims work with a lease. |
| `hall findings [<id>]` | Open findings and failing checks (the fixer). A finding with `pre_existing: true` was there before the change: it is listed, never blocks, and the fixer may leave it ([ADR 0059](decisions/0059-pre-existing-findings.md)). `--all` includes the settled ones. |
| `hall fixed <ids>` | Records what a commit fixes, or `--dispute <id> --reason` (the fixer). |
| `hall verdict --file <json>` | Records a schema-checked verdict. Only the assayer (`HALL_ACTOR=assayer`) and you on a terminal may run it; an agent (a Claude Code session, or any headless run but the assayer's) gets exit 5, `GATE_DENIED`, which keeps an honest agent from approving its own item (a guardrail, not a guarantee: the actor comes from the environment). Your verdict is recorded with `actor: "you"` and shown as a human override in the report, the hallmark's note and the PR's review comment. |
| `hall reindex` | Rebuilds the SQLite index from the journals. |
| `hall help --json` | Lists the commands. |
| `hall schema <name>` | Prints a JSON Schema: any command's output, `error`, `event`, `config` or `verdict-input`. |
| `hall hook <event>` | The entry point for Claude Code hooks. |
