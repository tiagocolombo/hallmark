---
id: L-0396
kind: map
scope: ["src/library/records.rs"]
source: ["H-0106"]
status: accepted
used: 0
---
# records.rs commits learnings and Gazette pages to the repo under commit = true, through one records item at a time.

The librarian tick calls sync after distilling and reprinting. It fingerprints the base tip and the store, and when accepted learnings or printed pages are missing from the base it plans the files, then starts a records item (hall new), commits only the planned files, and proposes it ready. Only accepted learnings are committed, since a proposal is unapproved. Nothing new starts while a records item is open or its PR is unmerged, and the base fetch runs in the librarian tick with no lock held.
