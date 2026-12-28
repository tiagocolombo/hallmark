---
id: L-0115
kind: false-positive
scope: ["src/commands/wizard.rs"]
lens: repo_rules
source: ["H-0038/F12"]
status: accepted
used: 0
---
# Do not add maintainer-private tool names such as rig to wizard or setup examples; the request asked for those hints to be removed, so a reappearance is a finding.

H-0038 asked for the rig and dev-specific hints to be removed from setup. The wizard's example prefix for a gate wrapper still said `rig run --`, which public users do not have. Examples in wizard and setup text should name generic wrappers that appear in the docs, such as nix develop, devbox run or mise exec. Flag a private tool name in these strings as a finding.
