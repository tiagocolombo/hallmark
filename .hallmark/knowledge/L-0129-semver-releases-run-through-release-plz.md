---
id: L-0129
kind: map
scope: ["release-plz.toml", ".github/workflows/release-plz.yml", ".github/workflows/pr-title.yml", "src/conventional.rs", "src/shipper.rs"]
source: ["H-0046", "H-0060"]
status: accepted
used: 0
---
# Semver releases run through release-plz, which reads versions from git tags (git_only) and admin-merges its release PR on each merge to main, so every merge tags vX.Y.Z; a CI check on PR titles and the shipper's conventional type still gate the version bump.

Since H-0060, release-plz no longer keeps a release PR open for a human to merge: the workflow merges the release PR it opens as soon as it opens, so each merge to main gets a tag, and dist then publishes the GitHub Release. release.yml became a manual, tag-checked workflow_dispatch. Version numbers come from git tags, not from Cargo.toml history. Reviews of release changes should check the concurrency and base-head rules in the release-plz workflow, not just the title and type checks.
