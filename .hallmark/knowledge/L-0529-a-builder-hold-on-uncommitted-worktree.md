---
id: L-0529
kind: rule
scope: ["src/builder.rs"]
lens: correctness
source: ["H-0142/F13", "H-0142/F17"]
status: accepted
used: 0
---
# A Builder hold on uncommitted worktree files must not trust modified times alone, because copies and renames keep an old time.

Comparing each file's modified time with the end of the last run decides whose edits a dirty worktree is. A file copied in, or moved with git mv, can keep an earlier time and be taken for the Builder's own leftover, and the prompt then tells the next run it is an earlier run's change. Check the change in the run's own terms, such as the file's presence in the index or stream, before trusting its time, and test a copied file and a rename.
