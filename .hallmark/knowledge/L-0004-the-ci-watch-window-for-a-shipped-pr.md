---
id: L-0004
kind: rule
scope: ["src/ci.rs", "src/state.rs"]
lens: operability
source: ["H-0023/F1"]
status: accepted
used: 0
---
# The CI watch window for a shipped PR must start at its last push (set when Shipped or Refreshed is folded), not at the state change time.

A refresh clears ci but leaves state_since at the original ship time, so a PR refreshed more than 24h after shipping is never watched again and a red result on the merge is lost. Record a pushed time on both Shipped and Refreshed, and have ci::watched and the give-up filter use that. Test that a refresh restarts the window.
