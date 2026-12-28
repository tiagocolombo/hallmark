---
id: L-0521
kind: rule
scope: [".github/workflows/ci.yml", "Cargo.toml"]
lens: correctness
source: ["H-0153/F1"]
status: accepted
used: 0
---
# When CI splits the test suite into named parts, every test target must be named by a part, or a new target silently runs on no OS.

The Windows parts of ci.yml name their test targets with --test flags, so a new [[test]] entry in Cargo.toml runs on Linux and macOS through --all-targets but on Windows only if a part names it. Check that each target in Cargo.toml appears in some Windows part, or that a part runs everything it does not exclude. Confirm the exemption list in the test that checks every test file is in a program is updated along with the split.
