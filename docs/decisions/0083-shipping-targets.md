# 0083. Shipping targets: local or GitHub

Status: Accepted, 2026-11-28. Amends 0010, 0045, 0048. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 10).

## Context

Shipping means a PR on GitHub. Delivery, the merger, the CI watch and the
reverts worker all assume `gh` and a remote. Someone starting from an idea
on their own machine has neither, and shouldn't need either to see their
first story merged.

## Decision

Shipping has a target, `local` or `github`, set per project (ADR 0080).

- **Local.** A hallmarked commit is merged into the base on the machine,
  fast-forward or with a merge commit when the base moved, and only when its
  hallmark note verifies, as the push gate checks it (ADR 0045). Delivery,
  the merger, the CI watch and the reverts worker stay idle, and no `gh` is
  needed. When the base is checked out in the main worktree, the merge
  updates it only if that worktree is clean. Otherwise the issue waits, with
  a notice naming the files in the way. Recorded as
  `merged_locally { sha, base }`.
- **GitHub.** As today.
- **`hall connect github [--create private|public] [--repo owner/name]
  [--protect]`:**
  - signs in with `gh auth login --web` (the page shows the one-time code);
  - creates or links the repository and pushes the base;
  - switches `ship`, `update`, `review_comment` and `merge` to their GitHub
    defaults, and turns delivery on.

  *Save to GitHub* in the web app does the same and always asks first.
- **The `hallmark` status.** On GitHub, hall posts a `hallmark` commit
  status on every hallmarked SHA. `--protect`, which is offered and never
  silent, makes it a required check on the base with branch protection. A
  push that skipped the hooks (ADR 0079) then still can't merge
  unhallmarked work.

## Consequences

- The first accepted story needs no GitHub account. Going to GitHub later is
  one command, or one button.
- Local projects get no CI watch and no revert signal (ADR 0061) until they
  connect. The gates and the review carry the weight.
- The required `hallmark` check makes ADR 0010's final control concrete and
  the same for every harness.
- Existing repositories migrate with target `github`, and nothing changes
  for them.
