---
id: L-0421
kind: rule
scope: ["src/commands/daemon.rs"]
lens: operability
source: ["H-0115/F3"]
status: accepted
used: 0
---
# Only the daemon that actually acquired the lock may write a 'stopped on an error' line to the shared daemon.log.

When hall daemon run is refused because another daemon holds the lock (the CLAIMED outcome), it must not log that it stopped on an error, because the shared log then reads as if the running daemon died. Guard the error log on the acquire result. Test it with a second daemon run against a live daemon and assert that daemon.log gains no stop line.
