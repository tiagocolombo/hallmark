---
id: L-0525
kind: rule
scope: ["src/shipper.rs"]
lens: correctness
source: ["H-0139/F2"]
status: accepted
used: 0
---
# A shipper fast-forward into a checkout must refuse to overwrite ignored files, passing the no-overwrite-ignore flag to git merge.

git merge --ff-only overwrites ignored files in the merge result by default, and the dirty check ignores untracked files, so the user's copy of an ignored file would be lost silently. A test should place an ignored file in the way and assert the hold, the unmoved base and the file's content. Reviewers should flag a merge into a user checkout that drops this flag.
