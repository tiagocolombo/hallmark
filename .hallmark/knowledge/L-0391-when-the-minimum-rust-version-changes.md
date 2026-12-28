---
id: L-0391
kind: rule
scope: ["Cargo.toml", "README.md", "CONTRIBUTING.md", "docs/**"]
lens: repo_rules
source: ["H-0107/F1"]
status: accepted
used: 0
---
# When the minimum Rust version changes, every doc page that states it must change in the same PR.

Raising rust-version in Cargo.toml, for example when a dependency bump needs a newer rustc, leaves the old number in published prose unless it is searched for. Check README.md, CONTRIBUTING.md, docs/install.md and docs/index.html, and search the checkout for the old version string, ignoring Cargo.lock. A stale page sends a reader on the old toolchain into a cargo refusal. It shows up as a grep hit for the old number outside the lockfile.
