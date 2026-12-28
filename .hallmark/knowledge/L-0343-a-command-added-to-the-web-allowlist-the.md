---
id: L-0343
kind: rule
scope: ["src/cli.rs", "src/web/**", "src/tui/app.rs"]
lens: evidence
source: ["H-0096/F2"]
status: accepted
used: 0
---
# A command added to the web allowlist, the TUI reads_only list or run_in_app needs a test that runs it through that path.

The allowlists refuse by omission, so a missing entry is a silent failure that only shows up as an error box in the page. Existing web tests cover only a few commands, so a new entry passes unless it is tested directly. Add a test that fails when the entry is removed, for each path the command is meant to reach.
