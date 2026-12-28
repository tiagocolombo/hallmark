---
id: L-0361
kind: rule
scope: ["plugin/schemas/verdict.json", "src/assayer/review.rs"]
lens: correctness
source: ["H-0099/F4", "H-0103/F1"]
status: accepted
used: 0
---
# A new reviewer field must sit inside the verdict schema's properties, and a test must fail when it is removed from the schema.

The reviewer answers through a schema that forbids additional properties, so a keyword placed beside properties is silently unusable by a real reviewer. A reviewer that follows the agent prompt will then fail validation at run time, which a unit test on the parsed type never sees. Check that the schema's property names match the verdict type's fields, and that the test compares them.
