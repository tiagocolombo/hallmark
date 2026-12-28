---
id: L-0428
kind: rule
scope: ["src/config.rs", "tests/config.rs"]
lens: evidence
source: ["H-0118/F2"]
status: accepted
used: 0
---
# A test of a default list must assert the whole list, so deleting any one entry fails it.

Default lists such as the sandbox allow_read toolchain directories are easy to shrink silently when a test only checks a few entries. A reviewer should ask whether deleting any single entry of the default fails a test. If not, the finding stands. Tie the assert to the full list so each entry is pinned.
