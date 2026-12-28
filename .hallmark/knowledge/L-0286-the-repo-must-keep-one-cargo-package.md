---
id: L-0286
kind: rule
scope: ["Cargo.toml", "examples/**", "docs/images/tui-demo/**"]
lens: correctness
source: ["H-0086/F1"]
status: accepted
used: 0
---
# The repo must keep one Cargo package with binaries; a demo or seeder crate with its own src/main.rs breaks `cargo install --git` and `hall update`.

`cargo install --git` stops with 'multiple packages with binaries found' when the checkout holds a second package with a bin target. Demo tooling must live in the main package as an example (examples/*.rs) or in a directory without a Cargo.toml that declares a bin. Check that any new Cargo.toml or src/main.rs under docs/ or examples/ does not add a second binary package.
