---
id: L-0482
kind: rule
scope: ["src/cli.rs", "src/web/**"]
lens: security_tenancy
source: ["H-0130/F2"]
status: accepted
used: 0
---
# A web allowlist arm for a multi-action command must match the named actions, not any action, and a test must refuse the others.

An arm like action.is_some() on the plan command lets every future action through the web without review. Matching on the specific action, such as apply, keeps new actions closed until someone opts them in. Check with a test that posts another plan action through the web path and expects a refusal.
