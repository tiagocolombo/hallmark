---
id: L-0392
kind: map
scope: ["dist-workspace.toml", ".github/workflows/release.yml", "docs/decisions/0067-aarch64-macos-releases-on-macos-15.md"]
lens: repo_rules
source: ["H-0108"]
status: accepted
used: 0
---
# The aarch64-apple-darwin release runner is set by [dist.github-custom-runners] in dist-workspace.toml and read from dist plan at run time.

Changing which machine builds a release target is a dist-workspace.toml change, not an edit to release.yml, because the runner is taken from the dist plan when the workflow runs. The current mac release runner is macos-15, set by the custom runners table. When a GitHub runner label is retired, check that table and the ADR that records the choice, and confirm with dist plan that only the runner changes.
