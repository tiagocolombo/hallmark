---
id: L-0494
kind: rule
scope: ["src/commands/ask.rs"]
lens: correctness
source: ["H-0131/F13"]
status: accepted
used: 0
---
# Repeating an answer to a plan question must return changed:false after the story is planned again, not a usage error, because answers are idempotent.

Once the daemon plans a held story again, its question leaves the waiting list, so a lookup of open questions can no longer find it. The answer command must still recognise a repeated answer and report no change. Test it by answering, re-planning, and answering again with the same text.
