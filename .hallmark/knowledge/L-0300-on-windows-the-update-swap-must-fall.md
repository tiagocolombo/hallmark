---
id: L-0300
kind: rule
scope: ["src/commands/update.rs", "src/web/**"]
lens: correctness
source: ["H-0087/F2", "H-0087/F12"]
status: accepted
used: 0
---
# On Windows, the update swap must fall back to a unique hall.exe.<nanos>.old name when hall.exe.old is locked, and the next update must sweep stale uniquely named copies.

A running server keeps hall.exe.old locked, so a plain rename-over fails on the next update. Without a fallback name the swap fails, and without a sweep each update leaves another full copy of hall next to the binary. Test both the fallback and the stale removal, and check that locked copies are skipped rather than failing the update.
