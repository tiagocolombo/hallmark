---
id: L-0135
kind: rule
scope: ["src/commands/budget.rs", "src/settings.rs"]
lens: correctness
source: ["H-0052/F1"]
status: accepted
used: 0
---
# When settings::edit moves trailing comment hints into a newly added table, every helper that removes those hints must scan the new table's prefix too, not only doc.trailing().

settings::edit can relocate the document's trailing text into the prefix of a new header, such as a new [extensions] table, so a comment that belonged to [budget] now sits elsewhere. Helpers like budget's drop_hint that only scan the trailing text then cannot remove the hint, and a later set of the same key leaves a stale commented default behind. Check that any edit which adds a table moves or scans the trailing comments consistently, and test a set after an enable on a file whose init hints are still present.
