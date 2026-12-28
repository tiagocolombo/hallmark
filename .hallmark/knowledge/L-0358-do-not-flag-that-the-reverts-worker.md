---
id: L-0358
kind: false-positive
scope: ["src/reverts.rs"]
lens: correctness
source: ["H-0101/F7"]
status: accepted
used: 0
---
# Do not flag that the reverts worker misses GitHub rebase-and-merge PRs; ADR 0061 documents a fast-forward-only head match as a stated limit.

GitHub's rebase-and-merge writes new SHAs with no PR number, so no subject or head match finds the landing. The team chose to document this limit in ADR 0061 rather than match it. Flag it only if the ADR's stated limit is changed or contradicted.
