---
id: L-0119
kind: rule
scope: ["docs/decisions/**"]
lens: repo_rules
source: ["H-0044/F1", "H-0070/F5"]
status: accepted
used: 0
---
# Amending an accepted ADR must add a new record as docs/decisions/README.md says, not rewrite the old record's Status line or body, except that a dated 'superseded in part' note on one stale line is the accepted form when CLAUDE.md allows marking superseded and ADR 0023 shows the form.

The decisions README says to change a decision by adding a new record, and the earlier amendment of 0002 by 0033 left 0002 untouched. H-0070 accepted a narrower edit: a dated 'superseded in part' note placed on the stale line of an accepted ADR, linking to the current doc, with no new ADR, because CLAUDE.md permits marking an old ADR superseded and ADR 0023 uses that form. Check whether a change to an accepted ADR is a new record, a dated superseded-in-part note, or a rewrite of its body; only the last is a finding.
