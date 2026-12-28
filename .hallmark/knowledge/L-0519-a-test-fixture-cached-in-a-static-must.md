---
id: L-0519
kind: rule
scope: ["tests/common/mod.rs"]
lens: operability
source: ["H-0152/F3"]
status: accepted
used: 0
---
# A test fixture cached in a static must not own a temp directory, because Rust never drops statics.

A OnceLock static holding a tempfile TempDir leaves the directory behind after every test run, and the leak grows with each local and CI run. Cache the fixture's contents in memory and let the owning temp directory drop when the building closure ends. Check this whenever a shared test fixture is added to tests/common.
