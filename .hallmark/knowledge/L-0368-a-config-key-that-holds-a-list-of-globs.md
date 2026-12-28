---
id: L-0368
kind: rule
scope: ["src/config.rs"]
lens: operability
source: ["H-0104/F7"]
status: accepted
used: 0
---
# A config key that holds a list of globs must refuse any glob that does not build when the config is parsed.

The glob builder drops an unbuildable pattern silently, so a typo in a path list such as security_review turns that feature off with no warning. Validate each entry with the same builder options the matcher uses, and test that a bad glob is refused at load.
