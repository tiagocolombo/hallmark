---
id: L-0155
kind: rule
scope: [".github/workflows/release-plz.yml"]
lens: correctness
source: ["H-0060/F1"]
status: accepted
used: 0
---
# release-plz.yml must serialize whole workflow runs in one workflow-level concurrency group, so a queued run's release job cannot tag after a later run's release-pr job has started.

The release-pr job builds from main's tip and admin-merges the release PR it opens, so any overlap between runs can merge a release PR built from an outdated commit before the earlier version is tagged. A concurrency group scoped only to the release-pr job lets a queued run's release job tag out of order. Check that the group sits at workflow level and that the release-pr checkout uses main's current head. Round 2 of H-0060 confirmed this fix; a release PR whose base is not main's head must not be admin-merged.
