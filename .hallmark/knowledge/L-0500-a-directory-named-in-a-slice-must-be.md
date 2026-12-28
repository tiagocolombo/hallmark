---
id: L-0500
kind: rule
scope: ["src/slices.rs", "src/intake.rs"]
lens: correctness
source: ["H-0133/F14"]
status: accepted
used: 0
---
# A directory named in a slice must be checked against a wildcard security rule as a directory, not only as a file path, so a mixed slice cannot slip through.

Still open at the end of the item. A slice naming a directory under a wildcard security rule is not treated as inside it when the rule has a wildcard in its directory part. A reviewer should check this case whenever security rules and slices change, and reopen this learning when it is fixed.
