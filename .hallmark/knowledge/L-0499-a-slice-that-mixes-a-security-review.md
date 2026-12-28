---
id: L-0499
kind: rule
scope: ["src/slices.rs"]
lens: security_tenancy
source: ["H-0133/F3", "H-0133/F10"]
status: accepted
used: 0
---
# A slice that mixes a security-review path with ordinary paths must be refused, and a wildcard rule must be read as matching only what it definitely matches.

Security checks on a plan's paths must run on every cut, not only on the decisions made before it. A glob with a double wildcard that reaches paths under an empty literal prefix must not make every ordinary path look protected. To tell the two apart, test an ordinary slice and a slice that really mixes, under the same wildcard rule.
