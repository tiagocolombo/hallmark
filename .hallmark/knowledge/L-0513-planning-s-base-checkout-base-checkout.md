---
id: L-0513
kind: map
scope: ["src/assayer/mod.rs", "src/intake.rs"]
source: ["H-0136"]
status: accepted
used: 0
---
# Planning's base checkout: base_checkout uses the main checkout when it is clean at base, else one kept per-repo copy under assay_dir.

base_checkout in assayer/mod.rs returns the main checkout when it is exactly the base commit with nothing uncommitted. Otherwise it keeps one <repo>-assay-base copy under assay_dir, moved only when the base has moved, and holds a shared lock while planning reads it. intake.rs uses it for the Product Manager and Lead runs and for the repository map, and falls back to the main checkout with a note when the copy cannot be made.
