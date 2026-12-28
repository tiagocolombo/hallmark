---
id: L-0408
kind: rule
scope: ["src/commands/new.rs"]
lens: correctness
source: ["H-0109/F5"]
status: accepted
used: 0
---
# add_scope must re-read the merge target's state under the repo lock and fall back to a new item when it has left development.

Planning runs take minutes, and the target can move to checks or review in that window, so scope added to a frozen commit would never be reviewed. The state check has to sit inside the lock. A test should move the target during planning and assert that no scope is added; deleting the check should fail it.
