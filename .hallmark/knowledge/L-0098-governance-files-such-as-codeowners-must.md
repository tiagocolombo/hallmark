---
id: L-0098
kind: rule
scope: [".github/CODEOWNERS"]
lens: repo_rules
source: ["H-0040/F2"]
status: accepted
used: 0
---
# Governance files such as CODEOWNERS must not ride along on a feature branch whose request does not mention them; land them as their own change.

A CODEOWNERS change alters who must approve every future PR, so hiding it in a feature PR changes review policy without the reviewer or the summary noticing. When a branch contains a diff under .github that the request and the summary do not describe, flag it and ask for it to be split out. The check is whether the diff under .github/CODEOWNERS matches a request that names governance changes.
