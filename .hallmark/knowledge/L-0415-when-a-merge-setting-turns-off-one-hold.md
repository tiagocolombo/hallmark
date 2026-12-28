---
id: L-0415
kind: rule
scope: ["src/merger.rs", "tests/merger.rs"]
lens: evidence
source: ["H-0114/F1"]
status: accepted
used: 0
---
# When a merge setting turns off one hold source, add a test that the other hold sources still hold under the new value, such as a path tier under needs_person = note.

A setting that makes one hold conditional, like the reviewer's needs_person request under the note value, can accidentally gate the whole hold check, so every other hold (lit paths, one_approval and two_approvals tiers) stops applying. Existing tests ran only under the default, so the mutation passed unnoticed. For each new value of such a setting, include a case with a path that triggers each other hold, and assert the merge is still held with the right reason. Confirm that the test fails when the condition is widened to skip the tier check.
