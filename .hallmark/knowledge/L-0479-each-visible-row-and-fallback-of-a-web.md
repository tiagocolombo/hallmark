---
id: L-0479
kind: rule
scope: ["tests/web.rs", "src/web/assets/app.js"]
lens: evidence
source: ["H-0132/F2", "H-0132/F4"]
status: accepted
used: 0
---
# Each visible row and fallback of a web detail panel needs its own pinned string in tests/web.rs.

The web page has no JavaScript harness, so a test that only checks the command a button builds does not cover the row that holds it. Each new detail row, its none or empty fallback and each criteria or scope section needs a string that only that row contains. Verify by deleting the row and checking that a test fails; a missing row that still passes means the pin is too weak.
