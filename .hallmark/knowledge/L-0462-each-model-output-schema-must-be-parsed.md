---
id: L-0462
kind: rule
scope: ["plugin/schemas/**"]
lens: evidence
source: ["H-0127/F6", "H-0133/F4"]
status: accepted
used: 0
---
# Each model output schema must be parsed by a test that checks its required fields and that it has no $schema key, and the fields the code reads must match the schema's names.

Serde defaults hide a renamed field, so a rename gives no error and the feature silently stops. A test that feeds the code the schema's own field names catches this. Check that the required list matches the fields the code reads.
