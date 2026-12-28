---
id: L-0517
kind: rule
scope: ["tests/**"]
lens: correctness
source: ["H-0152/F1"]
status: accepted
used: 0
---
# A test helper module imported by ungated test files must not be cfg-gated to one OS.

Gating a shared module such as c_support to unix breaks every file that imports it without a cfg, and those files then fail to compile on Windows CI even though they ran there before. Before gating any tests/ module, list every file that uses it and check that each one is also gated, or that the module compiles on all platforms. Local Linux runs cannot catch this, so the Windows CI job is the check.
