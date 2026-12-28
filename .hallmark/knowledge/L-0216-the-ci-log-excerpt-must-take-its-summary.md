---
id: L-0216
kind: rule
scope: ["src/gh.rs"]
lens: correctness
source: ["H-0078/F2", "H-0078/F8"]
status: accepted
used: 0
---
# The CI log excerpt must take its summary lines (test result, error: test failed, the failed-test list) before the panic blocks, and a hot line's context must be added whole or not at all.

log_excerpt in src/gh.rs fills a fixed line budget, so the order of its passes decides what survives. Detail lines such as failures headers and panic blocks can fill the whole budget before the summary at the end of the log is reached, and leading context kept without its hot line is useless. Test with many failing tests, where the panic blocks alone exceed the budget, and check that the summary lines still appear.
