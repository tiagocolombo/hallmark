---
id: L-0093
kind: rule
scope: [".github/workflows/**", ".github/dependabot.yml"]
lens: security_tenancy
source: ["H-0037"]
status: accepted
used: 0
---
# Every GitHub Actions `uses:` reference in the workflows must be pinned to a full commit SHA, and checkout steps must set persist-credentials to false.

Supply-chain hardening was applied across the workflows in H-0037: actions are referenced by commit SHA rather than a mutable tag, and checkouts do not persist the token into the git config. A change that adds or edits a workflow step should keep both properties. To tell, look for a uses line with a tag or branch instead of a 40-character SHA, or a checkout without persist-credentials: false.
