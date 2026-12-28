---
id: L-0387
kind: rule
scope: ["src/commands/eval.rs"]
lens: evidence
source: ["H-0105/F8"]
status: accepted
used: 0
---
# A scoring rule that falls back to a coarser test, such as counting any blocking finding when the revert is not local, must say so in the reply.

When the revert's changed files cannot be read, the eval scores any blocking finding anywhere as a catch. That is looser than the file-based rule, so the reply must flag the case, or the totals compare unlike rules without anyone seeing it. Doc comments on helper functions should describe the actual fallback.
