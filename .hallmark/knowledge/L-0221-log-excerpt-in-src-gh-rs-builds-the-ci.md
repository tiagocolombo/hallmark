---
id: L-0221
kind: map
scope: ["src/gh.rs"]
lens: correctness
source: ["H-0078"]
status: accepted
used: 0
---
# log_excerpt in src/gh.rs builds the CI fix run's log excerpt in passes: summary lines first, then panic and failure detail, then FAILED and ##[error] lines, then lines that mention an error.

The excerpt is what a CI fix dev run receives in place of the old last-60-lines tail. Each pass adds lines until the budget is spent, so the pass order is the priority order. The ##[error] line that every failed Actions step prints is handled in its own pass and must not switch the excerpt into a cargo-only strict mode. Tests for it live beside the function and use a tsc log, a pytest log and logs with many failing tests.
