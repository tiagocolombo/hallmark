---
id: L-0013
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0004/F6", "H-0097/F2"]
status: accepted
used: 0
---
# When a stacked follow-up's parent PR has merged, every text that names the target branch must use ship()'s effective base, not item.base.

ship() switches its local base to the configured base once the parent PR is MERGED, but item.base still holds the parent's branch. Any text built from the base after that switch, such as the How to revert git revert line in the PR description, must receive the effective base passed into pr_body. A test should cover the merged-parent case and check that the named branch matches the one the PR opens against.
