# 0087. Measured quality: the benchmark, evals and receipts

Status: Accepted, 2026-11-28. Amends 0065. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), *How we know it's the best*).

## Context

Every agentic tool claims quality. Hallmark already measures one thing: the
reviewer eval replays reviews on reverted PRs (ADR 0065). 0.4 adds many
judgment roles (the PM classifying and planning, the desk deciding, the
Builder building) and lets each run on several engines. Without
measurements, choosing models and defaults is guesswork, regressions go
unseen, and "better" can't be shown to anyone.

## Decision

Quality is measured, shown, and used to decide.

- **The factory benchmark, `hall bench [--engine] [--scenario]`.** A fixed
  set of scenarios, each a seeded project plus a request:
  - an idea to an accepted first story on an empty folder;
  - on a real repository: a feature, a bug with its regression test, a docs
    change, and a refactor;
  - a request changed at the desk mid-flight;
  - a planted defect that the review must catch.

  Each scenario is scored on:
  - criteria met, checked by the scenario's own tests, not by a model;
  - review catch rate and false findings;
  - cost and wall time;
  - how often a person had to step in.

  It runs on the fake runner in CI on every change, which tests the flow,
  not quality. It runs on real engines before every release and on demand,
  under the review budget and never from the daemon (as ADR 0065).
  Results are kept per release and per engine, and the trend is published
  with each release.
- **Evals for every judgment role.** `hall eval` grows from the reviewer to
  the PM and the desk: about 50 labelled requests and desk messages, each
  with the expected type, plan shape or decision. Tiers and vendor profiles
  (ADR 0078) are chosen by these scores, and *Agents* in the web app shows
  them.
- **A receipt on every issue, `hall receipt <id>`:**
  - each criterion with the evidence that proves it (the test that covers
    it, a check, later a screenshot);
  - the memory entries each run was briefed;
  - the assumptions made, and how they were confirmed;
  - the Exchange questions asked;
  - the cost by role and vendor.

  It is folded from the journal, with no new event, and shown on the issue
  page.
- **A learning curve.** `hall stats` and *Agents* track, over time:
  - the reviewer's catch rate and false findings;
  - planning cost per request;
  - the share of Exchange questions answered from memory.

## Consequences

- Model and default choices rest on evidence from the person's own
  repository, as well as from the benchmark.
- The real benchmark spends usage on purpose, and only when asked. CI uses
  the fake runner and spends nothing.
- Scenarios must be maintained as the product grows. They live in the
  repository next to `tests/fixtures/`, and a new request type or role
  isn't done without its scenario.
- Publishing the numbers commits Hallmark to keeping them honest, which is
  the point.
