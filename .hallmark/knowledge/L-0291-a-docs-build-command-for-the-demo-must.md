---
id: L-0291
kind: rule
scope: ["docs/images/README.md", "docs/**", "README.md"]
lens: correctness
source: ["H-0086/F7"]
status: accepted
used: 0
---
# A docs build command for the demo must use --bins alongside --example, because cargo builds bin targets for examples only when asked.

`cargo build --example` builds only the example binary, not the hall binary that the recording's PATH expects, so the recording calls a missing or stale hall. Docs commands that depend on a binary being on PATH must name every target they need. A docs command cannot be pinned by a test, so check it by reading the command against the targets the script uses.
