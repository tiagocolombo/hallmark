# How Hallmark works

Hallmark is laid out like a building, named after Goldsmiths' Hall in London,
where silver was tested and stamped before it could be sold. Each piece of work
is an **item**, and it moves from room to room. The interactive version of this
page, with the animated floor plan, the state map and a step-by-step replay, is
[`design.html`](design.html). Open it from a clone (`open docs/design.html` on
macOS, `xdg-open` on Linux, `start` on Windows).

## Projects

Hallmark works in **projects**: folders it builds in, each a git repository
with Hallmark set up. They're listed in your project registry
(`<user data dir>/hallmark/repos.json`), which the daemon, the terminal app
and `hall web` read (ADR 0080).

- `hall project new <name> --brief "<your idea>"` makes one from nothing,
  under `~/hallmark` (`projects.root`). The brief is kept verbatim as the
  first entry of the project's memory, then planned: the reply is the plan, or
  the questions only you can answer. Its first item is always the
  **foundation** (the stack the brief names, or the simplest that suits it,
  something that starts, and its tests), and everything else waits for it.
  Nothing is created until `hall plan apply`. If planning fails, the project
  and the brief stay, and the same command plans it again. Before the Builder
  starts on the foundation, the Architect picks the stack and its package
  registries, and its design note is committed as `docs/stack.md`
  ([ADR 0100](decisions/0100-the-architect-picks-the-stack.md)). The foundation
  Builder run gets those registries in its sandbox, scaffolds the stack in
  `_scaffold` and moves the result up to the repository root, adds a passing
  test, and sets `gates` and `[sandbox] domains` in `.hallmark.toml` (checked
  before `hall propose-ready` accepts it). Only Claude Code in its sandbox
  does this ([ADR 0109](decisions/0109-foundations-stay-in-the-sandbox.md)).
  After it merges, later items run those gates and can reach those registries.
- With no project registered, `hall` opens the web app on **Welcome**, which
  does the same from a page: a name, what you want to build, the progress,
  the Product Manager's questions with their options and recommended answer,
  the updated plan and a button to apply it and open the board. Reloading
  follows the same plan while it updates. If the daemon is stopped, click
  **Start** in the top bar. Once a story merges, open it from **Records**
  and accept it without returning to the terminal
  ([ADR 0100](decisions/0100-welcome-makes-the-first-project.md)).
- `hall project add <path>` registers a repository you have; `hall init` in
  a repository registers it too.
- Each project records where finished work goes (`target`: `local`, merged
  on your machine, or `github`, a pull request), who starts and merges work
  (`autopilot`: `manual`, `assisted` or `autopilot`), where its memory is
  kept (`memory`), and whether it was `created` or `added`. Projects
  registered before 0.4 read as added, `github`, `assisted` and `local`.
- Every project starts on `autopilot`, unless you give another level
  ([ADR 0102](decisions/0102-every-project-starts-on-autopilot.md)). Projects
  registered before that was the default keep the level they had.
- A project `hall project new` makes has the Builder on: it builds started
  items that no session works on
  ([The Builder](configuration.md#the-builder)). `hall init` and
  `hall project add` leave it off.
- A project `hall project new` made, with no `origin` remote, ships on your
  machine: once an item is hallmarked, it is merged into its base, with a
  merge commit when the base moved meanwhile. It needs no `gh` and no setup.
  The checks don't run again on a merge commit. A conflict holds the item and
  leaves the base as it was. While the base is checked out with uncommitted
  changes the item waits: your inbox names the files, and it merges by itself
  once you commit or stash them. A repository you added ships with its `ship`
  command, unless it has no `origin` remote and you choose this with
  `hall config set target local` (adding an `origin` later sends its work to
  the `ship` command again)
  ([ADR 0083](decisions/0083-shipping-targets.md)).
- `hall project list`, `remove` (it never deletes files) and `rename` keep
  the registry.
- A `repos.json` that doesn't parse (a hand edit gone wrong) reads as empty,
  and is kept as `repos.json.bak` when the registry is next written.

## The rooms

| Room | What happens there | Who works there |
| --- | --- | --- |
| Front Desk | A request is planned against the open items: the Product Manager writes what done means, and the Lead makes it a new item (with a branch and a worktree), adds it to an open item, follows one up, or finds it already covered | `hall new`, `hall adopt`; the Product Manager and the Lead |
| Workshop | You and the dev agent build it; each bench is a worktree. With `builder = true`, a headless run builds an item no session works on ([The Builder](configuration.md#the-builder)) | your Claude Code session, or the Builder; first the Architect, on a new project's foundation |
| Your Office | Questions, "looks done?", escalations: your inbox | you (`hall inbox`) |
| Post Room | Every handoff passes through and is recorded | the `hall` CLI, the watchman |
| Records | The journal: every prompt, commit, check, verdict and decision | `hall log` |
| Library | What closed items taught, briefed to each review, and the Gazette, a newspaper page about each finished item for people; kept locally, and with `[library] commit = true` also committed through records items (ADR 0066) | the librarian |
| Assay Office | The checks, then the principal engineer's review; a change on a `security_review` path gets a second, security-only pass whose findings join the verdict; with `verify` set to a model, a verifier then tries to refute the review's blocking findings, and drops the ones it can show are not real | the assayer, the verifier |
| Repair Shop | A fixer addresses failing checks and findings. What a run leaves uncommitted, the next one finishes; your own edits there stop it until `hall retry` ([ADR 0105](decisions/0105-the-next-run-finishes-what-a-run-left.md)) | the fixer |
| Stamping Room | The approved commit gets its hallmark, a git note | the assayer |
| Dispatch Dock | In a project that ships on your machine, merges the item into its base there (ADR 0083). Otherwise rebases onto the latest base, then the ship command opens the PR with a What, Why, How, Testing, How to revert and Risk description (ADR 0057, 0063) (or `update` updates an adopted one), posts the review as a PR comment, and the item closes | the shipper |
| Delivery Office | Watches each PR until it merges. A conflict or new review comments send it back to development, where a headless dev run rebases it or addresses them and sends it to review; a rebase that leaves the approved change as it was keeps its approval, with no review. With the merger on, it merges each ready PR itself, one at a time, in dependency order, and brings each PR up to date only at its turn. Once the PR merges or closes, the item's worktree is removed; its branch and journal stay, or with `sweep_branches` the branch moves to `refs/hallmark/items/<id>`. For 30 days after a merge, the base is watched for a revert of the PR (not one merged with GitHub's "Rebase and merge", whose commits can't be matched, ADR 0061): one is recorded on the item, lands in your inbox, counts in `hall stats` and sends the item back to the librarian as a miss | the delivery and delivery-watch workers, the merger, the CI watch, the sweeper, the reverts worker |

## An item's states

```mermaid
stateDiagram-v2
    direction LR
    [*] --> development: hall new / adopt
    [*] --> backlog: hall new --backlog
    backlog --> development: hall start, or the daemon on autopilot
    backlog --> dropped: hall drop --reason
    development --> checks: agent - hall propose-ready, nothing to confirm
    development --> awaiting_you: agent - hall propose-ready --ask
    awaiting_you --> development: not yet (hall pull-back)
    development --> checks: hall ready
    awaiting_you --> checks: hall ready
    state "review loop (runs on its own)" as loop {
        checks --> review: checks pass
        checks --> fixing: checks fail
        review --> fixing: changes requested
        fixing --> checks: fix committed
    }
    review --> escalated: 3rd rejection
    escalated --> fixing: hall retry
    review --> hallmarked: approved
    hallmarked --> closed: rebase onto the base, ship command opens the PR
    hallmarked --> development: rebase conflicts
    closed --> development: delivery - conflicts, new PR comments or red CI
    development --> closed: delivery - CI passed on a re-run
    loop --> development: hall pull-back
    escalated --> development: hall pull-back
    development --> dropped: hall drop --reason
    closed --> development: hall adopt (its PR is still open)
    closed --> [*]
    dropped --> [*]
```

Once an item is merged, on GitHub or on this machine, you can try it and record
that you accept it with `hall accept`, or with the Accept button on its page in
`hall web`. It adds no state, and nothing waits for it
([ADR 0084](decisions/0084-the-builder-autopilot-and-acceptance.md)).

Any live item can be dropped with a reason. Closing ends an item's life: later
PR feedback starts a new item. The exception is a PR that needs a rebase or a
conflict fix while it is still open: `hall adopt` brings its item back to
development, and after review the shipper updates the same PR
([ADR 0029](decisions/0029-adopt-open-prs.md)).

An item sent back with a rebase request waits for it: `hall ready` refuses
while its branch isn't on its base, so review never sees a commit that
conflicts, and the request stays until the Delivery office (or you) rebases
it ([ADR 0043](decisions/0043-ready-waits-for-a-pending-rebase.md)).

A rebase keeps the approval it earned
([ADR 0049](decisions/0049-a-rebase-keeps-its-approval.md)). When the commit
in review is a rebase of the hallmarked one, the review step compares the
approved change with the rebased one. If they are the same change, the gates
that just passed are enough: the approval is carried and no review runs. If
resolving conflicts changed a little of it, the reviewer reads only that
difference and checks that both sides survived. A larger change gets a full
review.

A CI run GitHub cancelled because a newer run of the same workflow replaced it
doesn't count as red. An item sent back to fix its PR's red CI goes back to
the PR, unchanged, if
the checks pass on a re-run (a flaky test, a runner outage). The Delivery
office reads the checks again before its fix run, and the CI watch keeps
reading them while the item waits for you, so a green re-run clears the
inbox entry without a `hall retry`. The fix run, when one is needed, gets the
checks that fail now and the failed job's own log
([ADR 0047](decisions/0047-a-ci-fix-clears-when-ci-goes-green.md)).

State is never stored directly. It is folded from the journal's events
([ADR 0008](decisions/0008-state-derived-from-journal.md)), so the journal is
the single source of truth.

## One item's life

From the replay in the design page:

1. **09:12** You type `/hallmark Retry failed webhook deliveries`. Claude runs
   `hall new`, which creates H-0042 with its own branch and worktree.
2. **09:14–09:50** You and the agent iterate. Hooks record each prompt, turn
   and commit.
3. **09:51** The agent thinks it's done, but the retry cap is a judgement
   call, so it runs `hall propose-ready --ask`. You say "not yet: cap it at 6
   attempts". (With nothing to confirm, `propose-ready` sends it straight to
   review.)
4. **10:04** You say ready. `hall ready` freezes the commit and queues it.
5. **10:09** The checks fail, so no review tokens are spent. The fixer adds
   tests. It runs only the tests related to its fix; the checks then run
   every gate in full again.
6. **10:24** The principal engineer finds a blocker and a major. The fixer
   addresses both.
7. **10:46** The review approves, and the commit gets its hallmark.
8. **10:47** The shipper opens PR #191 and the item closes. The whole record
   stays in the journal. The librarian distils what the review taught and
   prints H-0042's Gazette: a newspaper page about it for people, with what
   changed and why, each round's verdict, what was caught and fixed in plain
   words, the mockups the agent attached (`hall attach`) and, when it helps,
   a diagram. `hall gazette H-0042 --open`, <kbd>n</kbd> in the terminal app
   or the item's Gazette tab in the web app opens it
   ([ADR 0053](decisions/0053-the-gazette.md)).
9. **11:30** PR #191 merges: you merge it, or, with `[merge] mode = "auto"`,
   the merger does once its CI is green and nothing ahead of it in the queue
   is ready ([ADR 0048](decisions/0048-the-merger.md)). The Delivery office
   records it, and the sweeper removes H-0042's worktree. The branch stays
   ([ADR 0040](decisions/0040-sweep-finished-worktrees.md)), or, with
   `sweep_branches = true`, moves to `refs/hallmark/items/H-0042`
   ([ADR 0091](decisions/0091-the-sweeper-moves-finished-branches.md)).
   The Gazette is reprinted to say it merged, with no model run. With
   `[library] commit = true`, the librarian then starts a records item,
   `Records: Gazette for H-0042; 1 learning`, which carries the page and
   the accepted learnings to the base through review like any other item
   ([ADR 0066](decisions/0066-records-in-the-repo.md)).

Steps 5–9 are the daemon's work. Each model run in them (the review, a fix)
is a headless `claude -p` run, and it streams into the item's `runs/`
directory as it goes: one file per run, with what the agent read, ran and
said, ended by a line saying how the run ended
([ADR 0041](decisions/0041-watch-runs-live.md)). Each run is confined: it
reads no credentials, and its commands run in Claude Code's sandbox, writing
only its worktree and reaching only the hosts the repo allows
([ADR 0053](decisions/0053-sandbox-every-headless-run.md)).

What the agents said to each other along the way reads as threads, like
questions on a developer Q&A site. Each finding is a question from the
reviewer, with the verifier's check, the fixer's fix or dispute, and the
reviewer's ruling in the next round, ending in an accepted answer or a
withdrawal. The request with the Front Desk's plan, a finding the verifier
refuted, and an agent's question to you with your answer are threads too.
They are folded from the journal, so nothing new is recorded:
`hall threads` lists them, `hall threads H-0042/F1` shows one whole, and the
web app has a Threads page and a Threads tab on each item
([ADR 0070](decisions/0070-threads.md)).

The checks are a script, and a gate that passed on a tree isn't run again
on the same tree: its result comes from the checks cache, marked `cached`,
with the original run's log. Gates run in order, so every gate before one
that has to run runs too, and only the gates after it are served. Only passes are served, so a failing gate runs
again on every retry. `gates_no_cache` lists gates that must always run, such
as network tests ([configuration](configuration.md#cached-gate-results)).

## The merge queue

The merger is the Delivery office's last step, off until you set
`[merge] mode = "auto"` ([ADR 0048](decisions/0048-the-merger.md)). It looks
at the open shipped PRs on each base, oldest first, and merges the first one
that is ready:

- its head is the commit Hallmark shipped, with its hallmark;
- GitHub says it is mergeable;
- CI passed at that head, unless `[merge] require_ci = false`;
- nobody asked for changes on it;
- nothing it depends on is still open: the PR it is stacked on, and any PR
  its description or commits name with `Depends on #N`, `Blocked by #N` or
  `After #N` (an issue named this way counts once it is closed);
- it touches no `[merge] lit` path, and it has the approvals from people
  its tier asks for (`[merge] one_approval`, `two_approvals`, or the
  reviewer's `needs_person` unless `[merge] needs_person = "note"`; your
  `hall retry` counts as one, [ADR 0063](decisions/0063-risk-tiers.md),
  [ADR 0072](decisions/0072-the-reviewers-request-can-be-a-note.md));
- it is up to date: it contains its base, or the commits it lacks touch none
  of its files. A release commit that only bumps the version doesn't send
  every PR back. With `[merge] update = "conflicts"`, GitHub calling it
  mergeable is enough, and only a real conflict sends it back
  ([ADR 0051](decisions/0051-merge-clean-prs-and-stop-the-line.md));
- its base is not red: no check failed on the base's tip.

A PR that is behind on its own files, or that conflicts, is brought up to
date only at its turn ([ADR 0050](decisions/0050-the-queue-updates-prs-at-their-turn.md)):
once every earlier PR that touches the same files has merged. Then the merger
reopens it with a rebase request, and the Delivery office rebases it, runs
the gates and updates the PR. Rebasing it sooner would be wasted, because
each merge ahead of it would put it behind again. So each PR is rebased once,
onto a base that already has everything it overlaps with:

- walking the queue in order, every PR still on its way to a merge claims its
  files, including one that waits for another PR that claims;
- every item already reopened and being brought back claims its files
  against the PRs newer than it. An older PR on those files still merges
  first: the reopened one has to be rebased onto it anyway;
- a PR that touches a claimed file waits for the PR that claims it
  (`waits_for`, "first waits for #64 (docs/DESIGN.md)");
- a conflicting PR is brought up to date at its turn even when its CI hasn't
  reported, because GitHub runs no pull request CI on a conflicting PR;
- PRs that share no files move in parallel lanes: several can be rebased at
  once, and a fresh one merges while others are brought up to date;
- a PR waiting on a person (held, lit, changes requested, red CI) claims
  nothing, and neither does one that waits for it, so the PRs behind them go
  first. A PR whose CI never reports claims nothing once the CI watch gives
  up on it, after 24 hours.

When GitHub requires an asynchronous merge for a stack, the merger requests
it at the shipped head. `hall queue` shows `merging` until GitHub confirms
the merge. A restart resumes the wait and other merges on that base wait
too. If GitHub refuses the request, reports failure, or hasn't confirmed
the merge after ten minutes, check the item's merge log and use
`hall retry` to try again.

When GitHub reports a conflict on a held PR, the delivery watch adds it
to the hold shown in `hall queue`, `hall status <id>` and the inbox.
An unknown result leaves the notice unchanged. It clears when GitHub says
the PR merges cleanly. The hold stays in place. After `hall retry` releases
it, the merger rebases a still-conflicting PR at its turn.

With the merger on, the watch no longer reopens a PR GitHub calls
conflicting: the queue does, at its turn. After a merge, nothing else on that
base merges until the merge is recorded, so each PR is judged against the
base as it really is. `hall queue` shows the plan: the order, what each PR
waits for, and the items on their way back (`updating`). In the terminal app,
<kbd>m</kbd> shows the plan of the merger's last pass, and when it was made;
the key is there only while the merger is on.

The merger also stops the line. When a check fails on a base's tip, nothing
merges into that base and nothing is rebased onto it until it is green
again, and your office shows `base_red` with the checks that failed. A merge
also waits while the base's tip is still running its checks. That is what
makes `update = "conflicts"` safe enough: each merge's CI finishes before the
next lands, so a combination that breaks the base is caught with nothing on
top of it. A PR that fixes a red base is merged by hand.

A script decides each step, never a model. That is what lets this loop run
with nobody watching: its check is cheap, runs often and is hard to game.
Paths where a wrong merge is expensive stay with you: a PR that touches a
`[merge] lit` path waits in your inbox, and `hall retry` lets the merger
merge it. Paths under `one_approval` or `two_approvals` need that many
people to approve the PR on GitHub (your `hall retry` counts as one), and
the reviewer can ask for a person on any change (with `[merge] needs_person
= "note"` that request is written on the PR, not waited for); the change sets the tier,
never its author, and the tier is the PR's `## Risk`. You are asked only
once nothing ahead of it claims its files, so the head you approve is one
that can merge.

## Planning a request

Before an item exists, the Front Desk plans the request like a team would
([ADR 0068](decisions/0068-planning-like-a-team.md)). Two short read-only
runs do it, on Sonnet, or on Haiku when no other item is open:

1. **The Product Manager** writes the story: a title, the acceptance
   criteria (what done means, as statements a reviewer can check) and a
   priority. The criteria are kept on the item.
2. **The Lead** looks at the board, every open item with its request, state
   and what it changed so far, and decides how to build it:
   - `new`: a new item, split into parallel parts when it can (below);
   - `merge`: the request is added to an open item's scope (`scope_added`),
     so one review and one PR cover both. Only an item still in development
     or awaiting you can take it, only while its diff plus the request stays
     under `[intake] max_item_lines`, and never mixing `security_review`
     paths with others;
   - `follow_up`: a new item that says which open item it builds on;
   - `duplicate`: an item already covers it, and nothing is created.

Both read the base's latest commit, never the branch or the uncommitted work
in your main checkout: when that checkout isn't exactly the base, they read
a copy Hallmark keeps beside it (`<repo>-assay-base`). If the copy can't be
made they read the main checkout as it is, and the plan says so. It also says
so when they read an older commit because another planning run was still
reading that copy, or when your checkout changed while it served as the base.

Hallmark checks the Lead's decision, not the model: one that breaks a rule
becomes a new item, with the reason. So does any failure: planning never
blocks `hall new`. `--no-merge` asks for a new item, and so do `--issue`,
`--branch` and `--title`; `--no-split` skips the Front Desk. Everything that
reads what an item is for (the review and its test audit, the fixer, the PR
description, the librarian) reads its request with the scope added to it and
its acceptance criteria. The criteria also reach the developer's session
context, and `hall propose-ready` refuses an item with criteria until
`--tested` says how each is met; the PR description lists them as a checklist
under `## Why`.

`hall plan` plans several requests at once. The Product Manager writes a
story for each, and the Lead sees them all together: it can group stories
that belong in one item, order what waits for something else, and use the
same four decisions against the open items. The result is a plan, `P-0001`,
that you can read with `hall plan P-1`. Without being asked, both roles
weigh what the work costs: the fewest items a review can hold well, simple
code that reuses what is there, and a criterion that bounds the CPU, memory
or model usage of anything that runs often or handles a lot. It creates nothing yet.

Work too large for one review (over `[intake] max_item_lines`) is cut into
slices: smaller items built in order, each on the one before, and each
leaving something that works. Together they cover everything you asked for.

When a request can't be turned into criteria without a decision of yours, the
Product Manager doesn't guess. It holds the story with a question, usually
with a few options and the one it recommends. The question is in your inbox,
and `hall plan P-1` shows it. Answer with an
option, `hall answer Q-3 b`, or in your own words. The rest of
the plan can go ahead meanwhile; only the story, and what waits for it, is
held. Once you have answered every question of the plan, the daemon plans
those stories again with your answers.

`hall plan apply P-1` turns it into items, all in the backlog and in the
plan's order, without a model. Each knows what it waits for. A story that
belongs in open work is added to that item, if it can still take it, and one
that is already covered creates nothing. The reply says what became of each
decision. If it is interrupted, run it again: nothing is made twice.

## The backlog

Work you want but won't start now goes to the backlog: `hall new "<request>"
--backlog` (on autopilot the daemon starts it by itself, see below). The item
is planned like any other and keeps its criteria, priority, estimate and what
it waits for, but it has no branch yet, so nothing goes stale while it waits.

- `hall start H-0042` starts one, and `hall next --start` the next one that
  can start: `now` before `next` before `later`, then the oldest.
  `hall plan prioritize H-0042 now` moves it, and no plan moves it back.
- Hallmark decides by itself whether the new branch stacks. If the item waits
  for another whose PR is still open, it starts on that PR's branch, and its
  own PR targets it. If that work merged meanwhile, or there was none, it
  starts from the latest base. The reply says which, and why. This is a rule
  in code: it uses no model.
- When one thing it waits for has merged and another's PR is still open, it
  stacks only on a branch that already has the merged work. A stacked PR merged
  into the branch below it counts once that one has merged too.
- Once the PR a stacked item is on merges, the item goes on the configured
  base, and a rebase replays only its own commits.
- An item that waits for one not finished can't start.
- At most three items are in progress at once (`[plan] wip`), so work gets
  finished before more is opened. `--force` passes the limit once.
- On autopilot, the daemon starts the next item by itself, in the same order
  and within the same limit. Every new project is on autopilot, made or added.
  One added before that was the default stays on `assisted`, where nothing
  starts by itself. `hall config set autopilot assisted` (or `manual`,
  `autopilot`) changes it, with no restart. Where the Builder is off, a
  started item waits for a session. An item whose branch is already there is
  held for you, with how to clear it, and the next one starts. After any other
  failure the daemon tries the next item, three at most. If one starts, the
  failed ones are held with the reason. If none does, as with a broken
  worktree command, nothing is held: the daemon logs it and tries again a
  minute later, beginning with the items behind the ones that failed, and
  comes back to those after.

`hall status` and the Kanban view in `hall web` show the backlog. Opening an
item there shows its story: the request, the acceptance criteria, the
estimate and what it waits for (each with its state), with buttons to start it
and set its priority.

## Parallel parts

When a request splits into independent parts, the Front Desk makes a parent
item and one child item per part, each with its own worktree. Your Claude session orchestrates them: one subagent per part, in
parallel. `hall merge` folds each finished part into the parent's branch, and
the principal engineer reviews the parent once, as a whole
([ADR 0024](decisions/0024-parallel-parts-and-follow-ups.md)).

## How Claude knows to use Hallmark

You don't need to mention Hallmark. Four things work together, from the most
explicit to the one that can't be skipped:

1. **`/hallmark <request>`**, a slash command from the plugin's skill, always
   starts a new item.
2. **A `SessionStart` hook** tells Claude whether this worktree belongs to an
   item, what state it's in, and how to start one. `hall init` adds the same
   rule to CLAUDE.md or AGENTS.md.
3. **The `hallmark` skill's description** covers starting work, picking up
   issues and asking about status, so "pick up #212" or "what's in review?"
   loads it.
4. **The edit gate**, a `PreToolUse` hook, denies the first file edit or
   commit outside an item's worktree. The denial says exactly what to run, so
   Claude creates the item and carries on. `[capture] mode` sets it to `gate`,
   `ask` or `off`.

## Extensions

A repo can turn on skills by other authors for Hallmark's roles: Matt
Pocock's skills, for one, with `hall extensions enable mattpocock`
([ADR 0038](decisions/0038-extensions.md)). Each role gets the skills that
fit its job:

- **The Front Desk** (planner) reads `to-tickets` while it plans, so it sees
  the request as tickets with blocking edges; any edge between parallel parts
  keeps it one item. When `hall plan` slices a large story, the same skill
  guides the cut, and each slice comes after the one before.
- **Development sessions** (developer) are told which skills are on and when
  each applies (`tdd`, `diagnosing-bugs`, `codebase-design`), and read one
  with `hall extensions show` when the work calls for it.
- **The reviewer** applies `code-review`'s two axes, spec and standards, and
  its smell baseline, and still answers with a verdict.
- **The fixer** fixes test-first with `tdd`, and builds a feedback loop with
  `diagnosing-bugs` when a cause isn't plain.

The headless roles read a skill in full in their prompt, so each loads only
when the run calls for it. The reviewer reads `code-review` and the Front
Desk `to-tickets` on every run: they are their method. The fixer gets
`diagnosing-bugs` only when a gate failed, and `tdd` only when an open
finding is under the `correctness` or `evidence` lens; a round with neither
gets no Extensions section at all.

The text is the author's, unchanged and credited; Hallmark's instructions
and your repo's rules win where they disagree. `hall extensions` lists every
extension with its author, source and license.

## When Hallmark needs you

Only escalations land in Your Office as inbox entries: a question from an
agent, an escalation after repeated rejections (its entry carries the
reviewer's diagnosis: on the last round before escalating, the reviewer is
asked whether the approach is wrong and what it would do instead,
[ADR 0060](decisions/0060-the-last-round-asks-for-a-diagnosis.md)), "looks done?", a budget hold
(800k tokens an item by default), checks that failed three times in a row,
a merge the merger couldn't do (`merge_failed`), a ready PR that touches a
`[merge] lit` path or one that waits for people's approvals by risk tier
(`lit`; `hall retry` counts as one approval, and the merger lifts the wait
when the rest arrive on GitHub, ADR 0063), CI that still fails after the Delivery office's
two fixes, CI that never started (one `ci_down` entry), or a base whose own
CI failed, which stops its merge queue (`base_red`), or a loop paused by
a provider limit with no remaining fallback (`paused`; `hall daemon resume` retries at
once), or a daemon that stopped without being told to (`daemon_stopped`;
its `daemon.log` usually holds the reason, though a killed process writes nothing, [ADR 0073](decisions/0073-the-daemon-survives-a-file-handle-burst.md)), or a merged PR that was reverted on its base (`reverted`: the loop
missed something, and the entry asks which layer should have caught it;
dismiss it or start the follow-up,
[ADR 0061](decisions/0061-a-revert-is-a-signal.md)), or a plan's answered
stories that the daemon failed twice to plan again (`replan_failed`;
`hall plan again P-1` tries once more,
[ADR 0068](decisions/0068-planning-like-a-team.md)). Hallmark tells you in Claude Code (a hook and
the status line), in the terminal app and the web app (`hall web`), with a desktop notification, and on
your phone through [ntfy](https://ntfy.sh), Telegram or Slack, plus an
optional morning digest.

`hall status <id>` says what an item is doing now and what you can do. While
the reviewer, the fixer, the Builder or the Delivery office's dev run is working, it shows
the run's last step and offers `hall trace <id> --follow` to watch the agent
work, live. When an item is held because its runs failed, it offers the
`claude --resume` command that opens the failed run in Claude Code, once the
run has ended. `hall export` keeps every run's steps in the item's record.

Stuck items, Claude Code sessions waiting for permission, CI on merged PRs and
proposed learnings are notices: `hall inbox --notices` lists them, and they are
never notified.

When you retry, continue or pull back an item with a reason, or send it to
review with a note, the next agent on that item gets your words in its prompt,
once: the reviewer, the fixer, the Builder, a Delivery office run, or your
development session ([ADR 0044](decisions/0044-your-reasons-reach-the-next-agent.md)).

When an agent asks a question, its session ID is saved. When you answer
(`hall answer`, the terminal app, the web app, or just telling Claude), the daemon resumes
Claude Code and Antigravity sessions with your answer. Gemini CLI and OpenCode start a new run
with the request and answer only if the item still has a separate worktree in this repository
on its recorded branch. If that check fails or there's no item, the inbox shows the answer
for you to pass to your session. Codex always uses this manual handoff.

A fixer that is stuck on one finding still submits the ones it fixed or
disputes; the rest stay open for the next round.

### When an engine runs out of credits or fails

Hall tries the role's fallbacks and then the repository's fallbacks in order.
It does the same when a model is unavailable, an engine's CLI can't start, its
output can't be read, or a harness, sandbox, or permission error occurs. The
failing engine is placed on bounded per-engine backoff and skipped without
spawning its CLI until its cooldown expires or `hall` upgrades. While a role has
no other engine, only its work in that repository waits; a plan limit pauses the
model workers everywhere. When an
unattended Builder, fixer or Delivery run fails over, the next engine goes on
from the commits and uncommitted edits it finds, and is told which files those
are. Hall undoes none of them: a person may have written to the same worktree.
Once the run's claim on the item is over, no other engine starts.
A successful switch is informational and records zero item run failures. The
item continues without a hold, a pause or an inbox task. Recoverable
infra/engine holds auto-release with bounded backoff (up to 3 times) when the
cooldown elapses, a fallback engine becomes available, or the daemon restarts
on a newer `hall` version; human-decision holds (escalations, budget caps,
semantic conflicts, `lit` approvals, human worktree edits, and a writer that
ran and reported it can't finish) never
auto-release. In fixer, Builder, and Delivery, a missing worktree directory
whose branch still exists in Git is recreated automatically; if the branch is
gone, the item is held and no new branch is created. In Delivery (`rebase`,
`feedback`, `ci_fix`), what an interrupted run left is archived as a diff in the
item journal, and the next run finishes it, a half-done rebase included. A
file that changed after the run ended is a person's and holds the item. The web Activity feed and desktop notifications show switches,
recovery and exhaustion. A role returns to its preferred engine on the first
successful run after its reset.
