---
id: L-0071
kind: rule
scope: ["src/delivery.rs"]
lens: correctness
source: ["H-0028/F7", "H-0028/F8"]
status: accepted
used: 0
---
# The watermark for new PR comments is the later of the last ship and the last person's reopen, and a ship not led by an office request resets it.

Counting comments from the first shipped event treats comments already handled by hand as new, and on upgrade it replays old feedback. A reopen done by a person with no office request after it can also make later comments skipped for good. The fix is to take the watermark from the most recent ship or person reopen, so comments are addressed once and never silently dropped.
