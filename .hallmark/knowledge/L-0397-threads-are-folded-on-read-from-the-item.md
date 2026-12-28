---
id: L-0397
kind: map
scope: ["src/threads.rs", "src/commands/threads.rs", "src/web/assets/app.js"]
source: ["H-0111"]
status: accepted
used: 0
---
# Threads are folded on read from the item journal by src/threads.rs, and hall threads and the web Threads page both render that same fold.

src/threads.rs builds Q&A threads from each item's existing events: a finding with the verifier's check, the fixer's answers and the reviewer's rulings, plus refuted findings, planning and agent questions. Nothing new is recorded, so a change to what a thread shows is a change to the fold, not to the journal format. src/commands/threads.rs renders the CLI output and the web page reads the same JSON, so a fix to one reader should be checked against the other.
