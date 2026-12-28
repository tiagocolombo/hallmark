---
id: L-0065
kind: map
scope: ["src/delivery.rs"]
lens: correctness
source: ["H-0028", "H-0033", "H-0083"]
status: accepted
used: 0
---
# The Delivery office's PR watch reopens a shipped item when its PR conflicts with the base, except under [merge] mode auto, where the merger owns that rebase.

Outside auto mode, the Delivery watch still reopens an item to development when GitHub reports its PR CONFLICTING with the base. With [merge] mode = "auto" the watch leaves CONFLICTING PRs to the merger, which rebases each one at its turn in merge order. Check the merge mode before assuming a conflict reopens the item, and note that a reopen from the watch on other paths still applies in auto mode.
