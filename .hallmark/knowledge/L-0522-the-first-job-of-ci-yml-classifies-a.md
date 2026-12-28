---
id: L-0522
kind: map
scope: [".github/workflows/ci.yml"]
source: ["H-0153"]
status: accepted
used: 0
---
# The first job of ci.yml classifies a change as docs-only, version-only or other, and only the other class runs the whole suite.

The classifier reads the changed files and lines and chooses which later jobs run: docs-only runs the format check and doc-reading tests, version-only runs the format check, and anything unrecognised or a classifier failure runs everything. The required Windows check keeps its name, and a skipped job counts as passed for the ruleset. Review changes to the classifier by checking that an unknown path still falls through to the full suite.
