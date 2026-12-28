---
id: L-0069
kind: rule
scope: ["src/commands/status.rs"]
lens: correctness
source: ["H-0028/F4", "H-0028/F10"]
status: accepted
used: 0
---
# Inbox dismissal must match the exact entry key before falling back to item ID, and dismissing an already-dismissed key must exit 0 with nothing written.

Matching by item ID takes the oldest entry for that item, which can be a different entry from the one the command explained (a question versus a session entry for the same item). Lookups that miss the live inbox must check the full inbox including dismissed entries, so a retried dismissal is a no-op instead of ITEM_NOT_FOUND. The TUI's dismiss key runs the same action and inherits both behaviours.
