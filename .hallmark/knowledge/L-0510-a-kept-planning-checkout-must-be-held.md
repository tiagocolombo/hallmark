---
id: L-0510
kind: rule
scope: ["src/assayer/mod.rs", "src/intake.rs"]
lens: correctness
source: ["H-0136/F4", "H-0136/F9", "H-0136/F10"]
status: accepted
used: 0
---
# A kept planning checkout must be held under a shared lock for the whole read, on the reuse path as well as the create path.

A run that reads the kept base copy must hold the shared lock until its reads finish, including when the copy already sits at the base and no move is needed, or a second run can move HEAD mid-read. A test must fail when the lock is removed from the reuse path, not only the create path. Two runs starting together must not each stop the other from moving the copy.
