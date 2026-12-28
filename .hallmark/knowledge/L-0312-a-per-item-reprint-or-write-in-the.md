---
id: L-0312
kind: rule
scope: ["src/library/librarian.rs"]
lens: operability
source: ["H-0091/F3"]
status: accepted
used: 0
---
# A per-item reprint or write in the librarian tick must log its error and continue to the next item, not stop the whole tick.

refresh_all ran the Gazette reprint with a question-mark return, so one page that could not be reprinted (a fold race with a reopen, or a read-only or locked gazette.html on Windows) stopped every later item and the daily retirement pass. Where the tick loops over items, a per-item failure should be written to the Live log with that item's ID and the loop should carry on. Check that the error path is not a bare propagation inside a loop over items.
