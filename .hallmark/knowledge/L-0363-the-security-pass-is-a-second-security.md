---
id: L-0363
kind: map
scope: ["src/assayer/security.rs", "src/assayer/review.rs"]
lens: first_principles
source: ["H-0104"]
status: accepted
used: 0
---
# The security pass is a second, security-only reviewer run after the main review on security_review paths, and its new findings join that round's verdict.

security::run selects changed files under the base's security_review globs, runs the reviewer as role security with only the security_tenancy lens at max effort, and merges new findings and summary into the verdict. review.rs records a security_pass event after the verdict, and the pass is shown the reviewer's findings so duplicates at the same place can be skipped. Read the pass with review.rs's early returns in mind, since a stopped pass ends the round without a verdict.
