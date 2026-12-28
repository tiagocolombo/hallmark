---
id: L-0072
kind: rule
scope: ["tests/delivery.rs"]
lens: evidence
source: ["H-0028/F9"]
status: accepted
used: 0
---
# A test of one comment filter must give its fixtures an author association that passes the trust filter, so the test fails only when its own filter is removed.

If fixtures lack the association, the trust filter drops them first and deleting the time or own-comment filter still passes. Each fixture should be an OWNER, MEMBER or COLLABORATOR comment that only the tested filter removes. The assertion should pin the count of addressed comments so a removed filter changes it.
