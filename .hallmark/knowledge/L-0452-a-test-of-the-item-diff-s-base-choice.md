---
id: L-0452
kind: rule
scope: ["src/git.rs", "tests/web*.rs"]
lens: evidence
source: ["H-0125/F3"]
status: accepted
used: 0
---
# A test of the item diff's base choice must cover a local base that is ahead of origin, not only one behind it.

An unconditional origin/<base> passes every test where origin is behind, because the local base is then the one that matters. Only a case with unpushed local commits on the base, such as an adopted branch, fails when the remote choice is forced. Without that test, the guard that keeps other unpushed commits out of an item's diff goes unpinned.
