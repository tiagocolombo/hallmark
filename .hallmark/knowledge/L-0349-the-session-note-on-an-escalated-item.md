---
id: L-0349
kind: rule
scope: ["tests/hooks.rs", "src/hooks.rs"]
lens: evidence
source: ["H-0100/F1"]
status: accepted
used: 0
---
# The session note on an escalated item needs a test that checks the reviewer's diagnosis appears in it.

The escalated branch of the user-prompt hook note builds its text from the item's escalation summary, and no existing test reaches it. Escalate an item at max_rejects = 1, run the prompt hook from its worktree, and assert the diagnosis text. Without that, the note can drop the summary and every test still passes.
