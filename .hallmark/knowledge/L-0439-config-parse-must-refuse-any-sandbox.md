---
id: L-0439
kind: rule
scope: ["src/config.rs", "tests/config.rs"]
lens: security_tenancy
source: ["H-0118/F11"]
status: accepted
used: 0
---
# Config::parse must refuse any sandbox allow_read entry that equals, contains or lies inside a deny_read path, because the sandbox does not guarantee deny_read wins inside an allowed path.

Compare both lists after expanding ~ and canonicalizing each side, so a symlink or a home-relative spelling cannot hide an overlap. Nothing in the sandbox was verified to keep a denied file unreadable inside an allowed directory, so the refusal is the enforcement, not the help text. A test must fail when the overlap check is deleted, and a help text or doc that says deny_read still wins inside allow_read is a finding.
