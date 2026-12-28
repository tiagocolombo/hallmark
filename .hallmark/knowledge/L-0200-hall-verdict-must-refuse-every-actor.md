---
id: L-0200
kind: rule
scope: ["src/commands/review.rs", "src/assayer/verdict.rs", "src/repo.rs"]
lens: security_tenancy
source: ["H-0067/F5", "H-0067"]
status: accepted
used: 0
---
# hall verdict must refuse every actor except the assayer and a terminal `you`, and must refuse `you` too inside any headless run.

The gate reads actor() (HALL_ACTOR, then CLAUDECODE) and headless() (HALL_HEADLESS). Refused cases must include agent, fixer, HALL_HEADLESS=1 with no HALL_ACTOR, and HALL_HEADLESS=1 with HALL_ACTOR=you, since the docs say any headless run except the assayer's is refused. Check that a change to the `you` arm keeps the headless check, and that a test covers each refused case.
