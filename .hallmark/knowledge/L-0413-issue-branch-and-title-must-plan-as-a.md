---
id: L-0413
kind: rule
scope: ["src/commands/new.rs"]
lens: correctness
source: ["H-0109/F3", "H-0109/F22"]
status: accepted
used: 0
---
# --issue, --branch and --title must plan as a new item and never merge into an open item, because a merge drops the issue link, the branch name and the title.

A merged request keeps only its text as added scope, so the PR would lack Closes for the issue and the issue lookup would miss it. Each of these flags must force a new item, and each needs its own test that runs a Lead merge decision and asserts created true with no scope added to the target. Deleting one of the flag checks otherwise passes every test.
