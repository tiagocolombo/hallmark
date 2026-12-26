# 0091. The sweeper can move the branches of finished items out of `git branch`

Status: Accepted, 2026-12-07. Amends 0040 (sweep finished worktrees).

## Context

ADR 0040 made the sweeper remove the worktree of each finished item and keep
its branch, "so `hall adopt` or `git worktree add` can bring the worktree
back". `hall drop` and `hall merge` keep the branch too. Nothing removes these
branches later, so `git branch` gets one more for every item, for the life of
the clone. After a few hundred items, `git branch`, shell completion and the
branch pickers in editors show mostly finished work.

Deleting them is not safe:
- With squash merges the item's commits are not in the base. Once GitHub
  deletes the merged branch and a fetch prunes it, the local branch is the
  only ref that keeps them, and `git gc` then removes them.
- The diff views (`GET /api/diff`, the terminal app's `d`) run
  `git diff <base>...<commit>`, and fail without the commit. The librarian's
  digest reads the same range. `hall eval` (ADR 0065) checks out the commit
  the first review saw. The hallmark is a note on a commit.
- A dropped item's branch can be the only copy of that work.
- `git branch -d` refuses a squash-merged branch once its upstream is gone,
  and `git branch -D` doesn't tie the delete to a commit anything saved.

## Decision

- **A setting, off by default.** `sweep_branches = true` (top level, a bool,
  like `auto_ready`) turns it on. With the default nothing changes.
- **The branch moves to a ref of its own:** `refs/heads/<branch>` becomes
  `refs/hallmark/items/<id>`, as GitHub keeps `refs/pull/<n>/head`. It is
  outside `refs/heads/`, so `git branch` and `git push --all` don't see it,
  and it keeps the commits.
- **Which items.** An item that is over: closed with nothing for the Delivery
  office to watch (its PR merged or closed, or it shipped with no PR), dropped,
  or a part merged into its parent. Dropped items and parts are included
  because nothing else ever removes their branches, and the ref keeps their
  work.
- **Guards.** Only a branch Hallmark made (`adopted: false`): an adopted
  branch is the user's, as an adopted checkout is in ADR 0040. Never a branch
  a worktree has checked out: that covers a dirty worktree the sweeper kept
  and `--keep-worktree`. Never a name an open item, or one whose PR is still
  open, uses as its branch or its base: the base covers a follow-up stacked
  on the branch, which the shipper rebases from `refs/heads/<base>`. Never the
  configured base or the item's own base. Never a branch a later item took
  over (`hall adopt` on the same branch): the last item on a name owns it.
- **Once.** The move is recorded as `branch_swept { branch, to, sha }` in the
  item's journal, and folds into `Item.branch_ref`. An item with a
  `branch_ref` is not swept again, so a branch the user brings back stays
  theirs. `reopened` clears it.
- **One branch per tick,** as ADR 0040 does one worktree. The item whose
  worktree that tick removed goes first, so `worktree_removed` and
  `branch_swept` land in the same pass and its Gazette page is reprinted
  once. With no worktree removed, the oldest due item goes. That is also the
  migration: branches of items that ended before the setting was on go one a
  pass.
- **A compare-and-swap.** The sweeper reads the branch's commit, sets the
  ref to it, then deletes the branch with `git update-ref -d
  refs/heads/<branch> <commit>`, which refuses if the branch moved, and
  removes its `branch.<name>` config. A failure is said once in the live log
  and tried again after half an hour, as a kept worktree is. If hall stops
  after the delete and before the journal, the next pass finds the ref
  without the branch and records the event.
- **Readers fall back to the ref.** The diff views read the frozen commit,
  then `branch_ref`, then the branch. The librarian reads `branch_ref`, then
  the branch. `hall status` shows `branch_ref`. When `hall adopt --pr` needs
  a worktree for a swept item, its first `next` step is
  `git branch <branch> <branch_ref>`, which keeps ADR 0040's way back.

## Consequences

- `git branch` lists only work in progress. The commits, the diff views, the
  digest, `hall eval` and the hallmark note keep working.
- `git for-each-ref refs/hallmark/items` lists the moved branches.
  `git log --all` and clients that show every ref still show their commits,
  and `git push --mirror` sends the refs. They are local to the clone, as the
  branches were.
- One more event for each finished item: one more Gazette reprint for items
  that ended before the setting was on, and with `[library] commit = true`
  those pages go into the next records item. New items don't pay this, since
  both events land in one pass.
- The pass costs a filter on the index when nothing is due, and one
  `git for-each-ref` (and `git worktree list` when a branch is a candidate)
  when something is.
