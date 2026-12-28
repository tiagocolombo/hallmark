---
id: L-0422
kind: rule
scope: ["src/commands/mod.rs", "src/web/**", "tests/web*.rs"]
lens: evidence
source: ["H-0116/F5"]
status: accepted
used: 0
---
# A new ItemView field that a web column or filter keys on needs a test that shows the field is true for a real item, not only that it is present.

A field such as watched in ItemView feeds a web board column, and a constant false or a dropped field leaves the column empty with every test still passing. The test must run a real status --all over an item where the field should be true, such as an open shipped PR, and assert the value. A test on a merged item only proves the field is absent, which proves nothing about the true case.
