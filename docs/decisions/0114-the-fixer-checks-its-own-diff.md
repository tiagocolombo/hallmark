# 0114. The fixer checks its own diff before it submits

Status: Accepted, 2026-12-30. Amends 0095.

## Context

In Hallmark's own repository, over 14 days, 178 incremental reviews cost about
$190 at list prices. 74 of them asked for changes. In 43 of those, no earlier
finding was still open and a new blocking finding was in, or within five lines
of, lines written since the last review: mostly behaviour with no test, and
correctness slips.

Letting late majors through as follow-ups would have saved those rounds by
shipping those defects.

## Decision

- **One check, in the same run.** Before it submits, the fixer reads its whole
  diff once and repairs what it finds: every behaviour the fix adds or changes
  has a test that fails without it, the same mistake is fixed in sibling code
  paths, and the docs and repo rules the fix touches still hold.
- **From the last reviewed commit**, so a fix whose checks failed is in the
  diff too. When there is none in the branch's history, from the fork point
  the reviewer uses. If the local base is missing, use the fork point with
  `origin/<base>`. Without a usable fork point, hold the item before starting
  the fixer so the base history can be restored.
- **On every engine.** The diff is against the working tree, so it also covers
  engines whose changes Hallmark commits. Those engines read every new file
  listed by `git status --short --untracked-files=all` and repair any issues
  before returning their report. An external fix engine gets the check in
  its brief, as `diff_from` and `self_check`.
- **The bar doesn't move.** Blockers and majors block in every round, and the
  reviewer's prompt, lenses, effort and evidence bar are unchanged.

## Consequences

- A fix run spends some more tokens, inside its existing budget and timeout.
  No model run is added.
- The check is an instruction, not a gate: the next review still decides.
- Whether it works shows in how many incremental reviews ask for changes with
  no earlier finding open. Compare that with the numbers above.
