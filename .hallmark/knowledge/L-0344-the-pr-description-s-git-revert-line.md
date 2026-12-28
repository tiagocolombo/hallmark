---
id: L-0344
kind: rule
scope: ["src/shipper.rs"]
lens: operability
source: ["H-0097/F3", "H-0097/F6"]
status: accepted
used: 0
---
# The PR description's git revert line must always be printed, and any author-supplied revert steps must follow it without an order that puts them first.

An author's --revert text is a migration or config step that may need to run after the code is reverted, so it must not replace the plain git revert line. A test should pin the full How to revert body and fail if the line is dropped. Wording such as Then git revert, which puts the author's steps before the code revert, must not return; use a neutral phrase such as Also git revert.
