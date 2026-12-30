# 0113. Self-healing headless workers and engine failover

Status: Accepted, 2026-12-29. Amends 0014, 0019, 0030, 0084, 0103, 0105, and 0112.

## Context

Unattended workers (Builder, fixer, Delivery) and multi-engine failover could
still wedge on transient local or engine failures that need no human decision:

- A Delivery run (`rebase`, `feedback`, `ci_fix`) interrupted mid-rebase had its
  rebase aborted, with whatever a person had resolved in it since, and no diff
  of it in the item journal.
- An aborted headless writer run (`PERMISSION_DENIED`, launch/harness/sandbox
  error or unreadable output) that left partial uncommitted edits blocked the
  failover, so a working engine waited for a broken one.
- Harness, sandbox, and permission errors had no per-engine backoff, so every
  tick kept spawning a broken engine or burned the item's two-failure hold
  limit when another engine was merely cooling down.
- Recoverable infra/engine holds stayed held forever even after a cooldown
  elapsed, a fallback engine became available, or the daemon restarted on a
  newer `hall` version.
- A missing worktree directory on disk held the item even when its branch still
  existed in Git.

## Decision

1. **Delivery finishes what an interrupted run left.** Hall archives a unified
   diff under `items/<id>/recovery/<stamp>-<seq>-<action>.diff` with a
   `worktree_recovered` journal event, and the next run goes on from the edits
   (ADR 0105). A rebase still in progress is finished too, not aborted: when
   Hall died, nothing tells the run's resolutions from those a person made
   since. The run is told to keep them, and if it fails the rebase stays as it
   is. A rebase no run left, and a file that changed after the run ended, are a
   person's and hold the item. New files are named in the archive but not copied,
   since one may be a `.env` whose ignore rule is gone, and the same leftovers
   are archived once, however often a tick finds them.
2. **A failover undoes nothing.** The next engine goes on from the commits and
   uncommitted edits it finds, as it already did after a rate limit, and its
   prompt names the uncommitted files. For the Builder, Hall unstages them when
   the next engine's work is committed by Hall, which needs a clean index.
3. **Engine, harness, sandbox, and permission errors use per-engine backoff.**
   Launch, harness, sandbox, and permission errors place the failing engine on
   bounded exponential backoff (`5m`, `15m`, `30m`, capped at `60m`) in
   `engine-limits.json`, skipped without spawning its CLI until the cooldown
   expires (or a newer `hall` version clears stale backoffs). Failing over to a
   succeeding fallback records zero item `run_failed` events; only when no
   engine succeeds and none is merely cooling down does the item record a
   failure. An engine that failed in the same run isn't one to wait for, so a second
   model on it doesn't hide the failure. Waiting for an engine in backoff makes
   only that role's work in that repository wait. The daemon-wide pause is for
   plan limits, which belong to the account. A blocked gate (ADR 0103) is no exception: while another engine
   cools down the item waits, and the refusal is the backoff's reason. Failures
   are counted, and the engines' state is read again before each launch, in the
   shared file, so a run doesn't start an engine that another run just found
   broken.
4. **Recoverable vs human-decision holds.** `Held` events record whether the
   hold is recoverable (`recoverable: Some(true)` for non-budget infra/engine
   `run_failed` holds) alongside the recording `hall` version, the role
   that failed and its fallback engines already available at hold time. An older
   hold without these is released only when its reason is an engine's failure. A writer that ran and reported it
   can't finish is not an engine failure: that hold waits for a person. Other human-decision holds (escalations,
   budget caps including per-run USD caps, repeated semantic conflicts,
   `lit`/approval holds, `checks` holds, PR feedback/CI holds, and human
   worktree edits) are never auto-released. In `watchman::tick`, recoverable
   holds auto-release inside per-item journal transactions (`Hall::transact`)
   with bounded backoff (`5m`, `15m`, `30m`, capped at 3 consecutive
   auto-releases) when:
   - the cooldown has elapsed (`elapsed >= cooldown`; `elapsed < cooldown`
     stays held),
   - a configured fallback engine becomes newly available, or
   - the daemon restarts on a newer `hall` version.
5. **Missing worktree recreation.** In fixer, Builder, and Delivery, if an
   item's worktree directory is missing on disk while `item.branch` still exists
   in Git, the worker prunes stale worktree metadata and recreates the worktree
   checked out at `item.branch` under the item's lease and repo lock, records
   `worktree_recovered` (`recreated`), and proceeds without holding. If the
   branch does not exist in Git, no new branch is created and the item is held.
6. **Zero-token and concurrency invariants.** Worktree checks, missing-worktree
   recreation, engine-backoff checks, and hold auto-release evaluation spawn no
   models and spend no tokens. Worktree recreation and hold auto-release run
   under the item's lease, repo lock, or journal transaction, so two workers
   never recreate the same worktree or release the same hold twice.
7. **An engine starts only under its run's own claim.** Before each engine,
   under the one lock every claim takes, Hall checks that the claim is live and
   gives it more time than the engine may take, whatever the role's `timeout`.
   When the claim is over, nothing starts. While an engine works, it is stopped
   once the claim is gone or another's. For a fixer, its own `hall fixed` ends
   the claim, which isn't a take-over. Each claim has a random ID, since one
   worker can claim an item twice and a clock can give two claims the same
   time, and a worker that is done ends only the claim it took.
   `specs/FailoverClaim.tla` models this. Its `.neg` configurations show what
   breaks without the check, with the holder's name alone, without the lock,
   and when a worker ends its holder's claim. A test in `src/lease.rs` runs
   random histories of the same actions on the real lease file and checks the
   same invariants.

## Rejected: rolling the worktree back

An earlier version restored the worktree to its state before the failed run, so
that the next engine started clean. It had to infer whose a change was from the
difference before and after. That took a person's edit made during the run for
the engine's, and an ignored `.env` for a new file once the engine had changed
`.gitignore`. It is safe only when each engine works in a copy of its own, which
is a separate item.

## Consequences

- The next engine can meet half-made edits. It is told which files they are,
  and to undo only what is wrong.
- What a person writes in an item's worktree while a run is on may be committed
  with the run's work, as before (ADR 0105). It is never lost.
