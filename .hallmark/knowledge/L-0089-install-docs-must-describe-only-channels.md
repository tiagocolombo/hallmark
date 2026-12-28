---
id: L-0089
kind: rule
scope: ["README.md", "docs/install.md"]
lens: correctness
source: ["H-0035/F1", "H-0035/F2"]
status: accepted
used: 0
---
# Install docs must describe only channels that are actually published, and prebuilt target lists must match dist-workspace.toml.

Before a README or install doc names a release URL, a curl or PowerShell installer, or a Homebrew tap, check that a tag or release exists and that the channel is live; ADR 0023 says nothing has been tagged or published yet. Otherwise the doc must lead with a source install such as cargo install --git with --locked, and say prebuilt binaries arrive once a release is published. When a doc lists prebuilt platforms, compare it with the targets in dist-workspace.toml (currently aarch64 and x86_64 glibc, and x86_64 musl only), not with a generic 'glibc and musl' claim. This was flagged in round 1 and fixed in round 2.
