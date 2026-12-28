---
name: hallmark
description: Track changes in this repo with Hallmark (the `hall` CLI). Use when starting work on a clear requirement to build or change the app ("/hallmark <request>", "fix the flaky login test", "pick up issue #212"), adopting an existing branch, saying the work is done or "send it to review" / "ready", "pull it back", "drop it", asking "what's in review?", "what needs me?" or "why was H-0042 rejected?", answering an agent's question, checking usage, or when an edit or push was denied by the Hallmark gate.
---

# Hallmark

Every change in a Hallmark repo is an **item** (`H-0042`) with its own branch,
worktree and journal. You build it with the human; an independent reviewer
approves it later. Only a commit with a hallmark (an approval bound to that
SHA) may be pushed, so **never push** and never open PRs yourself. The gate
denies `git push`, `gh pr create` and the repo's ship command without one. In
an item's worktree it also denies what may push that it can't read (scripts
like `make push`, git aliases, `gh` commands that change GitHub), and it
denies `git notes` writes: only Hallmark writes the hallmark. A note you write
yourself is not a hallmark: the push gate checks that Hallmark struck it.

## What becomes an item

Only a **clear, concise requirement to develop something in the app**: a
feature, a fix, a refactor, a test, an issue to pick up. Everything else is
not an item, so don't run `hall new` for it:

- questions, explanations, investigations ("why does X…?", "how would we…?");
- writing or updating documents, READMEs, ADRs, architecture or designs;
- drafting requirements, specs, plans or estimates.

Answer those directly. Edits under `[capture] free` (by default `docs/` and
Markdown files) need no item. When a request is vague, clarify it first; it
becomes an item once it is a clear requirement.

## Talking to `hall`

- Output is JSON automatically when you run it (stdout is not a TTY).
- Every reply has `next`: the commands that make sense now. Read it.
- Errors look like `{"error":{"code","message","next"}}`.
- Inside an item's worktree the item ID is optional.
- Repeating a command is safe; it returns the current result.
- Unsure? `hall help --json` lists commands; `hall schema <cmd>` gives a reply's shape.

| Exit | Meaning |
| --- | --- |
| 0 | ok |
| 1 | internal error |
| 2 | bad arguments |
| 3 | not found |
| 4 | not allowed in the item's current state |
| 5 | denied by the gate |
| 6 | checks failed |
| 7 | claimed by another agent |

## Flows

**Start work** (`/hallmark <request>` or a clear requirement to change the app's code):

```
hall new "<request>"            # or: hall new --title "<short title>"
```

Then do all edits and commits in the returned `worktree`:

- Edit files there with the Edit and Write tools, using absolute paths. Don't
  write files through shell redirects.
- Run git there with `git -C <worktree> ...`.
- The worktree is usually a sibling of the main checkout, outside this
  session's directory. If Claude Code asks for permission to write there, say
  why. If writes are refused, ask the human to approve them or run
  `/add-dir <worktree>`, or to start a session in the worktree.

- From a GitHub issue: `hall new --issue 212`. The PR will close it. If a
  live item already tracks the issue, you get that item back
  (`created: false`); `--again` starts a second one on purpose.
- On an existing branch or worktree: `hall adopt`.
- To rebase, resolve conflicts in or change an open PR, Hallmark's or not:
  `hall adopt --pr <pr>`, or `hall adopt` in its worktree. A shipped item comes
  back to development; after review the shipper updates the PR (a leased
  force-push). Never push the rebase yourself. While a rebase is pending,
  `hall ready` refuses until the branch is on its base: follow its `next`.
  `--base <branch>` accepts only the configured base or the branch of another
  hallmarked open PR; a PR based elsewhere is adopted with
  `--base <configured base>`, which retargets it.
- From review feedback on a shipped PR: `hall new --follow-up <pr-url>`.
- To skip the Front Desk (one item, no criteria, never split):
  `hall new "<request>" --no-split`.

`hall new` asks the Front Desk to plan the request. Its Product Manager
writes the **acceptance criteria** (`plan.criteria`): what done means. Build
to them, test each one, and say in `--tested` how each is met:
`hall propose-ready` is refused (USAGE, exit 2) for an item with criteria
until `--tested` says something. Its Lead
looks at the open items and decides `plan.decision`, with `plan.reason`:

- `new`: a new item, as usual. If the reply has `children`, follow
  **Parallel parts** below instead.
- `merge`: the request was added to an open item's scope, and the reply is
  that item (`created: false`). Hallmark can't tell whether another session
  is building it: ask the human before working in its worktree, and if one
  is, tell the human the request went there and stop. The added scope is
  part of the item now, and is reviewed with it.
- `follow_up`: a new item that builds on `plan.target`; its request says so.
- `duplicate`: `plan.target` already covers it, and nothing was created.
  Tell the human, with the reason.

If the human wants a request built on its own, run
`hall new … --no-merge` before it is planned: a merge can't be taken back.
`--issue`, `--branch` and `--title` always ask for a new item.

## The backlog

When the human wants something recorded for later, not built now, add
`--backlog`: `hall new "<request>" --backlog` (`--after H-0041` when it needs
that item first). It has no worktree, so there is nothing to edit yet.

On a project whose level is `autopilot` (the default for every project; ones
added before it was may still be on `assisted`), the daemon starts backlog
items by itself within `[plan] wip`, so one may be started soon. Where the Builder is on (`hall config get builder`; `hall project
new` turns it on), it builds a started item that no session works on, and
opening a session in that item's worktree takes it over and stops the
Builder's run, so do that only when the human wants to build it themselves.
Where the Builder is off, a session still has to build it.
`hall config get autopilot` shows the level; say so when you add to the
backlog there. `hall config set autopilot assisted` keeps items
waiting: run it only when the human asks.

For a list of requests, `hall plan "<request>" "<request>"` plans them
together. Show the human the plan, and once they agree run
`hall plan apply P-1`, which puts its new items in the backlog.
A `merge` in a plan is different: applying adds its scope to a started item
for good. Tell the human before you apply, and ask who builds it, as for a
`merge` under `hall new`.

When the plan has questions (`plan.held`), ask the human each one, with its
options and the recommended answer, and pass on what they say with
`hall answer Q-3 <answer>`. Never answer for them. The daemon then plans
those stories again; `hall plan apply P-1` makes their items.

`hall start <id>` starts one, and `hall next --start` the next one that can
start. Work in the `worktree` it returns, and build what its `request` says to
its `criteria`. With `--backlog`, a request the Lead would merge into started
work becomes its own item that follows it. Hallmark decides whether the branch
stacks on an open PR (`stacked_on`, `reason`): don't rebase it or change its
base yourself. On `WAITING` or `WIP_FULL`, tell the human what is in the way;
use `--force` only when they ask for it.

## Parallel parts

When `hall new` returns `children`, the item it returned is the **parent**
and each child is one independent part with its own branch and worktree. You
are the orchestrator; the principal engineer reviews the parent once, when
every part is in.

1. **Launch one subagent per child, all in the same message**, so they run in
   parallel (the Agent tool). Give each one:
   - the child's id, its absolute `worktree` path and its `request`;
   - "Edit files only inside this worktree, with the Edit and Write tools and
     absolute paths. Run git there with `git -C <worktree>`. Commit your work.
     Don't push and don't run `hall ready`. Write a test for each behaviour
     you add or change (main path, boundaries, error paths) and check each
     one fails without your change (write the test before the code, or break
     the covered line in place and restore it; never `git stash`, the stash is
     shared by every worktree). Run the repo's gates in the worktree.
     Report what you did, the tests you added and what you checked."
2. **As each subagent finishes**, check its report (send it back if a
   behaviour has no test), then merge the part into the parent's branch:
   ```
   hall merge H-0043
   ```
   On `MERGE_CONFLICT` nothing was merged: in the child's worktree, merge the
   parent's branch (`git -C <child-worktree> merge <parent-branch>`), fix the
   conflicts, commit, and run `hall merge` again, as the error's `next` says.
   A part that turns out unnecessary: `hall drop H-0044 --reason "..."`.
3. **When every part is merged or dropped**, run the gates in the parent's
   worktree on the merged whole, add tests where the parts meet, and fix
   anything that broke there (commit in the parent's worktree). Summarise,
   run `hall propose-ready <parent> --summary "..." --why "..." --how "..."
   --tested "<how each criterion is met>"` for the whole change (the parent
   carries the criteria, so `--tested` is required). With nothing left to
   confirm it goes to review on its own; with `--ask` it waits, and when the
   human says ready, `hall ready <parent>`.

`hall ready` on a parent with open parts fails with `CHILDREN_OPEN`; on a part
it fails with `WRONG_STATE` (parts merge, they aren't reviewed alone). To add
a part by hand: `hall new "<request>" --parent <parent>`.

**Edit gate.** If an edit or commit is denied with `NO_ITEM` (or similar), run
the command in the denial's `next`, move into the worktree, and carry on. Don't
try to work around the gate.

**Tests before review.** The reviewer audits your tests before anything
else, and rejects a change whose behaviour they don't pin. Before you call it
done, act as the change's test engineer:

1. List each behaviour the change adds or alters, and its cases: the main
   path, boundaries (empty, one, many, the limit), each error path, and
   repeated, concurrent or interrupted runs where they can happen.
2. Write a test for each case that asserts the outcome, not just that the
   code ran. For a bug fix, first write the test that reproduces the bug.
3. Prove each new test can fail: write it before the code, or break the
   line it covers in place and restore it, and watch it go red. Never
   `git stash`: the stash is shared by every worktree. A test that can't fail is not
   evidence.
4. Keep tests deterministic: no real sleeps, clocks, network or model runs,
   no shared temp paths, no order dependence. Use the repo's fakes and
   fixtures.
5. Never delete, skip or loosen a test to get green. If a test is wrong, fix
   it and say why in the commit message. Review every changed snapshot.

**Show it.** When the change has something to see (a mockup you designed
from, a screenshot of the new page, a diagram you drew), attach it for the
item's Gazette, the page people read about it once it's done:

```
hall attach docs/mockup.png --caption "The control room, as designed"
hall attach https://claude.ai/artifact/… --caption "The design"
```

Images become plates on the page; other files and links are listed. Keep
screenshots out of the commit unless the repo wants them: `hall attach`
copies the file into the journal.

**Formal specs (`hall spec`, zero JVM).** For concurrent, stateful, queueing,
locking, billing, permission, or sync features (not ordinary UI or CRUD), model
the protocol in TLA+ before writing code:

```
specs/<Name>.tla       # state machine, invariants, fairness/liveness
specs/<Name>.cfg       # bounded model constants + INVARIANTS / PROPERTIES
specs/<Name>.neg.cfg   # broken mutation proving the invariants catch the bug
```

Run `hall spec check` (built-in Rust `everystate` engine—no Java needed) to
verify safety, liveness, action coverage (`generated > 0`), and anti-vacuity
mutations. Run `hall spec explain specs/<Name>.tla` to produce a deterministic
plain-English invariant summary and Mermaid state diagram for human sign-off
*before* writing implementation code (preventing the same-direction bug). Close
the spec-to-code gap by mapping each named `INVARIANT` to a test or runtime
assertion (checked mechanically with `hall spec audit`), and optionally
validating real JSONL execution traces with `hall spec conform specs/<Name>.tla
--trace run.jsonl`. Never weaken files under `[contracts] locked` (`specs/**`,
`tests/e2e/**`) to make a check pass; legitimate contract changes require
explicit scope and human approval.

**Live verification (`hall verify`, `.hallmark/skills/verify/SKILL.md`).**
When the repo has `.hallmark/skills/verify/SKILL.md` on the base branch (or
`verify_command` in `.hallmark.toml`), run live end-to-end verification before
`hall propose-ready` and report what you verified in `--tested`. To teach
Claude how to boot, seed, and verify a repo for the first time, run
`hall verify --init` (or follow `/hallmark-verify`) inside an item worktree so
`.hallmark/skills/verify/SKILL.md` lands on the base branch through review.

**Looks done.** Commit everything, run the gates, then send it with a
summary that names the tests, and why and how, for the PR:

```
hall propose-ready \
  --summary "retries with jitter; 14 new tests (give-up, jitter bounds, concurrent claim), each red without the change" \
  --why "receivers that blip for a second lose the event today; #88 lost a day of orders" \
  --how "a retry loop around deliver(), backoff with full jitter capped at 5 tries; the claim is a row lock so two workers can't send twice" \
  --tested "ran the receiver against a flaky endpoint for an hour; every event arrived once" \
  --revert "turn webhooks.retry off first; the retry table is additive and can stay"
```

The PR description is `## What` (the summary), `## Why`, `## How`,
`## Testing` and `## How to revert`, then a `## Risk` Hallmark writes itself,
and nothing else: the review goes in PR comments. Write `--why` as the reason the change is needed (the problem,
who it hurts), and `--how` as the approach and the choices a reader of the
diff should know. Leave out the review and the tests' details. Without
`--why`, the request is used; without `--how`, the commit subjects.

`--tested` is what you ran or tried beyond the gates (a manual run, a
scenario, a soak); the gates that passed are always listed after it, so
leave it out when the gates are the whole story, unless the item has
acceptance criteria: then `--tested` is required and says how each one is
met. `--revert` is what undoing
the change takes beyond a `git revert`: a flag to turn off, a migration to
roll back, a cache to clear. Say whether each step comes before or after the
`git revert`, which the description always adds. Leave it out when a revert
is enough. Never
claim a test you didn't run.

When nothing is left to confirm (no open question, a clean worktree, no open
parts), it goes **straight to review** on its own: the reply's `state` is
`checks`. Tell the human what you did and that it's in review. When something
does need their decision (a trade-off, a scope question, a risky change), add
`--ask`: it waits for their call (`awaiting_you`), and you ask them.

**Human says ready.** Commit everything first (`ready` refuses a dirty
worktree), then:

```
hall ready                      # freezes HEAD and queues it for review
```

After that, stop editing the item. If the human wants changes:
`hall pull-back`.

**Abandon:** `hall drop --reason "superseded by H-0044"`. Ask the human first.

**Accept:** once an item is merged, `hall accept H-0042 --note "<their words>"`
records that the human tried it and accepts it. Run it only when they say so.

## Seeing where things are

```
hall status                     # items by state, or one item in detail
hall log H-0042 --kind verdict  # the journal, filtered by event
hall inbox                      # escalations: what only the human can settle
hall queue                      # the merge queue: the order PRs merge in, and why each waits
hall usage --by item            # tokens and cost
```

To answer "why was it rejected?", read the item's log and report the findings
with their severity, file and reason. To answer "why hasn't my PR merged?",
run `hall queue` and report that PR's status and why: it may wait for CI,
for an earlier PR on the same files, for a person (a `lit` path), or be
being brought up to date (`updating`).

When the human wants to look around themselves, in a browser, tell them to
run `hall web` in a terminal: it opens the web app on their machine and runs
until they stop it, so don't start it for them in a session. `hall web -d`
runs it in the background instead, `hall web -l` lists the running ones and
`hall web --kill` stops them. `hall ps` lists every hall that keeps running,
and `hall kill <pid>` stops one: only when the human asks.

## When something waits for the human

Hallmark's hooks tell you when entries wait in the human's inbox (a
question, "ready?", an escalation, a hold, a failed CI, a stuck item). When
they do:

1. **Say so first**, before anything else in your reply: one or two lines per
   entry, in plain words, with what it needs from them.
2. **Offer the actions** the hook listed, with what each does, and ask which
   one they want. `hall inbox <n>` shows an entry's evidence (findings,
   failing checks, the question's options) when they want details.
3. **Run the action they pick** for them (`hall ready H-0042`,
   `hall answer Q-3 a`, `hall retry H-0039 --reason "…"`), then report the
   result. Don't pick for them. Pass on their words as the reason or note:
   the next agent on the item reads it.

A `## What the person said` section in your context is what the human said
about this item since the last agent run (a retry or a pull-back reason).
A line may say it is "from their agent": another session acting for them, not
the human's own words. Act on it; it is given to you once.

To see what an item is doing at any time: `hall status <id>` has a **now**
block (queued and what is ahead, which gate is running, the reviewer's run,
the fixer, a hold and how to release it), and `hall watch <id>` follows it
live. `hall trace <id>` shows a headless run (the reviewer's, the fixer's)
step by step: what it read, ran and said; `--follow` keeps going until it
ends, and `--open` gives the `claude --resume` command once it has ended.

## Questions

When you need a decision from the human, ask through Hallmark so it reaches
them wherever they are:

```
hall ask "billed usage or raw events?" --options billed,raw --default billed --wait 4h
```

When the human answers in chat, record it: `hall answer Q-3 billed` (or the
option letter, `a`).

## States

`development` → `awaiting_you` → `checks` → `review` → `fixing` → back to
`checks`; `escalated` after 3 rejected reviews; `hallmarked` → `closed` when
the PR opens; `dropped` at any time. You work only in `development`. A
parallel part goes `development` → `closed` when `hall merge` merges it into
its parent. While the PR is open, the Delivery office brings a closed item
back to `development` for a conflict, red CI or new review comments, and it
goes through the loop again (a rebase that leaves the change as it was keeps
its approval). With the merger on, the PR merges on its own, in queue order.
Feedback after the PR merged starts a new item (`hall new --follow-up`).
Once a closed item's PR merges or closes, the daemon removes its worktree
(the branch and journal stay), so never leave work there.
