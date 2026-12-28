---
id: L-0073
kind: rule
scope: ["src/commands/flow.rs"]
lens: repo_rules
source: ["H-0028/F5"]
status: accepted
used: 0
---
# propose-ready must return changed:false with exit 0 when repeated while the item is already in checks, review or fixing at the frozen commit.

The default path to checks is auto-ready, so a retry after a lost reply reaches a state the transition no longer accepts and fails with WRONG_STATE. The repeat should be recognised as the same request at the same frozen commit and be a no-op. A test should pin this on the default path.
