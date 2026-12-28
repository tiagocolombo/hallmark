---
id: L-0210
kind: rule
scope: ["src/gate.rs"]
lens: correctness
source: ["H-0066/F4", "H-0066/F6"]
status: accepted
used: 0
---
# In gate.rs, a directory change from a wrapper must affect only the command it wraps (env -C), and a push recorded in a directory that is not a repo must not pass.

A reviewer should check that wrapper directory state is scoped to the wrapped command, and that check_push cannot return early on a directory it could not resolve to the session's repo.
