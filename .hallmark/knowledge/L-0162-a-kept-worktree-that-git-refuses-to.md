---
id: L-0162
kind: rule
scope: ["src/sweeper.rs"]
lens: operability
source: ["H-0061/F3"]
status: accepted
used: 0
---
# A kept worktree that git refuses to remove must back off in sweeper.json, not be retried on every poll, because each attempt runs a full git status over the checkout.

The default poll is about 5 seconds, and git worktree remove scans the whole checkout before refusing on untracked or dirty files. A kept worktree's last attempt is stored in sweeper.json and the next attempt waits a fixed retry window (30 minutes), and a not-ours case is backed off the same way. A quiet log line does not stop the retry, so check that any new refusal path also records its attempt time.
