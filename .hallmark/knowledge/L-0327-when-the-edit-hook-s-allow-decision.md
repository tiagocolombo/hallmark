---
id: L-0327
kind: rule
scope: ["docs/decisions/0010-gate-scope.md", "docs/decisions/0053-sandbox-every-headless-run.md", "src/hooks.rs"]
lens: repo_rules
source: ["H-0092/F10"]
status: accepted
used: 0
---
# When the edit hook's allow decision changes, the ADRs that describe the hook's allow (ADR 0010 and the ADR that changed it) must be updated in the same change, including their status and amends lines.

ADR 0010's addendum says the PreToolUse hook allows Edit and Write inside a live item's worktree whenever the session accepts edits. A change that makes the hook withhold that allow in headless runs leaves the addendum and the amends list wrong, and someone editing the edit gate later will trust the stale record. Check any change to check_edit against the ADR text that states its allow rule, and list every ADR the change amends.
