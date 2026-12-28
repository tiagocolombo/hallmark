---
id: L-0066
kind: rule
scope: ["src/delivery.rs"]
lens: security_tenancy
source: ["H-0028/F1"]
status: accepted
used: 0
---
# Only PR comments from OWNER, MEMBER or COLLABORATOR authors may start a headless run, and a comment with no author association must be dropped.

On a public repo any GitHub user can comment on a Hallmark PR, and a comment's text would otherwise become a prompt that edits and runs code. The author association comes from the PR view and from the REST line comments, so a missing value means the comment is untrusted and is skipped. The run prompt must also treat comment text as untrusted input.
