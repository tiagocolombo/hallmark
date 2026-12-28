---
id: L-0223
kind: rule
scope: ["docs/decisions/**"]
lens: repo_rules
source: ["H-0078/F6", "H-0099/F6", "H-0105/F9", "H-0114/F2", "H-0117/F2", "H-0119/F2", "H-0122/F1"]
status: accepted
used: 0
---
# An ADR that amends or supersedes another must add a pointer to the amended record's own Status line, including when it is superseded only in part.

The index row naming the amending ADR is not enough: the old record's Status line must name it too, so a reader who opens the record by link or number sees the change. In H-0122 about twenty old records had index rows updated but no Status pointer, and a partial supersession (0006 by 0078) was missed. When reviewing a docs/decisions change, open each amended record and check its Status line rather than trusting the index.
