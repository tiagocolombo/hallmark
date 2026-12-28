---
id: L-0442
kind: rule
scope: ["src/cli.rs"]
lens: evidence
source: ["H-0123/F1"]
status: accepted
used: 0
---
# A clap conflicts_with entry on a new flag needs a test that fails when that entry is deleted.

Help snapshots do not record which flags conflict, so a deleted conflicts_with list passes every snapshot. When a flag is declared to refuse an item ID or --all, a test must run the combined command and assert the usage error. This applies to hall status --open and similar flags added to src/cli.rs.
