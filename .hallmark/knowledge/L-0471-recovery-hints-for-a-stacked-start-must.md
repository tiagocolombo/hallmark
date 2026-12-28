---
id: L-0471
kind: rule
scope: ["src/backlog.rs"]
lens: operability
source: ["H-0128/F13", "H-0128/F20"]
status: accepted
used: 0
---
# Recovery hints for a stacked start must not suggest git branch -f, which Git refuses on a checked-out branch and which drops unpushed commits.

The hint for a moved or missing branch must point to a command that works in the right place, such as hall adopt in the worktree that holds the branch. Also name the true reason when only the local branch is missing. A unit test should assert the hint text does not contain the forced branch command.
