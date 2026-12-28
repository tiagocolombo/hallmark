---
id: L-0163
kind: rule
scope: ["tests/sweeper.rs", "tests/builder.rs"]
lens: repo_rules
source: ["H-0061/F4", "H-0142/F16"]
status: accepted
used: 0
---
# A test that runs on Windows CI must not use unix-only commands such as cp in its fake runner script, and must not be gated to unix as a whole file when only some cases need it.

On Windows the fake runner runs its steps through cmd, where cp is often absent on PATH, so the test panics on a read it never produced. Have the fake write files through the hall binary or a portable command, and assert the state the test needs. Gate only the cases that need unix.
