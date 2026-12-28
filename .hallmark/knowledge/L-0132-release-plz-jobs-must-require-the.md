---
id: L-0132
kind: rule
scope: [".github/workflows/release-plz.yml"]
lens: security_tenancy
source: ["H-0050"]
status: accepted
used: 0
---
# release-plz jobs must require the RELEASE_PLZ_TOKEN secret and must not fall back to GITHUB_TOKEN, because GITHUB_TOKEN cannot open the release PR or create v* tags here.

The repo's setting blocks GITHUB_TOKEN from opening pull requests, and the 'Protect release tags' ruleset lets only admins create v* tags. So a fallback to GITHUB_TOKEN silently produces no release PR or no tag. Each release-plz job should fail early with an actionable ::error when the secret is missing. To check a change, confirm no step reads GITHUB_TOKEN as the release-plz token and that the missing-secret guard runs before the release-plz step.
