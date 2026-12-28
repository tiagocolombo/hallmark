---
id: L-0304
kind: rule
scope: ["src/web/**", "src/cli.rs", "tests/web*.rs"]
lens: evidence
source: ["H-0087/F9"]
status: accepted
used: 0
---
# Each refused flag spelling in the web's update allowlist needs its own test, because a refusal that matches one spelling passes with the others open.

The web refuses update --branch, update --source=<url> and update --source <url> so the page cannot install hall from another branch. A test that only tries one form passes when the rule is weakened to check a different form, so the page could still install from a branch. Require a test that tries every spelling the refusal must catch, and one that confirms the allowed forms still run. Falsify it by narrowing the refusal to a single spelling and checking that a test fails.
