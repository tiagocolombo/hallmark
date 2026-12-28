---
id: L-0171
kind: map
scope: ["src/words.rs", "src/assayer/prompt.rs", "src/fixer.rs", "src/hooks.rs", "src/resume.rs", "src/delivery.rs"]
source: ["H-0062"]
status: accepted
used: 0
---
# src/words.rs collects a person's pending reasons from the journal and hands each to the next agent run once, recording a reasons_delivered event per recipient.

Reasons come from ready --note, pull-back, retry, continue and fixed --dispute --reason. Each run's prompt builder (reviewer in assayer/prompt.rs, fixer, Delivery office runs in delivery.rs, resume.rs, the SessionStart hook in hooks.rs) asks words for the pending set and renders it as a 'What the person said' section. Changes to what a run is told about the person's reasons go through words.rs, not through each prompt builder.
