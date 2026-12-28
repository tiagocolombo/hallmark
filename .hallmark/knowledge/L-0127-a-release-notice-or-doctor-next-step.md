---
id: L-0127
kind: rule
scope: ["src/commands/doctor.rs", "src/hooks.rs", "src/commands/update.rs"]
lens: correctness
source: ["H-0046/F1"]
status: accepted
used: 0
---
# A release notice or doctor next-step that recommends `hall update` must apply the same install-root refusal that `hall update` applies, not only compare versions.

`hall update` refuses installs under /nix/store, Homebrew's Cellar and target/ (the install_root checks in update.rs). The release notice in doctor.rs and the SessionStart text in hooks.rs only compare the cached release version with the installed one, so they point Nix and Homebrew users at a command that always fails. When a change touches release notices or doctor's next hints, check that the notice is suppressed or reworded for those install roots. A review can confirm this by reading available() and notice() for calls to the install_root checks.
