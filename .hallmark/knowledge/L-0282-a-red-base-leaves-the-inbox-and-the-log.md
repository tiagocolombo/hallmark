---
id: L-0282
kind: rule
scope: ["src/merger.rs"]
lens: operability
source: ["H-0085/F10"]
status: accepted
used: 0
---
# A red base leaves the inbox and the log says green again only when the fix tip's checks have finished green, never when they are merely running.

After a person merges the fix by hand the tip moves, and its checks may still be running. Treating that as green removes base_red while merges are still held and while the fix may fail. Keep the red entry until the new tip is finished and passing, and test that a red base whose new tip is still running stays in the inbox.
