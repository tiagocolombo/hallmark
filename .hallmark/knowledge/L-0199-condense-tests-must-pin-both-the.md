---
id: L-0199
kind: rule
scope: ["src/condense/mod.rs", "tests/condense.rs"]
lens: evidence
source: ["H-0076/F3", "H-0076/F4"]
status: accepted
used: 0
---
# Condense tests must pin both the verbatim-threshold boundaries and the not-smaller fallback, because a test that only asserts shrinkage passes with either guard deleted.

Each threshold (60 lines, 2,048 bytes) needs a case at exactly the limit that must come back verbatim and one just over it that must condense, so changing <= to < fails a test. The shrink-or-return-input guard needs an input whose condensed form would be longer than the input, such as many short distinct lines, asserting the output equals the input; otherwise a byte-count subtraction underflow goes unseen. Check new filters for both before approving.
