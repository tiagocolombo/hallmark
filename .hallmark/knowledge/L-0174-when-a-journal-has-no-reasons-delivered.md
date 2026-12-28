---
id: L-0174
kind: rule
scope: ["src/words.rs"]
lens: data_migrations
source: ["H-0062/F6"]
status: accepted
used: 0
---
# When a journal has no reasons_delivered event, pending words must start after the last verdict, rebase or answer, not from the item's creation, or old history is handed out as new reasons.

Items in flight at upgrade, and shipped items reopened later with adopt, have no delivery marks. Taking the whole history makes the next run or the dev session's first prompt say 'since the last agent run' about reasons from earlier rounds. A test should use a journal written without reasons_delivered events and check that only words after the last verdict-type event come through.
