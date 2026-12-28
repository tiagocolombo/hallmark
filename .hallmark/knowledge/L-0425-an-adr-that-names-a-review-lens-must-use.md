---
id: L-0425
kind: rule
scope: ["docs/decisions/**"]
lens: repo_rules
source: ["H-0117/F3"]
status: accepted
used: 0
---
# An ADR that names a review lens must use one of the seven lenses defined in src/findings.rs, not an invented one.

The lens set is first_principles, correctness, security_tenancy, data_migrations, evidence, operability and repo_rules, and the verdict schema depends on it. An ADR that says a finding belongs under another name, such as scope, asks builders to add a lens or guess. Check any lens named in a decision record against the list in src/findings.rs before approving it.
