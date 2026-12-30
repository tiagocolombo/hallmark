# Hallmark design

The interactive version, with the animated floor plan and the replay, is
[`design.html`](design.html). Where the two differ, this document wins: it
includes the decisions made after the page.

*Agentic development · automated review · a full record*

This document is a condensed version of the design page, plus the decisions made
since. Where they differ, this document wins. The reasons for the larger choices
are in [`decisions/`](decisions/), and the facts they rest on are in
[`spikes.md`](spikes.md).

The name comes from Goldsmiths' Hall in London, where silver was tested and
stamped before it could be sold.

## What it is

Hallmark is a local, agent-first development loop for any git repository, driven
from Claude Code. It works like this:

1. **You start work** with a prompt or a GitHub issue. Each piece of work becomes
   an **item** (`H-0042`) with its own branch and worktree.
2. **Dev agents build it with you** in a normal Claude Code session. Hooks record
   every prompt, turn and commit.
3. **You say it's ready.** Hallmark freezes the commit and queues the item.
4. **Checks run first.** They are the repo's own gates: tests, lint and build.
   A red build never reaches a model.
5. **An independent principal engineer** (the *assayer*) reviews the frozen
   commit. It runs headless, with a fresh context and rules read from the base
   branch.
6. **A fixer agent** addresses the findings. The loop repeats until the reviewer
   approves, or until three rejected reviews escalate the item to you.
7. **The approval is a hallmark**: a git note bound to that exact SHA. Only a
   hallmarked commit can be pushed and opened as a PR. When the PR opens, the
   item closes.

Every step is appended to the item's **journal**, so you can always see what was
rejected, fixed and passed, and why.

**Light and dark.** In Addy Osmani's terms, a *dark* software factory runs a
loop with nobody watching, and a *lit* one keeps a person where a wrong
answer is expensive. Hallmark sets the switch per loop, never for the whole
line. The checks, the review, the fixes, shipping and the Delivery office run
dark: each is judged by a script or the reviewer's rubric, which is cheap,
frequent and hard to game. A person stays in three places: deciding what to
build, any escalation, and merging. Merging goes dark only when you turn on
the merger (`[merge] mode = "auto"`, ADR 0048), and `[merge] lit` keeps chosen
paths, such as CI workflows or release settings, lit. Risk tiers (ADR 0063)
sit between: a PR that touches `[merge] one_approval` or `two_approvals`
paths, or that the reviewer marked `needs_person` (unless `[merge]
needs_person = "note"`, ADR 0072), merges only once that many people have
approved it, and the tier is the PR's `## Risk`.

The product is one Rust binary, `hall` (crate `hallmark`), for macOS, Linux and
Windows:

- With no arguments, it opens the terminal app on a terminal, and prints the
  status as JSON otherwise. Before the first project it opens `hall web` on
  Welcome instead, where there is a browser (ADR 0100).
- `hall web` serves the same views, and the settings, as a web app on
  127.0.0.1 whose every call is a hall command (ADR 0052). Welcome makes the
  first project and plans it there, in one background run of `hall project
  new` whose request is kept in `<user data dir>/welcome` (ADR 0100).
- Its subcommands serve agents, the coding tools' hooks and the daemon.

## Vocabulary

| Term | Meaning |
| --- | --- |
| `hall` | the command |
| item | one piece of work, from first prompt to PR |
| journal | the item's append-only history |
| assayer | the principal-engineer reviewer, plus the check runner |
| fixer | the agent that addresses findings; it can dispute but never approve |
| hallmark | an approval bound to one commit (`refs/notes/hallmark`) |

## The building

The docs and the terminal app describe Hallmark as a building.

| Room | What happens there | State(s) |
| --- | --- | --- |
| Front Desk | Intake: `hall new`, `hall new --issue`, `hall adopt`; the backlog: `hall start` | `backlog` |
| Workshop | Development; each bench is a worktree | Development |
| Your Office | The inbox, escalations only: questions, "ready?", escalations, holds, CI that never ran | Awaiting you, Escalated |
| Post Room | Every handoff passes here; a copy goes to Records | (all transitions) |
| Records | The journal | Dropped, Closed (history) |
| Library | Learnings distilled from closed items, kept next to the journal | — |
| Assay Office | The test bench (checks) and the principal engineer (review) | Checks, Review |
| Repair Shop | The fixer. It finishes what an earlier fix run left uncommitted (see "Uncommitted changes" below, ADR 0105) | Fixing |
| Stamping Room | The hallmark is struck | Hallmarked |
| Dispatch Dock | In a created project with target `local` and no `origin`, or an added one with no `origin` whose target you set to `local` (an `origin` added later sends its work to the ship command), verifies the note as the push gate does and merges into the base on this machine, with a merge commit when the base moved (`merged_locally { sha, base }`, ADR 0083). While the base's checkout is dirty the item is held as `dirty_base`; each pass looks again and lifts the hold once it is clean. Otherwise rebases onto the latest base; the ship command opens the PR, whose description is What, Why, How, Testing, How to revert (ADR 0057) and Risk (ADR 0063); `update` updates an adopted or reopened one. Each review is posted as a PR comment (`review_comment`, ADR 0039). If that PR already merged with the hallmarked work in it, the item closes with nothing pushed | Closed |
| Delivery Office | Watches each shipped PR until it merges; when the PR an item is stacked on merged and GitHub points the item's PR at the configured base, records that base (`retargeted { base, below }`; the shipper does the same when it ships after the merge), and a rebase replays only what is above `below`; a headless dev run rebases conflicting ones, addresses new review comments (ADR 0030) and fixes red CI (ADR 0031); a rebase that leaves the approved change as it was keeps its approval with no review (ADR 0049); a CI fix whose checks pass on a re-run goes back to its PR without a run (ADR 0047); its dev runs finish what an earlier one left uncommitted, before a rebase too, and a run that addresses CI failures or PR comments and commits nothing still goes to review when the PR's head is an ancestor of a newer branch head (ADR 0105). With `[merge] mode = "auto"`, the merger merges each ready PR, one at a time per base, in dependency order (ADR 0048), and brings each PR up to date only at its turn (ADR 0050). Once the PR merges or closes, the sweeper removes the item's worktree (ADR 0040). For 30 days after, the `reverts` worker watches the base for a revert of the merged PR: one is recorded on the item, put in your inbox, counted by `hall stats` and distilled again by the librarian as a miss (ADR 0061) | Closed, Development (rebasing, addressing comments) |

**Uncommitted changes** (ADR 0105). Around each fix run, Hallmark records what
it left, each file's index entry and worktree content, in the item's
`left.json`. A file that still has both is the next run's to finish, in the same
review round. A tracked file with anything else is a person's and stops the
item; `hall retry` then hands over the files it was stopped over, as they are at
that moment, and no other retry hands over anything. When Hallmark dies during a
run, what is uncommitted and was not already a new file before it counts as the
run's.

A **watchman** patrols the corridor. It flags any item with no new event for
`stuck_after` (30 minutes by default), and a daemon that has stopped.

Only a few rooms use a model: the Workshop, the Assay Office review, the
Repair Shop, the Delivery Office's headless dev runs (a conflict, comments,
red CI), and a little at the Front Desk and in the Library. Everything else,
the merger included, is a script.

## Item states

States are written in snake_case in JSON.

| State | Who acts | Room |
| --- | --- | --- |
| `backlog` | nobody yet: no branch or worktree; on autopilot, the daemon starts it | Front Desk |
| `development` | you and the dev agent, or the Builder | Workshop |
| `awaiting_you` | you | Your Office |
| `checks` | the assayer's gates (a script) | Assay Office |
| `review` | the principal engineer | Assay Office |
| `fixing` | the fixer | Repair Shop |
| `escalated` | you | Your Office |
| `hallmarked` | the shipper | Stamping Room |
| `closed` | nobody; terminal | Dispatch Dock |
| `dropped` | nobody; terminal | Records |

Transitions:

| From | Action | To |
| --- | --- | --- |
| backlog | `start` (`started`: the branch and worktree are made, stacked on the open PR it waits for or from the latest base) | development |
| development | `propose-ready` (agent thinks it's done), nothing left to confirm (`auto_ready`) | checks (`proposed_ready`, then `ready`) |
| development | `propose-ready --ask`, or something left to confirm | awaiting_you |
| development, awaiting_you | `ready` (freeze SHA, queue) | checks |
| awaiting_you | `pull-back` ("not yet") | development |
| checks | checks pass | review |
| checks | checks fail | fixing |
| checks | checks fail for the `max_check_failures`-th time in a row (3) | fixing, held for you (`checks`) |
| review | approve (0 blockers, 0 majors) | hallmarked |
| review | changes requested | fixing |
| review | changes requested, `max_rejects` reached (3) | escalated |
| fixing | fix submitted | checks |
| escalated | `retry` (allow one more round) | fixing |
| awaiting_you, checks, review, fixing, escalated, hallmarked | `pull-back` | development |
| hallmarked | shipped (PR opened) | closed |
| hallmarked | merged_locally (merged into the base on this machine, ADR 0083) | closed, merged |
| hallmarked | the rebase onto the base conflicts, or changes the patch (`pulled_back`; the review then reads only what changed, ADR 0049) | development |
| closed | the PR conflicts, has new review comments or red CI (the Delivery office reopens it), or it is behind its base on files it touches, or conflicts, and its turn in the merge queue has come (the merger reopens it, ADR 0048, ADR 0050; with the merger on, the watch leaves conflicts to it) | development |
| development | reopened for red CI, and the checks passed on a re-run with nothing moved (`restored`, ADR 0047) | closed |
| any non-terminal | `drop --reason` | dropped |

Rules:

- **Closed is the end.** Later PR feedback starts a new follow-up item.
- **`ready` is idempotent.** On an item already in the loop at the same SHA,
  `ready` returns the current result. At a different SHA, it fails with
  `ITEM_IN_REVIEW` (exit 4) and suggests `hall pull-back`.
- **A pending rebase blocks `ready`.** While the Delivery office's rebase
  request stands and the base isn't an ancestor of HEAD (or a rebase is
  half-done), `ready` and `propose-ready` (`--ask` too) refuse with
  `WRONG_STATE` and keep the request, so the conflicting commit never reaches
  review (ADR 0043).
- **A script decides when to stop.** Loops end when the hallmark exists or the
  round limit is reached, never because an agent printed "done". Failed
  checks count too: after `max_check_failures` in a row the item is held, so
  fixes that never turn the gates green don't loop.
- **The state is derived, not stored.** The state machine folds the item's
  events to get its state. `item.json` is only a cache (ADR 0008).

## The journal

```text
$(git rev-parse --git-common-dir)/hallmark/   shared by every worktree, never committed
├─ items/H-0042/
│  ├─ events.jsonl        the journal: append-only, source of truth
│  ├─ item.json           cached snapshot (title, branch, worktree, state)
│  └─ runs/               each headless run, streamed as it happens:
│                         <stamp>-<role>.jsonl, plus .lock, .stderr and prompts
├─ plans/P-0001/
│  ├─ events.jsonl        a plan's journal, append-only
│  └─ runs/               the Product Manager's and Lead's runs behind it
├─ events.jsonl           repo-level events: prompts and notifications from
│                         sessions with no item, gate denials
├─ sessions/<id>.json     session → item binding, transcript byte offset
├─ queue/H-0042.json      tickets waiting for the assayer
├─ checks-cache/<key>.jsonl  every gate run, red or green, by tree, command,
│                         gates and OS; passes are served instead of rerun
├─ counters.json          next item and question numbers
└─ index.sqlite           derived; `hall reindex` rebuilds it
```

- The journal lives in the git common directory, so it outlives worktrees and
  every worktree sees the same journal. So does the Library. A worktree holds
  only the item's checkout, and the sweeper removes it once the item is done
  (ADR 0040).
- It is private, because it includes your prompts, and it is never committed.
- Writes take an exclusive file lock (fs4) and append one line each.
- State changes lock the item's file, fold its events, check the transition and
  append, all as one step.
- The SQLite index (rusqlite, bundled) catches up from the files on read.
  Usage, inbox and history queries use it. Deleting it loses nothing.
- Each headless run with an item streams into `runs/<stamp>-<role>.jsonl`
  as it happens: Claude's stream-json, line by line, then one
  `{"type":"hall_run_end",…}` line from the runner once the process has
  exited, with its duration, exit code and failure (ADR 0041). The result is
  the stream's last `result` line; stderr, when there is any, sits beside it
  as `<stamp>-<role>.stderr`. A fallback-model retry is a run of its own,
  with its own file. Runs are debugging records, like `checks/`, not events.

Every line is one event:

```json
{"v":1,"t":"2026-10-09T10:04:12Z","actor":"you","event":"ready","item":"H-0042","sha":"7c2d018","round":1,"note":"cap at 6 attempts done"}
```

The journal records:

- prompts and turn summaries
- every commit, and which findings it claims to fix
- every check run, with its exit code, duration and failing output, or
  `cached` when a pass on the same tree was reused
- every verdict, with each finding's lens, severity, file, line and scenario
- your decisions, with reasons
- questions and answers
- notifications
- usage for every model run
- the hallmark, the PR link, and the time spent in each state
- a revert of the merged PR on its base, with the commit it landed as and
  the commit that undid it (ADR 0061)

## The hallmark and the gates

The hallmark is a git note under `refs/notes/hallmark` on the approved SHA. Any
later commit has no note. The note is JSON: the item, the commit, the round, the
reviewer's model, the findings still open, and `actor`, who approved it:
`assayer`, or `you` when a person recorded the verdict with `hall verdict` (a
human override). Notes struck before `actor` existed don't have it. Agents may
not run `hall verdict`, and the fixer's and the Builder's headless runs may not
run `hall ready`, `hall retry` or `hall drop` either.

A note on `HEAD` is a hallmark only when Hallmark struck it (ADR 0045), because
anyone with git can write a note. The push gate checks three things:

- The note parses as the hallmark's JSON, version 1.
- Its `sha` is `HEAD` itself, so a note copied from an approved commit doesn't
  count.
- The journal of the item it names records `hallmarked` at `HEAD`.

A denial says which check failed, for example *"its note is for 3f2a9c1, not
e87f7ed"*.

One `PreToolUse` hook, `hall hook pre-tool-use`, enforces two gates. Both apply
only in repos where `hall init` has created `<git-common-dir>/hallmark`
(ADR 0010).

**The push gate.** It denies a push unless `HEAD` has a hallmark: `git push`,
`git send-pack`, `git http-push`, `git subtree push`, `gh pr create`,
`gh pr merge`, a `gh api` write to a PR, ref, merge or contents path, and the
configured ship command.

- Compound shell commands (`&&`, `||`, `;`, `|`, newlines) are split, and each
  part is checked. Heredoc bodies are data, except when a shell reads them.
- Leading `cd …` steps, `VAR=value` assignments and shell keywords are skipped,
  and so are git global options such as `git -C dir push`.
- It sees through wrappers (`env`, `command`, `exec`, `sudo`, `nohup`, `time`,
  `timeout`, `nice`, `ionice`, `caffeinate`, `stdbuf`, `xargs`,
  `nix develop --command`, `direnv exec`, `mise exec --`, `devbox run --`),
  `sh|bash|zsh -c` with any option cluster holding `c` (`bash -ec`), `eval`,
  command substitutions, git aliases (`git -c alias.p=push p`, and aliases in
  git config), and the commands git runs itself (`rebase -x`, `bisect run`,
  `submodule foreach`). A wrapper at the start of `ship` or `update` is not
  part of the ship command's prefix.
- `[capture] push_guard = "strict"` (the default) covers what it can't read:
  inside an item's worktree, a command that may push but can't be followed (a
  script mentioning `push` or `release`, an unknown git subcommand, a `gh`
  command that changes GitHub, a computed command word) is denied too, unless
  `[capture] push_allow` lists it. `parse` turns this off.

**The note gate.** The hallmark is a git note, so `git notes` writes (`add`,
`append`, `edit`, `copy`, `remove`, `merge`, `prune`) and `git update-ref` on a
notes ref are denied unless `HALL_ACTOR` is `assayer` or `shipper`. Reading
notes (`git notes show`, `list`) passes.

**The edit gate.** It denies an `Edit`, `Write`, `MultiEdit` or `NotebookEdit`
inside the repo but outside an active item's worktree, and also a Bash
`git commit` outside one. The denial's reason is Hallmark's error JSON, which
names what to run: `hall new --title "…"` or `hall adopt`. Claude reads it,
creates the item and carries on. Files outside the repo are never gated.

`[capture] mode` sets how the edit gate behaves:

- `gate` (default): deny.
- `ask`: return `permissionDecision: "ask"`, so you decide.
- `off`: only `/hallmark` starts items.

`[capture] free` (default `["docs/", "*.md"]`) lists paths that need no
item: questions, documents, architecture and requirements aren't development
work (ADR 0030). Edits there, and commits of only those paths, aren't gated.

## How Claude knows to use Hallmark

From most explicit to the one that can't be skipped:

1. **The `/hallmark` skill.** It covers starting work, ready, pull-back and
   status.
2. **The skill description.** It matches natural requests such as "pick up #212"
   or "what's in review?".
3. **The `SessionStart` hook.** It injects the item's context, or how to start
   one.
4. **A short Hallmark section in CLAUDE.md, AGENTS.md and GEMINI.md.**
   `hall init` writes it between `<!-- hallmark:start -->` and
   `<!-- hallmark:end -->`. It follows symbolic links within the checkout,
   updating each shared target once. It refuses links outside the checkout
   and leaves files with unpaired markers unchanged.
5. **The edit gate.** This is the guarantee.

## Hooks

Each hook runs `hall hook <event>`, never a shell script, so Windows works.

The events below have Claude Code's names. The other engines' events map to the
same ones, and `hall hook` reads and answers in each engine's protocol
([ADR 0108](decisions/0108-hallmark-in-every-engine.md)). Each engine registers
only the events it has; `hall setup <engine>` installs them.

- `hall setup claude` writes the absolute path of the `hall` binary into the
  installed `hooks.json`.
- Hooks never break a session: on an internal error, they exit 0, print nothing,
  and log the error.
- Outside an initialized repo, they do nothing.

| Event | What Hallmark does |
| --- | --- |
| `SessionStart` | Injects context: the item, its state and `next`, the inbox count, or how to start an item. While the item is in development or waiting for you, it adds what you said since the last agent run (ADR 0044). |
| `UserPromptSubmit` | Records the prompt. If the item is in the review loop, it adds a note that offers `pull-back`. While it is in development or waiting for you, it adds what you said since the last agent run, once (ADR 0044). |
| `PreToolUse` | Runs the edit gate and the push gate. |
| `PostToolUse` | Records commits. It binds the session to the item when `hall new`, `hall adopt`, `hall start`, `hall next --start` or `hall ask` run (not to an item left in the backlog), by reading their JSON output. |
| `Stop` | Records the turn summary (`last_assistant_message`). It reads new transcript usage from the stored offset, deduplicated by `requestId`. |
| `Notification` | Files "session waiting" as a notice, under the session's item. |

## The agent contract

Agents are the primary users of `hall`, so the command line is an API.

- **Output.**
  - JSON when stdout isn't a TTY; `--json` forces it.
  - Readable text only on a TTY.
- **Never prompts**, except the setup wizard on a terminal.
  - `hall init` and the first `hall setup` ask first; `hall setup
    --interactive` asks again. `--defaults`, or no terminal, never asks
    ([ADR 0055](decisions/0055-the-setup-wizard-asks-first.md)).
  - Destructive actions need explicit flags, such as `drop --reason`.
- **Idempotent.**
  - Repeating a command returns the current result.
- **`next`.**
  - Every reply has a `next` list of the commands that make sense now.
- **Errors are data.**
  - The shape is `{"error":{"code":"…","message":"…","next":["…"]}}`.
  - Each error has a documented exit code.
- **Self-describing.**
  - `hall help --json` lists the commands.
  - `hall schema <command|error|event|config>` prints JSON Schema generated
    from the Rust types with schemars.
- **Knows where it is.**
  - Inside an item's worktree, the item ID is optional.
  - IDs accept `42`, `H-42` or `H-0042`.

| Exit | Meaning | Error codes |
| --- | --- | --- |
| 0 | done | — |
| 1 | internal error | `INTERNAL`, `COMMAND_FAILED`, `GH_UNAVAILABLE`, `RUN_FAILED` |
| 2 | bad arguments | `USAGE`, `INVALID_VERDICT` |
| 3 | not found | `NOT_A_REPO`, `NOT_INITIALIZED`, `ITEM_NOT_FOUND`, `NO_ITEM`, `QUESTION_NOT_FOUND`, `THREAD_NOT_FOUND`, `PROJECT_NOT_FOUND`, `PLAN_NOT_FOUND` |
| 4 | wrong state | `WRONG_STATE`, `WAITING`, `WIP_FULL`, `ITEM_IN_REVIEW`, `DIRTY_WORKTREE`, `ALREADY_ANSWERED`, `CHILDREN_OPEN`, `MERGE_CONFLICT`, `BUDGET_EXCEEDED` |
| 5 | gate denied | `GATE_DENIED` |
| 6 | checks failed | `CHECKS_FAILED` |
| 7 | claimed by another agent | `CLAIMED` |

```console
$ hall ready
{"error":{"code":"ITEM_IN_REVIEW","message":"H-0042 is in review, round 2.",
  "next":["hall pull-back H-0042","hall log H-0042 --kind verdict"]}}
$ echo $?
4
```

## Commands

### Stage 1

| Command | Does |
| --- | --- |
| `hall` | The terminal app on a TTY, or Welcome in `hall web` before the first project (ADR 0100); JSON status otherwise. |
| `hall init [--defaults] [--capture] [--base] [--no-claude-md]` | Creates the journal directory. Writes `.hallmark.toml` from detected gates, a stub `.hallmark/review.md`, and the CLAUDE.md, AGENTS.md and GEMINI.md sections. Registers the repo. On a terminal, a repo without `.hallmark.toml` is first asked about every setting, or to skip (ADR 0055); `--defaults` doesn't ask. |
| `hall doctor` | Checks git, gh, the repo, Claude and every configured engine (CLI, custom adapter and API provider; API providers over the network, without a model run), and each installed engine's hooks, skills and MCP. Reports a login service naming a missing binary or another home. With start at login enabled, the installed hall using the account's default home repairs that definition automatically (ADR 0111). Each failed check names its fix. |
| `hall setup <engine> [--dry-run]` | Installs Hallmark in `claude`, `antigravity`, `codex`, `gemini` or `opencode` at user level. Plain `hall setup` does each installed one. |
| `hall new [<request>] [--title] [--issue <n>] [--open] [--branch]` | Creates an item, its branch and its worktree. `--open` starts Claude there. |
| `hall adopt [--title] [--pr] [--base]` | Turns the current branch and worktree, or an open PR (`--pr`, Hallmark's or not), into an item that updates that PR. On the branch of a shipped item whose PR is still open, reopens the item (`closed → development`). `--base` stacks it on another branch (ADR 0029). |
| `hall status [<id>] [--all\|--open]` | Lists items by state, or shows one item in detail. |
| `hall log [<id>] [--kind] [--limit]` | Prints the item's journal. |
| `hall inbox` | Lists the escalations waiting for you, oldest first. `<n> --dismiss` hides one entry and `--clear` hides them all, until each changes; `--all` shows them. `--notices` lists what the loop handles on its own. |
| `hall ready [<id>] [--note]` | Freezes HEAD and queues the item. A dirty worktree is refused, and so is a branch the Delivery office was asked to rebase that isn't on its base yet (`WRONG_STATE`, ADR 0043). |
| `hall pull-back [<id>] [--reason]` | Returns the item to development. |
| `hall drop [<id>] --reason [--keep-worktree]` | Abandons the item. The branch and journal stay. |
| `hall accept [<id>] [--note]` | Records that a person tried a merged item and accepts it (`accepted` in the journal, ADR 0084). A field on the item, not a state: nothing waits for it. Refused (`WRONG_STATE`) until the item is merged. |
| `hall retry [<id>] --reason [--tokens <n>]` | Allows an escalated item one more round, or releases a held item. When it was stopped over uncommitted changes, those files, as they are then, go to the next run (ADR 0105). A budget hold also grants that item another `per_item` (or `--tokens`); the budget is unchanged. |
| `hall propose-ready [<id>] --summary [--why] [--how] [--tested] [--revert] [--ask]` | The agent says the work is done: straight to review when nothing is left to confirm, else (or with `--ask`) it waits for you. The flags are the PR description's What, Why, How, Testing and How to revert (ADR 0039, 0057). An item with acceptance criteria is refused (`USAGE`, exit 2) until `--tested` says how each is met (ADR 0068). Refused like `ready` while a rebase is pending and the branch isn't on its base (ADR 0043). |
| `hall ask <q> [--item] [--options] [--default] [--wait] [--session]` | Records a question. |
| `hall answer <qid> <answer>` | Records the answer and resumes the asking session for Claude Code and Antigravity. Gemini CLI and OpenCode restart with the request and answer only in the item's separate worktree in this repository on its recorded branch. Otherwise, and always for Codex, the inbox asks you to pass the answer to the session. |
| `hall usage [--by item\|room\|role\|model\|day] [--since] [--item]` | Shows tokens and list-price cost. |
| `hall reindex` | Rebuilds the SQLite index from the journals. |
| `hall help --json`, `hall schema <cmd>` | Self-description for agents. |
| `hall hook <event> [--engine <name>]` | The entry point for the hooks of Claude Code, Antigravity, Codex, Gemini CLI and OpenCode. |

### Stages 2 and 3

| Command | Used by | Does |
| --- | --- | --- |
| `hall new … [--no-split] [--no-merge] [--parent] [--follow-up <pr>]` | you, your session | The Front Desk plans the request: criteria from the Product Manager, then the Lead's new item (maybe split into parallel parts), merge into an open item, follow-up or duplicate; `--follow-up` starts from PR feedback. |
| `hall merge [<child>]` | your session | Merges a parallel part into its parent's branch and closes it. |
| `hall daemon start\|stop\|status\|run [--at-login]` | you | The review loop for every registered repo (ADR 0014, 0017). |
| `hall next --role assayer\|fixer\|shipper` | agents | Claims work with a lease (exit 7 `CLAIMED`). |
| `hall new … --backlog [--after <ids>]`, `hall start <id> [--force]`, `hall next --start`, `hall plan prioritize <id> <priority>` | you, your session | The backlog: adds an item with no branch, starts one within `[plan] wip`, orders it. |
| `hall findings [<id>]` | fixer | Open findings and failing checks. |
| `hall fixed <ids> [--dispute <id> --reason]` | fixer | Records what the commit fixes, resubmits. |
| `hall verdict --file <json>` | assayer, you | Records a schema-checked verdict. Refused to agents (`GATE_DENIED`); yours is a human override, named as one in the report, the note and the PR comment. |
| `hall history [--rejected] [--lens] [--since]` | you | Closed and dropped items, and why things were rejected. |
| `hall stats [--since] [--all]` | you | How the loop is doing: reviews to approval, what became of each finding, the reviewer's noise by lens, disputes (ADR 0056). |
| `hall plan "<request>"… \| --file <path> \| P-<n> \| --open` | you, your session | Plans a list of requests together and records the plan (`P-0001`); shows one, or lists the ones not applied. Creates no items; spends usage (ADR 0068). |
| `hall plan again P-<n>` | you, your session | Plans a plan's held stories again with your answers, when the daemon hasn't. Spends usage. |
| `hall plan apply P-<n>` | you, your session | Makes the plan's items in the backlog, adds a merge's scope to its item. Once, however often it runs; no model. |
| `hall threads [<id>\|<thread>] [--kind] [--status] [--limit]` | you | The agents' conversations as Q&A threads folded from the journal: findings with their checks, answers and rulings, refuted findings, planning, questions (ADR 0070). |
| `hall eval [<id>…] [--since] [--limit] [--dry-run]` | you | The reviewer eval: today's reviewer replayed on the reverted changes, scored against the revert then and now; spends usage, never run by the daemon (ADR 0065). |
| `hall eval --role pm [<case>…] [--list] [--limit] [--jobs] [--dry-run]` | you | The planner eval: today's Product Manager and Lead on an embedded set of labelled requests, scored by code; creates nothing, spends the review budget ([ADR 0087](decisions/0087-measured-quality.md)). |
| `hall bench [--scenario] [--engine claude]` | you, CI | The factory benchmark: an embedded scenario, from an idea to an accepted story, run in a throwaway project and scored by code. On the fake runner, in CI too; on Claude only when a person passes `--engine claude`, under the review budget ([ADR 0087](decisions/0087-measured-quality.md)). |
| `hall export [<id>]` | you, shipper | The whole record as Markdown, with what each model run did, step by step. |
| `hall budget [--set k=v] [--grant [<tokens>]]` | you | The caps and today's spend. `--grant` lets the loop go past the daily cap for today (default: another `daily`) and lifts the budget pause; the cap is unchanged. |
| `hall notify test` | you | A test notification on every channel. |
| `hall web [--port] [--no-open] [-d] [-l] [--kill [<pid>]]` | you | The web app on 127.0.0.1, behind a token: every call runs a hall command a person may run from a page (ADR 0052). `-d` runs it detached; `-l` lists and `--kill` stops the running ones (ADR 0074). |
| `hall ps [--kind]`, `hall -l` | you, agents | The halls that keep running, from their locked run files in the user dir and the daemon's lock (ADR 0074). |
| `hall kill <pid>… \| --kind \| --all` | you | Stops halls that `hall ps` lists; the daemon the way `hall daemon stop` does. |
| `hall statusline` | Claude Code | One line for the status line. |
| `hall library search\|review\|retire\|distill\|import\|export` | you, agents | The Library. |

## Configuration

`.hallmark.toml` at the repo root is optional. Every key has a default, and
nothing repo-specific is hardcoded. `hall` reads it from the main checkout, so
an item can't loosen its own gate from its worktree (ADR 0012).

```toml
base        = "main"            # hall init detects origin/HEAD
worktree    = "git worktree add ../{repo}-{id} -b {branch}"
assay_dir   = ".."              # where the Assay Office keeps its checkouts
branch      = "hm/{id}-{slug}"
ship        = "git push -u origin {branch} && gh pr create --base {base} --head {branch} --title {title} --body-file {body_file}"
review_comment = "gh pr comment {pr} --body-file {review_file}"   # each review is a PR comment
gates       = []                # hall init fills these
gates_no_cache = []             # gates the checks cache never serves (network tests)
dev_commands = []               # what headless dev runs may run besides the gates
fixer       = "claude -p"       # or an external fix engine (Ralph Orchestrator…)
builder     = false             # true: headless runs build items no session works on
claude_args = []                # extra arguments for every headless run
max_rejects = 3
max_check_failures = 3          # failed checks in a row before a `checks` hold
stuck_after = "30m"
sweep_branches = false          # true: finished items' branches move to refs/hallmark/items/<id>
lenses      = "all"
rules       = ["CLAUDE.md", "AGENTS.md"]

[capture]
mode = "gate"                   # gate | ask | off
free = ["docs/", "*.md"]        # paths that need no item
push_guard = "strict"           # or "parse": deny unreadable pushes in worktrees
push_allow = []                 # commands the strict guard lets through

[merge]                         # the merger (ADR 0048)
mode       = "off"              # or "auto"
command    = "gh pr merge {pr} --squash --match-head-commit {pr_head}"
require_ci = true
lit        = []                 # paths a person merges
one_approval  = []              # paths that need one person's approval (ADR 0063)
two_approvals = []              # paths that need two
needs_person  = "hold"          # or "note": the reviewer's request is noted, not held (ADR 0072)

[intake]
split          = "auto"         # the Front Desk plans requests; or "off"
max_parts      = 4
max_item_lines = 400            # the most a merge may grow an item to; more is sliced (ADR 0068)

[plan]
wip = 3                         # items in progress before `hall start` refuses another; 0 for no limit

[budget]                        # runs are capped by default too (per-run max_usd)
daily           = "4M"          # default caps; "none" turns one off
per_item        = "800k"
review_model    = "opus"
fix_model       = "sonnet"
intake_model      = "sonnet"     # the Product Manager and the Lead
intake_fast_model = "haiku"      # when no other item is open
librarian_model   = "haiku"
build_model       = "sonnet"     # the Builder
# [budget.review] max_usd = 3.00, daily = "2M"

[library]
search         = "builtin"      # or "qmd"
briefing_limit = "6k"
auto_accept    = []
retire_after   = "90d"
commit         = false          # true: records items commit learnings and pages (ADR 0066)
gazette_dir    = "docs/gazette"

[extensions]                    # skill packs by other authors (ADR 0038)
# mattpocock = ["planner", "developer", "reviewer", "fixer"]

# [notify] usually lives in <user data dir>/hallmark/config.toml
```

**Templates.**

- The placeholders are `{repo}`, `{id}`, `{branch}`, `{slug}` and `{title}`.
- Commands run through the platform shell: `sh -c`, or `cmd /C` on Windows.
- When a custom worktree command doesn't say where it put the worktree, Hallmark
  finds it with `git worktree list --porcelain` by branch.

**An example override** for a repo with its own tooling:

```toml
worktree = "rig wt new {branch}"
ship     = "rig submit --pr"
gates    = ["rig test", "rig run build"]
```

**Gate detection.** `hall init` detects the gates from the files it finds:

| Found | Gates |
| --- | --- |
| `package.json` scripts | run through npm, pnpm, yarn or bun, chosen by lockfile |
| Cargo | `cargo test`, `cargo clippy` |
| Go | `go test ./...`, `go vet ./...` |
| pytest | `pytest` |
| Makefile | its targets |
| justfile | its recipes |

## The principal engineer (Stage 2)

The role is defined once, in the plugin:

- `agents/principal-engineer.md`: the role, with read-only tools.
- `skills/principal-review/`: how it reviews.
- `schemas/verdict.json`: the exact shape of the verdict.
- `agents/verifier.md` and `schemas/verification.json`: the verifier
  (ADR 0062). With `verify = "<model>"` in `.hallmark.toml`, a second,
  cheaper run in the same checkout takes the verdict's blocking findings
  and tries to refute each one by reading the code; a finding it can show
  is not real is dropped before the verdict is recorded, and the
  `verified` event and the review report say which and why. It never adds
  findings or touches rulings on earlier rounds, shares the review budget,
  and when it can't run the verdict stands.

A change that touches a `security_review` path (ADR 0064) gets a second
run of the same agent over the same change, with only the
`security_tenancy` lens at `max` effort; its new findings join the
round's verdict before it is recorded, its summary is appended, and a
`security_pass` event records what it did. When the pass fails, the
verdict stands. A budget stop or the plan limit records no verdict, and
the round is reviewed again after the grant or the reset.

It runs headless with a fresh context:

```sh
claude -p --plugin-dir "$PLUGIN" --agent principal-engineer \
  --json-schema "$PLUGIN/schemas/verdict.json" \
  --output-format stream-json --verbose \
  --max-budget-usd 6 "Review H-0042 round 2: commit b81f3e4 against main" < /dev/null
```

**Lenses.** Every review applies seven lenses:

| Lens | Asks |
| --- | --- |
| First principles | Is this the simplest change, in the right layer? |
| Correctness | Edge cases, errors, concurrency, idempotency, retries |
| Security & tenancy | Authorization, isolation, secrets, injection |
| Data & migrations | Reversible and safe on live data? |
| Evidence | Do the tests prove it? Did the test count drop? |
| Operability | Can someone on call see it fail and recover? Does it waste CPU, memory or model runs? |
| Repo rules | CLAUDE.md, AGENTS.md and the rule files they list |

**Severities.**

- There are four: blocker, major, minor and nit.
- Approval means 0 blockers and 0 majors.
- A finding the reviewer marks `pre_existing` (the base already had the
  defect and the change doesn't make it worse) is recorded and shown but
  never counts toward approval, and the fixer may leave it (ADR 0059).

**Findings.** Each finding names its lens, file, line, severity, and the
concrete scenario that breaks.

**What the reviewer reads.**

- Its rules and knowledge come from the base branch, never the PR branch, so a
  branch can't soften its own review.
- From round 2, it reads only the diff since the last round, plus the open
  findings.
- A rewrite of the hallmarked commit, such as a rebase, is compared with the
  approved change, file by file with its context lines (ADR 0049). The
  same change keeps its approval with no review run: `rebased {carried:
  true}`, a verdict by `carried`, and a note that names the approved commit.
  A difference of up to 100 lines gets a rebase review, which reads only that
  difference, at the effort its size calls for. A larger one gets a full
  review.
- On the last round before escalation (`rejects + 1 >= max_rejects`) the
  prompt says a rejection now goes to a person, and asks for a summary that
  is a diagnosis: whether the approach is wrong and what to do instead
  (ADR 0060). The bar doesn't change.

**Failures.** A run without `structured_output` counts as failed.

**Isolation** (live checks, ADR 0013 addendum and ADR 0018). Every headless run
calls the plugin's agent by its namespaced name (`hallmark:principal-engineer`),
because a branch's `.claude/agents/` would otherwise replace it. The reviewer,
intake and the librarian run with `--setting-sources user`,
`--strict-mcp-config`, no CLAUDE.md from the checkout
(`CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`) and no hooks. The review prompt carries the
`principal-review` skill and the base branch's rules itself, because a headless
`--agent` run doesn't preload skills.

**Confinement** (ADR 0053, `[sandbox]`). Isolation keeps a run on its task;
confinement keeps it off the host. Every Claude Code run, the resume included,
gets `--settings` from `runner::confinement`:

- its file tools read only inside the run's directories, and never the
  credential paths in `deny_read`;
- its commands run in Claude Code's sandbox (macOS, Linux, WSL2). They write
  only the run's directory, the temp dir and the worktree's git directory,
  never its hooks or config. They also start programs, and read the caches,
  under `allow_read` (ADR 0088: toolchains in the home directory, never
  writable, never overlapping `deny_read`). They reach only the repo's `domains` and
  `unix_sockets`, can't skip `--allowedTools`, and can't retry unsandboxed.

Codex uses `read-only` for review and `workspace-write` for the Builder
and fixer; Antigravity (`agy`) uses `--sandbox`, with `--mode auto` for the
Builder and fixer (`accept-edits` when `[sandbox] mode = "off"`). Where
`agy`'s sandbox doesn't run, a write run is refused unless the mode is `off`
([ADR 0101](decisions/0101-headless-agy-permissions.md)). Its
`--settings` allow the role's `allowed_tools` as `command(...)` rules (`Grep`
is `grep`; `Glob` is `ls` and `git ls-files`), and deny reading `deny_read`
and, for a Builder or fixer whose changes Hall commits, `git add`,
`git commit`, `hall fixed` and `hall propose-ready`. They also carry
`allow_read`, `allow_write`, `unix_sockets` and `domains`, and what the run's
permitted gates and `dev_commands` need for `nix` and `cargo`; a read-only run
permitted none of those commands gets only the read rules
([ADR 0103](decisions/0103-agy-runs-the-gates.md)). For a
`nix develop --command` gate, Hall loads the dev shell on the host first, only
from the main checkout and only when the worktree's flake is identical; the
gate itself runs in the sandbox
([ADR 0110](decisions/0110-agy-gets-the-dev-shell-from-hall.md)). When the
sandbox still refuses a gate, a writer's run fails and the next engine goes on from its
edits. Codex gets no extra writable directories. Hall checks the lease, worktree, Git
directory, branch, HEAD and reported paths before it commits the worktree
changes and records a proposal or settles a fix ([ADR 0099](decisions/0099-codex-writers.md)).

A new project's foundation is built only by Claude Code in this sandbox
([ADR 0109](decisions/0109-foundations-stay-in-the-sandbox.md)): with another
engine or no sandbox the item is held, and the run never falls back. It may
reach the registries the Architect named, gets rules for that stack's
generator, package manager and tests, and downloads into `hall-cache` in the
worktree's git directory.

`[sandbox] private_caches` does that last part for later Builder, fixer and
Delivery office runs, by the engine of each attempt. Claude Code's sandbox
lets commands write there already. Antigravity gets `read_file` and
`write_file` rules for `hall-cache` only, never for the git directory above
it, and loses its write rules for `~/.cargo/registry` and `~/.cargo/git`.
Codex in `workspace-write` can write neither that folder nor your caches, so
it doesn't get the variables; with `mode = "off"` it does.

The widenings: `allow_read` above, (ADR 0071) a fixer run after failed checks
reading the item's `.git/hallmark/items/<id>/checks` directory (`--add-dir`),
and a librarian run reading `.git/hallmark/library/learnings` (`--add-dir`,
when present). `Edit` and `Write` deny rules (for Antigravity, `read_file`
allow rules paired with `write_file`/`edit_file` deny rules in `--settings`)
keep both directories read-only, and without a deny list to extend a grant
isn't added.

Every run also drops WebFetch, WebSearch and the credentials in `remove_env`.
The fixer and dev runs have no bare `Edit` or `Write` rule, so `acceptEdits`
keeps their edits in the worktree. `claude_args` that would loosen any of
this make `.hallmark.toml` invalid. The Assay Office's own gate runs and a
non-`claude` fixer engine are not confined.

**The fixer.** `agents/fixer.md`:

- runs in the item's worktree;
- commits and records its fixes, or returns the files and claims for Hallmark
  to commit and record on Codex and Antigravity;
- runs the tests related to its fix and the quick gates; the checks after it
  run every gate in full, once per round (ADR 0095);
- checks its whole diff once, including uncommitted edits and new files.
  It checks for tests that fail without each changed behaviour, the same
  mistake in sibling callers and code paths, and agreement with docs and repo
  rules. It repairs what it finds in the same run before submitting (ADR 0114);
- can dispute a finding with a reason, including one that asks for evidence
  only a merge can give;
- submits what it fixed even when other findings stay open (ADR 0107);
- can never approve.

The diff starts at the last reviewed commit still in the branch's history.
If that commit is missing, Hallmark uses the fork point with the base,
including a remote base when the local one is unavailable. If neither start
is available, Hallmark holds the item before starting the fixer.

**The Builder** (ADR 0084, off unless `builder = true`, which `hall project
new` writes). `agents/builder.md`:

- develops an item in development that no session has worked on, one at a
  time, in the item's worktree;
- gets the request, the criteria and the Lead's advice;
- commits as it goes and ends with `hall propose-ready`. A run that ends
  without it failed, and the second failure in a row holds the item;
- can never approve, and runs under the fixer's sandbox rules;
- runs a foundation's new gates from `hall propose-ready`, inside its sandbox.
  Called anywhere else, that command runs nothing from the branch and leaves
  the item waiting for a person;
- gives way to a session: binding one ends the Builder's lease
  (`lease::take_over`), and the runner, which looks at that file every two
  seconds, stops the run. No `run_failed` is recorded.

**The Architect** (ADR 0100, `src/architect.rs`). `agents/architect.md`,
`schemas/architect.json`:

- runs on a tick of the Builder's worker, before the Builder's first run, and
  only on the item that a plan's `foundation` decision made;
- gets the foundation's request, which holds the brief, and returns a stack,
  a short design note and the stack's package registry hostnames. A stack the
  brief names is the one it picks;
- writes nothing: Hallmark commits the note as `docs/stack.md` on the item's
  branch. It first records the stack, note and registries under the item's
  journal directory, so the foundation Builder run gets the registries in its
  sandbox before `.hallmark.toml` is on the base, and an
  interrupted commit is redone without another run. While the branch's history
  has `docs/stack.md`, it doesn't run again;
- the foundation Builder's prompt adds the scaffold rules (generate into
  `_scaffold`, move up to the root, keep existing files, add a passing test,
  set `gates`, `[sandbox] domains` and `private_caches` in
  `.hallmark.toml`), and
  `hall propose-ready` checks those conditions before proposing;
- is isolated and budgeted as intake is, and gives way to a session as the
  Builder does.

An item records that a session joined it, or that you took it back (a
pull-back without a reason, a reopen), as `attended`, so an idle tick reads
only the index.

We built our own reviewer rather than use the built-in `/code-review`. The
reasons are in spike 6 and ADR 0007.

## Usage and budgets

Every model run is recorded with its tokens (input, output, cache read and cache
write), turns, duration and list-price cost.

**Sources.**

- **Headless runs.** Usage comes from the `result` line that ends
  `claude -p --output-format stream-json --verbose`.
  - `modelUsage` is the source of truth; the top-level `usage` can be zero or
    partial.
  - `num_turns`, `duration_ms` and `session_id` come from the top level.
  - A run stopped before its result line (taken over by a session, timed
    out, crashed) is charged from its stream's assistant events instead: one
    count per message id, priced from the list-price table. It counts toward
    `per_item` and the daily cap. Output tokens in those events are partial,
    so the figure is a floor.
- **Interactive sessions.**
  - The `Stop` hook reads the new `message.usage` entries from the session
    transcript.
  - Entries are deduplicated by `requestId`.
  - Cost comes from a list-price table.

**Models by role.**

| Role | Model |
| --- | --- |
| Review | Opus |
| Fix | Sonnet |
| Intake (the Product Manager and the Lead) | Sonnet; Haiku when no other item is open |
| Librarian | Haiku |
| Build (the Builder) | Sonnet |
| The Architect | intake's: Sonnet |

**Fewer, larger runs.** Even a trivial headless run loads about 30k tokens of
context. An agent run loads about 4k, because its prompt replaces the default
system prompt.

**Budgets.** There are four levels, plus the plan limit:

| Limit | Set by | When it's reached |
| --- | --- | --- |
| Per run | `max_usd` → `--max-budget-usd` (default: review $6.00, fix $2.00, intake $0.50, librarian $0.20, build $5.00; `"none"` for no cap), plus a timeout | The run stops. The item is retried once, then goes to you. |
| Per item | `per_item` | The item goes to Your Office, marked "budget". |
| Per room per day | `[budget.review] daily`, … | The room closes for the day. Items wait in order. |
| Daily total | `daily` | The daemon pauses. Your session isn't blocked. |
| Provider limit (usage, session, weekly) | Configured engines | Try the remaining providers, then pause until the earliest reset and retry automatically. `hall daemon resume` retries now. |

**Views.** `hall usage` totals by item, room, role, model or day. Planning
runs come before their item, so their `usage` stays in the repo's journal; the
item gets a `planning_cost { cost_usd, plan? }` event with its share, folded
into `planning_usd` and shown beside its own usage, never added to it. A plan's
decisions share its cost equally; planning again (failed tries too) splits
what no applied decision has taken equally over the others.

## The inbox

Your Office holds only escalations, oldest first: what the loop gave up on, or
what only a person can decide (ADR 0031). It is derived from the journal. A
dismissed entry (`hall inbox <n> --dismiss`, `--clear`) stays hidden until it
changes (ADR 0030).

| Kind | Comes from | What waits |
| --- | --- | --- |
| question | `hall ask` without an answer, or the Product Manager's question about a plan's story (ADR 0068) | that item; for a plan's, that story and what comes after it |
| replan_failed | planning a plan's answered stories again failed twice | those stories, until `hall plan again` |
| escalated | the item is `escalated`; the entry carries the escalating verdict's summary | that item |
| ready? | the item is `awaiting_you` | nothing |
| budget, run_failed, checks, ship_failed, conflict, feedback, ci_failed | a hold: a per-item cap, two failed runs in a row, `max_check_failures` failed checks in a row, a failed ship, a rebase the Delivery office couldn't finish, PR comments or failing CI its dev run didn't act on | that item, until `hall retry` (which, for a budget hold, grants the item more tokens); a `ci_failed` hold also clears when a re-run of the PR's checks passes (ADR 0047) |
| dirty_base | a hold: shipping on this machine, and the base's checkout has uncommitted changes, which it names (ADR 0083) | that item, until you commit or stash them; it then merges by itself |
| merge_failed, lit | a hold on a shipped item: the merger's merge command failed, or the PR is ready but touches a `[merge] lit` path (ADR 0048) | that item, until `hall retry` (try again; for `lit`, merge this head, or count as one person's approval when the hold waits for approvals by tier, which the merger lifts once enough arrive, ADR 0063) or the PR merges or closes |
| paused | the daemon paused its model workers: a run exhausted its provider chain, or the loop spent its daily budget (ADR 0016) | every model run, until the reset (the earliest provider reset, using 30 minutes for an unknown reset) or `hall daemon resume`; no item is held |
| ci_failed | an open PR's CI still fails after the Delivery office's fixes | a follow-up item |
| reverted | a merged PR was reverted on its base within 30 days (ADR 0061); the librarian distils it again, asking which layer should have caught it | a follow-up item, or `hall inbox --dismiss` |
| base_red | a failed check on a base's tip (ADR 0051) | that base's merge queue, until its CI is green; a PR that fixes it is merged by hand |
| ci_down | CI jobs that never started (an Actions billing limit, no runners): one entry for every PR | GitHub |
| session waiting | an answer the loop couldn't deliver to the asking session | that session |
| daemon stopped | a daemon that should run has no heartbeat | the loop |

**Notices** (`hall inbox --notices`) are what the loop handles on its own, or
news. They never reach your office and are never notified:

| Kind | Comes from |
| --- | --- |
| ci_failed | an open PR's red CI, while the Delivery office fixes it; a PR merged with red CI |
| stuck | the watchman |
| session waiting | a `Notification` hook, cleared by the next prompt in that session |
| learnings | proposed learnings in the Library |

**Asking a question.** An agent runs:

```sh
hall ask "billed or raw?" --options billed,raw --default billed --wait 4h
```

The answer comes with `hall answer Q-12 a` (or the option's text). The daemon
then resumes the asking agent's session with
`claude -p --resume <session-id> "<answer>"`.

- If a question with a default isn't answered within its wait, the agent goes
  ahead with the default, and the journal says so.
- Escalations never use a default.

**Notifications** (ADR 0020):

- hooks and the status line (`hall statusline`)
- the terminal app (and its bell), and the web app's office (`hall web`)
- the desktop (notify-rust)
- the phone: ntfy by default (a random topic), Telegram, or a Slack webhook.
  Only the item, the question and its options are sent, never code.
- a morning digest, quiet hours for the phone, a reminder every `remind`, and
  routes per inbox kind under `[notify.route]`

## The Library (Stage 2)

**What a learning is.** Learnings are Markdown files in the local store,
`<git-common-dir>/hallmark/library/learnings/`, next to the journal (ADR 0027).
Reviews read only that store: every worktree shares it, and no branch can
change what its review is told. With `[library] commit = true` (ADR 0066),
accepted learnings are also committed to `.hallmark/knowledge/`, without
their usage counts, through records items; the store stays the source. There are four kinds:

- **rule**: comes from a finding that turned out right.
- **false-positive**: what not to flag, and why.
- **map**: what a module does.
- **decision**: your ruling on an escalation.

**How learnings are made and used.**

1. A Haiku librarian distils closed items into learnings.
2. Each review receives a briefing within a token cap. The briefing combines
   learnings scoped to the changed paths, which come first, with a search of
   the rest. The cap follows the review's effort: 2k tokens at `low`, 4k at
   `medium`, and `briefing_limit` (6k) otherwise, never more than
   `briefing_limit`.
3. Each verdict says which learnings it used. Unused or contradicted learnings
   are retired; `history/` keeps every earlier version.

**Approval is yours, locally.** Learnings of kinds outside `auto_accept` wait
as `proposed`, one notice (`hall inbox --notices`). `hall library review --accept` or
`--reject` settles them at once; rejecting an update restores what it replaced.
`hall library import` brings in learnings committed under `.hallmark/knowledge/`
(by earlier versions, or by `[library] commit = true`, ADR 0066), and
`hall library export` writes the store to one file.

**Search.** Built-in search uses SQLite FTS5. tobi/qmd is an optional backend,
with one collection per repo.

**Where rules belong.** CLAUDE.md is for rules that are always true; situational
knowledge goes in the Library.

**The Gazette** (ADR 0053). The librarian's run also writes the words for the
item's Gazette, a newspaper page for people at `items/<id>/gazette.html` in
the journal: a headline, a story, a line per round, each finding in plain
words, and a diagram outline when the change has a flow worth drawing.
Hallmark sets every fact itself from the journal and lays the diagram out as
SVG. The page is one file, with no scripts and nothing from the network.
Files and links the dev agent attaches with `hall attach` become plates. The
page is reprinted from code, with no model run, when the item moves on (its
PR merges, CI reports) or a new hall prints differently. `hall gazette`, the
terminal app (<kbd>n</kbd>) and the web app's Gazette tab read it. Like the
Library, it stays local unless `[library] commit = true`.

**Records in the repo** (ADR 0066). With `[library] commit = true`, the
librarian keeps accepted learnings in `[library] dir` and each closed or
dropped item's page in `<gazette_dir>/<id>.html`. When nothing is left to
distil or reprint, it compares them with the base and, if the base is
missing any, starts a records item (`Records: …`) with `hall new`, commits
the files in its worktree and runs `hall propose-ready`. The item is then
checked, reviewed, shipped and merged like any other. Until one has shipped,
each waits for you. Only one is open at a time, records items are never distilled, and a
fingerprint of the inputs and the base tip in `library/records.json` makes an
unchanged check free and keeps a dropped records item from coming straight
back.

## Planning: the Product Manager and the Lead (ADR 0068)

`hall new "<request>"` makes two read-only runs at the Front Desk, both on the
`intake` budget (room `front`), on `intake_model`, or on `intake_fast_model`
when no other item is open:

- **The Product Manager** (`plugin/agents/pm.md`, `schemas/story.json`): a
  title, acceptance criteria and a priority. The criteria go on `created`.
  A failed run only means no criteria.
- **The Lead** (`plugin/agents/intake.md`, `schemas/plan.json`), given the
  story and the board (`src/board.rs`: each open item's request with added
  scope, criteria, state and `git diff --numstat` from its merge base):
  `new`, `merge`, `follow_up` or `duplicate`, with a target, the paths and
  an estimate.

Hallmark checks the decision (`intake::decide`): a merge needs a target in
`development` or `awaiting_you`, not a part or a records item, under
`[intake] max_item_lines` together, and on one side of `security_review`. A
merge appends `scope_added { request, criteria, reason }` to the target under
the repo lock; the state doesn't change, and `event::request_of` and
`criteria_of` fold it into the request everything reads. A follow-up is a new
item whose request names its target, and `planned { decision, target }`
records it. A duplicate creates nothing. Anything refused, or any failure,
makes one new item with the reason.

The backlog (`src/backlog.rs`, `src/commands/start.rs`) holds items whose
`created` event has `backlog { priority, estimate_lines, after }`. `hall start`
decides where the branch begins when it is made, from the journal and the PRs
as GitHub has them then, never from the plan: an open PR still at its
hallmarked commit is stacked on (with several, only one whose branch holds the
others), and anything over (merged, dropped, closed, pointed elsewhere) counts
as done. Next to an open PR, something merged means that PR's branch must have
its hallmarked commit or the commit it merged as, else the start is refused. A
PR merged into the branch below it counts as merged once that branch's item is.
The network calls come before the repo lock; the state and the limit are checked
again under it. `prioritized { by }` keeps your priority over a plan's in the
fold. On a project whose level is
`autopilot` (ADR 0084), the daemon's `autopilot` worker starts the first item
that can start, one a tick, through the same code. It reads the level from the
registry each tick, then the index, and looks at what items wait for only when
there is a place and something to start; after a look that started nothing it
waits a minute.

`hall plan` plans a list (`intake::plan_list`): the same two roles, one run
each over the whole list, on `schemas/stories.json` and
`schemas/decisions.json`. `plans::check` puts every story in exactly one
decision, runs each decision through the rules above (`intake::check`; merges
into one item add up), keeps a group under the line limit and on one side of
`security_review`, and breaks circles in `after`. What fails becomes one new
item per story, and `changed` says why. A `new` or `follow_up` still estimated
over the line limit is sliced (`src/slices.rs`): one more run of the Lead, on
`schemas/slices.json`, with only those decisions in its prompt.
`slices::cut` checks the answer (two or more, each under the limit with
criteria of its own, every criterion covered, none mixing a `security_review`
path with paths outside them) and puts the slices in place,
each `after` the one before. Hallmark picks this method from the estimate, so
a plan in which everything fits pays nothing for it. The plan is a journal of its own,
`plans/P-0001/events.jsonl` (`stories`, `planned`, then one `applied`
per decision carried out), folded by `plans::fold`;
it isn't in the SQLite index. Nothing falls back here: a run that fails or
is blocked is an error, and records nothing.

`hall plan apply` (`src/commands/apply.rs`) carries the decisions out under
the repo lock, a decision after those it waits for. A merge goes through
`intake::check` again, against its target's diff as it is now. What it writes
to an item (`created.backlog.plan`, `scope_added.plan`) names the plan and
the decision, so an apply that stopped before recording `applied` finds its
own work and goes on from there.

A new project's brief is planned the same way (`intake::From::Brief`), by
`hall project new`, with two differences. The Product Manager finds the
stories in the brief (`schemas/brief.json`, a story with the brief's words for
it as its `request`). And code, not a model, writes story 1, the foundation:
its request holds the whole brief, so a stack it names is kept word for word.
`plans::foundation_first` puts it alone in `D1`, marked `foundation`, and makes
every other decision wait for it; the fold does so again when stories are
planned again. The brief's plan is the one with that mark, so a second
`hall project new` finds it and runs no model.

A story in `stories.json` may carry a `question` (with `options` and a
`default`), at most five per plan. Recording the plan files each one as an
ordinary repo-level `question`, and `plans::set_aside` puts the story alone
in a decision. `plans::fold` works out what is `held`: that decision and all
that come after it. Without a clear story the Lead doesn't run. The `planner`
worker (`src/replan.rs`) looks only at plans with a `waiting` file, so an
idle tick reads no journal. Once every question has an answer it runs both
roles over the held stories alone, with the answers in their requests, and
records `replanned`: the new stories and decisions replace the old ones, and
what waited for an old decision waits for the new one, except that a merge
which would now wait for itself becomes a new item. A lock file keeps the
daemon and `hall plan again` from planning at once. A failure is recorded
(`replan_failed`) and tried once more, after which the inbox says so; a cap or
a usage limit isn't one.

## Parallel parts (Stage 2, ADR 0024)

For a `new` decision, the Lead also decides whether the request splits into
parts that are truly independent: disjoint paths, no ordering, each testable
alone. Hallmark checks the plan (2 to `max_parts` parts, no overlapping
paths) and fails open: any doubt makes one item.

- A split makes a **parent** item and one **child** item per part, each with its
  own branch (cut from the parent's) and worktree.
- **Your session's Claude orchestrates**: the skill tells it to run one subagent
  per child in parallel, each confined to its worktree.
- `hall merge <child>` merges a finished part into the parent's branch and closes
  it (`merged`); conflicts abort the merge and say how to resolve them.
- `hall ready <parent>` is refused (`CHILDREN_OPEN`) while a part is open, and
  `hall ready <child>` is refused: the principal engineer reviews **once**, the
  integrated parent. The daemon never takes child items.

## The daemon (Stage 2, ADR 0014, 0017)

One process (`hall daemon start`, optionally at login) runs passes over every
registered repo; every repo, worker and slot is scheduled on its own (ADR
0026): watchman, resume, planner, autopilot, assayer, fixer, builder, shipper, delivery, delivery-watch,
merger, ci, sweeper, reverts, librarian, notify. Leases
keep one worker per item and count per phase against `[parallel]` (checks,
review, fix, ship), not one assayer per repo. Exhausting the provider chain or the daily budget
pauses the model workers until the reset, recorded as `paused`. Stopping is a
flag in the state file, so it works the same on every OS. So is the restart
`hall update` asks for: the loop ends once its runs do and starts the new
hall, unless it was stopped meanwhile (ADR 0111). Every five minutes the
daemon looks at the login service, when start at login is on, and repairs one
that names a missing binary or another home. On Windows a
daemon started by `hall daemon start` has no console (the `--at-login` task
gets one visible window from Task Scheduler), so every command it runs
(`git`, `gh`, `claude`, a gate) is created without a console window of its own
(`process::command`, ADR 0054).

The **merger** (ADR 0048) is off unless `[merge] mode = "auto"`. At most
every 20 seconds it walks each base's open shipped PRs, oldest first, and
judges each with a script, never a model: the shipped head with its hallmark,
`MERGEABLE`, CI green at that head (unless `require_ci = false`), no
standing request for changes, nothing it depends on still open (the PR it is
stacked on; `Depends on #N`, `Blocked by #N`, `After #N`, where an issue is done once closed), no `lit` path, the people's approvals its risk tier asks for
(`one_approval` and `two_approvals` paths, or the reviewer's `needs_person`
unless `needs_person = "note"`, ADR 0072;
`hall retry` counts as one, members' approving reviews of this head the rest;
ADR 0063), and
fresh (the base is in it, or the base's new commits touch none of its files;
with `update = "conflicts"`, `MERGEABLE` is enough, ADR 0051).
The first ready PR merges through `[merge] command` (`pr_merged`). If GitHub
requires an asynchronous merge for a stack, the merger sends the shipped
head as `sha` to `PUT …/merge-async`. It journals the pending UUID
(`pr_merge_requested`) and reserves the base across restarts. Each pass
polls the UUID once. An `enqueued` result ends UUID polling and switches
to checking the PR at the shipped head. Only confirmation of a merge
records `pr_merged`. Failure or ten minutes without confirmation leads
to a `merge_failed` hold.

A PR behind on its own files (with `update = "files"`, the default), or
`CONFLICTING`, is reopened with a rebase request
only at its turn (ADR 0050): walking the queue, every PR still on its way to
a merge claims its files (one waiting for another PR that claims too), and
so does every item already reopened and being brought back, against the PRs
newer than it (an older PR merges first, since the reopened one is rebased
onto it anyway); a PR that touches a claimed file waits (`waits_for`). So
each PR is rebased once, after the earlier PRs it overlaps with have merged,
and PRs on separate files move in parallel lanes. A PR waiting on a person
claims nothing, and neither does one waiting for it, or one whose CI the CI
watch gave up on. A conflicting PR is rebased at its turn even when its CI
hasn't reported, since GitHub runs no pull request CI on it, and a `lit` PR
is put to you only once nothing claims its files. With the merger on, the
delivery watch leaves conflicts to the queue. After a merge, nothing else on
that base merges until the watch records `delivered`. The merger stops the
line: when a check failed on a base's tip, nothing merges into it or is
rebased onto it until it is green again, and your office shows `base_red`
(ADR 0051). A merge also waits for the base tip's checks to finish (a new
tip with no runs yet counts as running for five minutes, or not at all with
`require_ci = false`; a run waiting on a
person doesn't; six hours is the limit), so with `files` too, PRs on
separate files merge a full base CI run apart. Other command failures hold the item (`merge_failed`); a `lit` path
holds it for you (`lit`), and `hall retry` lets that head merge.
On its usual read of a held open PR the delivery watch records a
`pr_conflict` event only when GitHub changes the known conflict status.
`UNKNOWN` leaves it unchanged. The queue, item status and inbox show the
conflict alongside the original hold until it clears or the hold ends.
Only approval waits still require the merger to read a held PR (ADR 0063).
After release the normal queue order governs any rebase.
`hall queue` shows the same judgement for every PR. Each pass also keeps its
whole plan in `merger.json`, which the terminal app shows on `m` while the
merger is on: a reader, it never calls GitHub (ADR 0022).

The **sweeper** removes the worktree of each item that is done with it
(ADR 0040): closed, not a part, and its PR merged or closed (`delivered`), or
shipped with no PR to watch. While the PR is open the worktree stays for the
Delivery office. It runs `git worktree remove` without `--force`, so a dirty
worktree is kept and said once in the live log. It never touches the main
checkout, a worktree on another branch, or one a live item still uses. It
records `worktree_removed`, and the branch and journal stay. `hall drop` and
`hall merge` remove their own worktrees, unless `--keep-worktree`. With
`sweep_branches = true` it also moves the branch of each item that is over,
dropped items and merged parts too, to `refs/hallmark/items/<id>`, one per
pass, and records `branch_swept` (ADR 0091). Only branches Hallmark made, never
one a worktree has checked out or that an open item uses as its branch or
base. The diff views and the librarian read that ref when the branch is gone.

**What an item is doing now.** `hall status <id>`, `hall watch`, the inbox,
the hooks, the HUD and the terminal app read one derived **now** block: the
item, its lease, the queue, the Live log, the check log, and the item's run
streams (ADR 0041). While the loop holds the item's lease and the latest run
began under it without its `hall_run_end` line, the block shows the run's last
step and offers `hall trace <id> --follow`. A stream without an end line alone
proves nothing, since a daemon that died mid-run never writes one. When an
item is held after failed runs and its last run has ended, the block offers
that run's `claude --resume` command (in the directory it ran in) and
`hall trace <id>`. `hall export` lists every run's steps, so the record
includes what the agents did.

## Condensing command output (ADR 0046)

`src/condense/` is a library that later commands (`hall run` and the gates)
use; nothing calls it yet. It turns a command's output into what an agent
should read: lossless on disk, lossy in context, with a drill-down.

- **Evidence is never condensed.** `git diff`, `git show` and `git log` pass
  through untouched. The list is hard-wired and can only grow.
- **Small output is untouched.** At most 2 KB and 60 lines passes verbatim.
- **What a fixer acts on stays:** the exit code, every failing test or error
  with its file:line, the first message block of each failure, the tool's
  summary line, and distinct warnings once with a count. Progress, ANSI,
  `\r` redraws, "Compiling" lines, passing tests, repeats, downloads and
  timing go.
- **One filter per family**, picked from the command line: `cargo test`,
  `cargo build|check|clippy`, `cargo fmt --check`, pytest, jest and vitest,
  `go test`, and a generic one (the first 20 and last 40 lines, repeats as
  `[xN]`). A family filter that doesn't recognise its output falls back to
  the generic one.
- **Measured honestly:** bytes and lines in and out; tokens saved are shown
  as an estimate (bytes/4) and labelled as one. A footer names the full log
  and how to show a part of it.

Each filter is a pure function over text, pinned by real or real-format
logs in `tests/fixtures/output/` and snapshots in `tests/condense.rs`.

## What we reuse

| Need | Reused |
| --- | --- |
| Skills, agents and hooks | Claude Code's plugin system |
| Every model run | `claude -p` |
| Git and GitHub | `git` and `gh`, as subprocesses |
| Terminal app | ratatui, crossterm |
| Command line | clap |
| Serialization and schemas | serde, schemars |
| File watching and locks | notify, fs4 |
| Index | rusqlite |
| Daemon and notifications | service-manager, notify-rust |
| Releases | dist (cargo-dist), a Nix package |

**Extensions** (ADR 0038) bring in skills by other authors, embedded
unchanged at a pinned commit with their license and credit, and turned on
per role in `[extensions]`. The first is Matt Pocock's skills (MIT):
`to-tickets` for the Front Desk, `tdd`, `diagnosing-bugs` and
`codebase-design` for development sessions, `code-review` for the reviewer,
`tdd` and `diagnosing-bugs` for the fixer. Headless roles get the skill in
full with a note on how it fits and a rule for running without a person,
and only when its trigger holds: the fixer reads `diagnosing-bugs` when a
gate failed and `tdd` when an open finding is about correctness or
evidence. Sessions get an index and `hall extensions show`.

Two outside tools fit at the edges:

- **Ralph Orchestrator** (MIT): only as an optional external fixer engine.
- **Claude Squad** (AGPL): only side by side, through `hall adopt`.

## Build stages

1. **Journal and hooks** (done)
   - the binary and the agent contract
   - items and the state machine
   - the journal and its index
   - the config
   - the Stage 1 commands
   - the hooks and both gates
   - the plugin skeleton with the `hallmark` skill
   - integration tests
   - CI on Linux and Windows, and on macOS after the merge (ADR 0094)
2. **The review loop** (done)
   - the daemon: checks, review, fixer, shipper and watchman
   - the principal-engineer and fixer agents, the verdict schema, and hallmarks
   - the Front Desk's intake plan and parallel parts
   - issue linking and follow-up items
   - budgets at four levels, resuming on an answer
   - the Library and the librarian
   - desktop and phone notifications
3. **The terminal app and releases** (done; releases are dry-run only)
   - views: board, journal, findings, history, live, usage and repos, and
     a run's trace on `t`, followed live (ADR 0041), and the merge queue on
     `m` while the merger is on
   - qmd as an option
   - dist releases and a Nix package
4. **The web app** (done, ADR 0052)
   - `hall web`: the terminal app's views and every setting in a browser,
     each action a hall command; updates and restarts itself
