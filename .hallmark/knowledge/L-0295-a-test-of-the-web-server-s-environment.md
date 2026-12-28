---
id: L-0295
kind: rule
scope: ["src/web/**", "tests/web*.rs"]
lens: evidence
source: ["H-0087/F3"]
status: accepted
used: 0
---
# A test of the web server's environment scrub must start hall web with CLAUDECODE, HALL_ACTOR and HALL_HEADLESS set, or deleting the scrub passes unnoticed.

The test harness already strips CLAUDECODE and HALL_ACTOR from the server, so a test that only asserts actor is not agent passes without the scrub. The test must set the markers after the harness cleanup so they take effect, then check that page actions still record the person and that config set is not refused headless. Each scrubbed variable needs to be covered by this kind of test.
