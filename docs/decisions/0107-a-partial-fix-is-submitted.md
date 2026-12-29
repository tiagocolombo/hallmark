# 0107. A partial fix is submitted

Status: Accepted, 2026-12-29. Amends [0099](0099-codex-writers.md).

## Context

A sandboxed writer reports whether its change is complete, and Hall commits
nothing when it isn't. On H-0176 the fixer finished three of four findings.
The fourth asked for the time of a CI job that only runs after the merge. The
report said incomplete, so the three fixes stayed uncommitted and the item was
held. No retry could have ended differently.

## Decision

- A fixer's report that names a finding it fixed or disputes is submitted,
  complete or not. The findings it doesn't name stay open.
- A finding that asks for evidence no run can produce yet is disputed, with
  what is missing and the closest evidence there is. The next review rules.
- An incomplete report that settles nothing is still a failed run. Its
  summary is now part of the reason.
- A Builder's incomplete report still submits nothing: there is no review
  yet to say what is missing.

## Consequences

A partial fix costs a round of checks and review, and counts towards the
round limit like any other.
