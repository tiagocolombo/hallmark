---
id: L-0266
kind: rule
scope: ["tests/assayer.rs", "src/assayer/rebased.rs", "src/assayer/prompt.rs", "src/assayer/review.rs", "src/event.rs"]
lens: evidence
source: ["H-0082/F4", "H-0082/F5", "H-0082/F10", "H-0082/F12", "H-0082/F13"]
status: accepted
used: 0
---
# Each guard of the rebase carry and rebase-review decision needs a test that fails when that guard is deleted: the open-major check, the 100-line limit, sensitive-path effort, the moved-hunk case, the same-change filter, and the log/status reason line.

Reviews of the rebase carry path repeatedly found guards with no test that failed when they were removed: the open-major check in carry, the 101-line boundary, effort taken from the sensitive files of the difference only, the -U0 moved hunk, the .filter(|c| !c.same()) that keeps an empty rebase review out of a same-change rewrite, and the match that renders each reason in hall log and hall status. For each, write a test that deletes or inverts the guard and fails, and assert the prompt text (effort, file list, the no-changes line) rather than just the journal event.
