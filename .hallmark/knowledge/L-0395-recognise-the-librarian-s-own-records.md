---
id: L-0395
kind: rule
scope: ["src/library/records.rs", "src/library/librarian.rs"]
lens: correctness
source: ["H-0106/F6"]
status: accepted
used: 0
---
# Recognise the librarian's own records items by the actor of their first event, never by title alone.

A person's item can share the records title, and matching on the title would send it to the librarian's review path or skip the wait for a person. Require the first event to come from the librarian, and start the records item with that actor set. Test that a person's item with the same title is ignored.
