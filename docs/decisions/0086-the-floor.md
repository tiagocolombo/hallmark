# 0086. The floor: orchestrators, workers and the Exchange

Status: Accepted, 2026-11-28. Supersedes the proposed 0069; amends 0020,
0070. Amended by 0092. Part of the 0.4 plan ([docs/plans/v0.4.md](../plans/v0.4.md), section
1b).

## Context

A factory with many agents needs someone who knows everything going on, and
workers who don't need to. One long conversation that knows everything grows,
drifts, and costs more on every turn. Workers that read everything waste
context and still miss what was decided elsewhere. Agents can only ask a
person (ADR 0020), so they either fill the person's inbox with questions
about facts, or guess. ADR 0069 proposed that agents consult the Lead. This
ADR widens that into a floor.

## Decision

### Orchestrators

The PM (what and why) and the Lead (how, when and who) are the only agents
that see the whole floor, and the only ones the person talks to (ADR 0076).
Their awareness is rebuilt fresh for every run from three sources:

1. **Facts from hall**, never remembered by a model:
   - a **board digest**: counts by state, plus in full only the issues
     that need judgment (the event's issues, and any that are stuck,
     escalated, over budget, or have open questions);
   - the inboxes and the budgets.

   The digest has a token cap (`[floor] digest_tokens`). An orchestrator
   that needs more calls `hall board`.
2. **Core memory** (ADR 0077).
3. **The floor report.** A short document the Lead rewrites at the end of
   each of its runs: what's in flight and why, risks, pending decisions, and
   promises made to the person. Each version is an event,
   `floor_report { version, text }`, so it is append-only, capped, and
   readable on the web app's floor view.

They run when judgment is needed:
- on a request or a desk message;
- on a question addressed to them;
- when an issue is merged, dropped or escalated;
- when a worker is stuck, failing or over budget;
- at a daily stand-up (`[floor] standup`) while work is open.

They write decisions to memory as they go (`hall memory remember`).

**One orchestrator run decides at a time per project:**

- **A floor lease** (ADR 0014, held on the project) serializes their
  decisions. Desk replies take it only while they apply a decision.
- **Coalescing.** Events that arrive while a run is busy are merged into
  one later run, which sees them all.
- **Stale decisions.** A decision carries the journal position of each
  issue it touches (`read_at`). If any has changed since, hall refuses it
  with `STALE_DECISION`, and the run decides again on the new facts, at
  most twice before the decision waits for the person.

**The loop stays in code.** States, transitions, leases, gates, budgets and
the hallmark are hall's (ADR 0008, 0014). Orchestrators act only through
hall commands. If one fails, the deterministic loop keeps going, and only
judgment calls wait.

### Workers

The Architect, the Builder, the reviewer, the verifier, the security pass,
the Fixer and the Librarian each start **clean**, with a **work order** built
by hall:
- the unit of work, its story and criteria;
- the paths involved;
- the memory briefing;
- the answers already given about it.

Nothing carries over between runs except through the journal, the threads
and memory.

- **Abstracts.** Every run ends with one: three to five lines, checked for
  length by hall, on what it did, what it decided and what's left. Recorded
  as `abstract { role, run, text }`. The Lead reads abstracts, never
  transcripts.
- **Assumptions by default.** A worker's question to the person is either
  an assumption, recorded as `assumed { text, criterion }`, which the worker
  states and goes on with, or blocking. Assumptions show on the card and in
  the inbox to confirm or correct, and **the reviewer checks every
  assumption against the criteria**.
- **Blocking questions.** A question with no safe default ends the run
  cleanly, holds the issue with the question as its reason, and releases
  the lease. The answer starts a **fresh run from the work order plus the
  answer**, which works on every engine, whether or not it can resume a
  session (amends ADR 0020).

### The Exchange

`hall ask` becomes a question to anyone on the floor.

- **Asking:** `hall ask --to lead|pm|architect|librarian|person
  "<question>" [--item] [--paths] [--tags]`. Each role has an inbox (`hall
  inbox --role <role>`), and the person's inbox is today's. `hall ask
  --to lead` is what 0069 proposed as `hall consult`, which was never built.
- **Answered in the call.** Memory is searched first, and a good match is
  returned with no model run. Otherwise the addressed role answers in a
  short read-only run, with evidence. A headless run never waits on another
  agent.
- **Passed up the chain.** A worker asks the Lead about code and the
  Architect about design. The Lead passes product questions to the PM, and
  only a question that needs a new decision reaches the person.
- **Reviews stay independent.** Every answer records its `context`:
  - `base`: it came from memory, or from a run on a checkout of the base
    with no work order;
  - `item`: anyone working on an issue was involved.

  Reviews are briefed only on `base` answers whose cited files haven't
  changed, and never on `item` answers (ADR 0021).
- **Logged and bounded.** Recorded as `asked`, `answered { by, source,
  context, evidence }` and `passed`, shown as threads (ADR 0070, kind
  `exchange`), and booked to the asking issue as role `consult`.
  `[exchange] max_per_run` and `max_per_item` cap the questions (error
  `QUESTION_CAP`).
- **In 0.4.x:** reuse counts, disputes (`hall ask --dispute`), answers
  that go stale with their code, and the web app's Exchange page.

## Consequences

- The orchestrators stay informed at a small, fixed cost per run: a digest,
  core memory, a capped report and abstracts.
- Workers have short contexts, so they are cheaper and drift less. When they
  need more, they ask, and every question and answer is on the record.
- Most questions no longer stop the work, and wrong assumptions become
  review findings, not surprises after merge.
- Serializing orchestrator decisions adds latency when many events arrive
  at once. Coalescing turns that latency into fewer, better-informed runs.
- ADR 0069 isn't built. Its ideas (answers in memory, staleness, nothing
  author-side in reviews) live on here.
