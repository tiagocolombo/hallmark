---
id: L-0230
kind: rule
scope: ["Cargo.lock", "Cargo.toml", "audit.toml", ".cargo/audit.toml"]
lens: security_tenancy
source: ["H-0081", "H-0121/F1"]
status: accepted
used: 0
---
# A cargo audit advisory must be cleared by bumping only the crates it names, not by a blanket cargo update.

Update the crate that pins the vulnerable dependency with a targeted cargo update -p, and check the lockfile diff for transitive crates that changed for no advisory's sake. A blanket update can silently swap a transitive backend, such as ring for aws-lc-rs under rustls, which adds C build steps and changes what the notification channels use. An audit.toml ignore is allowed only when no fixed version exists.
