---
id: L-0100
kind: rule
scope: [".github/workflows/**"]
lens: repo_rules
source: ["H-0039", "H-0041"]
status: accepted
used: 0
---
# Do not add an advanced-setup CodeQL workflow while the repo has CodeQL default setup enabled, because both Analyze jobs then fail on main.

The repo's CodeQL default setup already scans the code, so a second workflow uploads SARIF that clashes with it and turns the Analyze jobs red for every PR. H-0041 removed .github/workflows/codeql.yml (merged in #37) for exactly this reason and restored green CI. If a change adds or edits a CodeQL workflow, check whether default setup is still enabled before approving it.
