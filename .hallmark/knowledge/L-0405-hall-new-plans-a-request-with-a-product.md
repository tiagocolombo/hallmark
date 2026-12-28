---
id: L-0405
kind: map
scope: ["src/board.rs", "src/intake.rs", "src/commands/new.rs"]
lens: first_principles
source: ["H-0109"]
status: accepted
used: 0
---
# hall new plans a request with a Product Manager run, then a Lead run over the open-item board, and Hallmark checks the Lead's decision before applying it.

The Product Manager writes acceptance criteria and a priority, and the Lead chooses new, merge into an open item in development, follow_up, or duplicate. intake::decide checks the Lead's choice and falls back to one new item with the reason. A merge is applied by add_scope under the repo lock, which re-reads the target's state first. The review, fixer, PR body and librarian read the request with its added scope through request_of.
