---
id: L-0378
kind: rule
scope: ["src/merger.rs"]
lens: security_tenancy
source: ["H-0103/F3", "H-0103/F4", "H-0103/F6"]
status: accepted
used: 0
---
# Approvals count toward a risk tier only from owners, members or collaborators, and only for the current head commit.

On a public repository anyone can submit an approving review, so the merger must ignore accounts without an owner, member or collaborator association. An approving review also counts only when its commit is the pull request's current head, so an approval of an earlier version does not carry over after a fix is pushed. Dismissed approvals never count. Test this with a stranger's approval and an approval on a stale head, since each would pass a merge under a looser check.
