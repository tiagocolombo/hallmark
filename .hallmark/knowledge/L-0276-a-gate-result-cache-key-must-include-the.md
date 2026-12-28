---
id: L-0276
kind: rule
scope: ["src/assayer/checks.rs", "src/assayer/cache.rs"]
lens: correctness
source: ["H-0071/F8"]
status: accepted
used: 0
---
# A gate-result cache key must include the configured gates list, and a test must change gates between runs to prove a passed gate reruns.

The checks cache key covers the gate command, tree, gates-section hash and OS, so editing the gates list must invalidate earlier passes. Without a test that changes `gates` on the same tree, dropping the gates argument from the key (or passing an empty list) still passes every test. Check that a changed gates list makes a previously passed gate run again.
