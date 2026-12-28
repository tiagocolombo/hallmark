---
id: L-0492
kind: rule
scope: ["src/daemon/**", "src/replan.rs", "src/worker.rs"]
lens: operability
source: ["H-0131/F16"]
status: accepted
used: 0
---
# Events a background worker writes must set its actor explicitly, because a daemon started outside an agent session has neither HALL_ACTOR nor CLAUDECODE and would be recorded as the person.

The actor lookup falls back to the person when neither variable is set, and a daemon launched as a service sets neither. A journal is never rewritten, so a wrong actor stays in its history. Tell it with a test that checks the actor on each event a worker records.
