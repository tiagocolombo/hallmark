---
id: L-0224
kind: decision
scope: []
source: ["H-0078"]
status: accepted
used: 0
---
# When the only finding left after a round is a one-line test change, the human had it fixed directly rather than sending it through another fixer round.

The human pulled the item back to development in place of another fixer round, because the remaining finding (a test that did not pin the summary-first pass) needed only a one-line change. Use this for similar cases: a mechanical test fix with no design question can be done directly, while findings that change behaviour still go through the fixer.
