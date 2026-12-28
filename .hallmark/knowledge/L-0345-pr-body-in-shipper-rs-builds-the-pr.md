---
id: L-0345
kind: map
scope: ["src/shipper.rs", "docs/decisions/0057-testing-and-how-to-revert-in-the-pr.md"]
source: ["H-0097"]
status: accepted
used: 0
---
# pr_body in shipper.rs builds the PR description as What, Why, How, then Testing and How to revert, with Testing taken from propose-ready and the last passing checks.

Testing lists the gates that passed on the shipped commit, read from the journal's last passing checks event, and the author's --tested text is printed in front of that list. How to revert is the author's --revert text, if any, followed by the plain git revert line on the effective base. Findings, fixes and check durations stay in the review comment, not the description. ADR 0057 amends ADR 0039 and is the record for these sections.
