---
id: L-0481
kind: rule
scope: ["src/commands/apply.rs", "src/commands/new.rs"]
lens: evidence
source: ["H-0130/F1"]
status: accepted
used: 0
---
# Each size or security check that apply borrows from hall new needs a test that fails when that check is removed.

Apply reuses the planning check and the merge write that hall new uses, so a merge can drop a check silently when a caller passes an empty list. Test that a merge into a target that has gained a security-reviewed path is refused, and that a parent's open parts count toward its size. Each test must fail when its guard is deleted, since the other tests will pass.
