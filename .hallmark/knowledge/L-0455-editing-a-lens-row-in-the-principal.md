---
id: L-0455
kind: rule
scope: ["plugin/skills/principal-review/SKILL.md"]
lens: repo_rules
source: ["H-0129/F1"]
status: accepted
used: 0
---
# Editing a lens row in the principal-review skill must keep that row's existing typical-blocker examples and add new ones beside them.

The lens table in the principal-review skill gives each lens typical blockers that the reviewer uses to judge severity. When a change adds a case to a row, such as the cost cases added to the operability row, it must not overwrite an existing example like the retry that gives up without logging. Check the diff of the row: every example that was there before should still be there unless the request asked for its removal. The same wording also appears in docs/design.html, so compare with it.
