---
id: L-0407
kind: rule
scope: ["src/intake.rs"]
lens: security_tenancy
source: ["H-0109/F6", "H-0109/F16", "H-0109/F21"]
status: accepted
used: 0
---
# A Lead merge touching a security_review item must match every requested path against the security globs, treating a directory form like billing/ as that directory and refusing a parent directory such as src/.

A glob like billing/** does not match the bare directory name billing, and a parent directory of a security glob is not inside it, so both forms can pass a plain membership test. A security target merges only when every requested path is matched by the set, and an ordinary target over a security glob is refused for directory or broad requests. Check this by testing the billing/ form, the src/ form and the auth/ glob form against a target that touches the security path.
