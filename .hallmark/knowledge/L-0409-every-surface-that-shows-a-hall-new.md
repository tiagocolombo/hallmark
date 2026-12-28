---
id: L-0409
kind: rule
scope: ["src/web/assets/app.js", "src/commands/new.rs"]
lens: correctness
source: ["H-0109/F25"]
status: accepted
used: 0
---
# Every surface that shows a hall new reply must branch on created and plan.decision, not draw every reply as a new item.

A merge or duplicate returns created:false and a plan decision, but the web New card drew it as a green success for the target as if a new item had started. Any reader of this reply must handle those fields the way the CLI does, and show the target's state.
