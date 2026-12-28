---
id: L-0245
kind: rule
scope: ["src/assayer/checks.rs", "tests/assayer.rs"]
lens: evidence
source: ["H-0071/F3", "H-0071/F5"]
status: accepted
used: 0
---
# A gate served from the checks cache must not be skipped when a later gate has to run, and a test must pin that with a no-cache miss placed before a served hit.

The forcing rule runs every gate up to the last one that must run, so it depends on finding the last miss, not the first. A test with one gate, or with a single miss followed by a hit, cannot tell a first-miss rule from a last-miss rule. Use an order such as no-cache miss, then a cached setup gate, then a no-cache miss, and assert the setup gate still runs.
