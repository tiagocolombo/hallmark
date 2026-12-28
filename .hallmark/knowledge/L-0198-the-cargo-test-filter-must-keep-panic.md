---
id: L-0198
kind: rule
scope: ["src/condense/cargo.rs"]
lens: correctness
source: ["H-0076/F2"]
status: accepted
used: 0
---
# The cargo test filter must keep panic messages and stack-overflow lines that libtest prints outside a captured stdout section, because --nocapture and a stack overflow print them inline.

libtest prints thread 'name' panicked at file:line:col with its message inline, with no ---- name stdout ---- section, when output is not captured or the process overflows its stack. While the filter is outside a section it must keep these panic lines with their message block, plus the has overflowed its stack and fatal runtime error lines. Check the cargo filter against a log produced by --nocapture or an overflow, not only the captured-section log.
