---
id: L-0029
kind: rule
scope: ["src/**", "src/tui/**", "src/web/assets/app.js", "src/commands/hud.rs", "src/hooks.rs"]
lens: correctness
source: ["H-0008/F4", "H-0096/F6", "H-0099/F2", "H-0099/F7"]
status: accepted
used: 0
---
# When a flag changes whether a finding blocks, check every surface that shows the same reply, including summary wording about what can ship.

When several surfaces show the same reply, check each surface calls the shared function and renders the same flags, including incomplete or pending fields. A flag that takes a finding out of blocking, such as pre_existing, must also be read by summary text like 'small enough to ship open' or 'rides along into the PR', not only by list rows. Grep each renderer for the flag, since each one has its own inline check.
