---
id: L-0305
kind: rule
scope: ["src/web/mod.rs", "tests/web*.rs"]
lens: evidence
source: ["H-0087/F13"]
status: accepted
used: 0
---
# Web code that picks the browser launch location or sets file modes needs a test that runs launch_page without --no-open.

Every web test passes --no-open, so launch_page never runs and mutations to the launch directory or to the 0700 and 0600 modes pass the suite. The Linux location matters for snap-packaged browsers, and the modes keep the token page private. Require a test that exercises the non-no-open path, or a unit test of the directory and mode helpers, and falsify it by reverting the location or deleting the permission call.
