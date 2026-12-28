---
id: L-0180
kind: rule
scope: ["src/stamp.rs", "tests/delivery.rs"]
lens: evidence
source: ["H-0065/F2"]
status: accepted
used: 0
---
# A test of a hallmark carried across a rebase must assert the carried note's sha equals the rebased HEAD, because stamp::carry's struct update keeps the old sha unless sha is set explicitly.

stamp::carry copies the old note with the struct update syntax, so dropping the explicit sha field silently keeps the pre-rebase sha. The push gate now requires note.sha == HEAD, so that regression would block pushes after rebase. Asserting only that the item shipped or that rebased_from is set does not catch it, so the test needs to compare the note's sha to the new HEAD.
