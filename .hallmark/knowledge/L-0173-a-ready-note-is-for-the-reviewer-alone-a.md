---
id: L-0173
kind: rule
scope: ["src/words.rs", "src/fixer.rs", "src/assayer/prompt.rs"]
lens: correctness
source: ["H-0062/F3"]
status: accepted
used: 0
---
# A ready note is for the reviewer alone: a fixer run after a failed gate must not mark it delivered, or the reviewer that runs after the fix never sees it.

reasons_delivered is per recipient, so a note given to the fixer should not hide it from the reviewer. The check is that a ready note survives a fixer run and still reaches the reviewer's next prompt. The part of this finding about the other reason kinds was still open at the last round, so a change here should also confirm that a retry or pull-back reason given to the fixer is not lost to a later reviewer when that is intended.
