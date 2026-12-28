---
id: L-0475
kind: rule
scope: ["src/web/assets/app.js", "tests/web.rs"]
lens: evidence
source: ["H-0128/F5"]
status: accepted
used: 0
---
# A test that a Kanban column exists must match a string that only that column's own entry contains, not a state name other lines of the page also use.

The Backlog column test matched the state name, which a counting line also contains, so deleting the column still passed. Use the column's full entry text, and check the column's order too. Confirm by deleting the column from the stage list and seeing the test fail.
