---
id: L-0416
kind: map
scope: ["src/instances.rs", "src/commands/ps.rs"]
lens: operability
source: ["H-0113", "H-0113/F3"]
status: accepted
used: 0
---
# hall ps and hall kill read a per-user run registry where each process holds a lock beside its record, so a record whose lock can be taken is pruned.

Each long-running hall process holds a lock file under the per-user run directory for its lifetime and writes a record beside it. The lister prunes any record whose lock it can take, which covers crashes and kills without confusing a reused process id. hall kill signals only the ids the lister returns. The registry is per user, not per repo, so kill --all reaches other repos' processes; that scope was still disputed when this was written.
