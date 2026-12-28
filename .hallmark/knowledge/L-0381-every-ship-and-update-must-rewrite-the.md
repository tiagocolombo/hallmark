---
id: L-0381
kind: rule
scope: ["src/shipper.rs"]
lens: operability
source: ["H-0103/F9", "H-0103/F13"]
status: accepted
used: 0
---
# Every ship and update must rewrite the PR comment's Risk line from the current head, and say a person merges when the merger is off.

The pull request description's Risk section is written once, so after a later push that touches a risk path it goes stale. The review comment on each ship or update must carry a Risk line computed at the current head. When the merger is off, the line must say a person merges the change, not that it merges on its hallmark, and a test must pin that wording.
