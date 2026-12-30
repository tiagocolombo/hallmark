--------------------------- MODULE MergerAsync ---------------------------
(*
  Formal specification of Hallmark's asynchronous GitHub stack merge protocol
  (src/merger.rs, src/delivery.rs, src/event.rs).

  Models two shipped PRs sharing one base branch:
  - Write-ahead base reservation (`submitting`) before issuing the PUT.
  - Crash after GitHub accepts the PUT and before the UUID is journaled,
    followed by restart reconciliation reusing the existing request.
  - Polling (`polling`, `enqueued`), terminal failure / timeout clearing the
    base reservation atomically with the `merge_failed` hold, and `hall retry`.
  - Delivery-watch concurrency (`Deliver`, `WatchReopen`) fenced by `pending`.
  - External head push or retargeting preventing unsafe merges.
  - SafeGuard = TRUE models Hallmark's real guards.
  - SafeGuard = FALSE (MergerAsync.neg.cfg) drops the base-busy and pending
    fencing guards to prove the invariants catch concurrent base merges and
    premature reopens.
*)
EXTENDS Naturals, FiniteSets

CONSTANTS
    PRs,          \* e.g. {"p1", "p2"}
    SafeGuard     \* TRUE (guarded) or FALSE (unprotected)

PendingStates == {"none", "submitting", "polling", "enqueued"}
GhStates == {"idle", "active", "enqueued", "merged", "failed"}

VARIABLES
    pending,        \* [p \in PRs -> PendingStates]
    held,           \* [p \in PRs -> BOOLEAN] (merge_failed hold)
    merged,         \* [p \in PRs -> BOOLEAN] (pr_merged recorded)
    mergedCount,    \* [p \in PRs -> 0..2]
    delivered,      \* [p \in PRs -> BOOLEAN]
    reopened,       \* [p \in PRs -> BOOLEAN]
    ghState,        \* [p \in PRs -> GhStates]
    activeRequests, \* [p \in PRs -> 0..2]
    headChanged,    \* [p \in PRs -> BOOLEAN]
    retargeted      \* [p \in PRs -> BOOLEAN]

vars == <<pending, held, merged, mergedCount, delivered, reopened, ghState,
          activeRequests, headChanged, retargeted>>

BaseBusy ==
    \E q \in PRs : pending[q] # "none" \/ (merged[q] /\ ~delivered[q])

Init ==
    /\ pending = [p \in PRs |-> "none"]
    /\ held = [p \in PRs |-> FALSE]
    /\ merged = [p \in PRs |-> FALSE]
    /\ mergedCount = [p \in PRs |-> 0]
    /\ delivered = [p \in PRs |-> FALSE]
    /\ reopened = [p \in PRs |-> FALSE]
    /\ ghState = [p \in PRs |-> "idle"]
    /\ activeRequests = [p \in PRs |-> 0]
    /\ headChanged = [p \in PRs |-> FALSE]
    /\ retargeted = [p \in PRs |-> FALSE]

\* Persist write-ahead reservation (`submitting`) before issuing PUT merge-async.
ReserveAndSubmit(p) ==
    /\ pending[p] = "none"
    /\ ~held[p]
    /\ ~merged[p]
    /\ ~delivered[p]
    /\ ~reopened[p]
    /\ ghState[p] = "idle"
    /\ ~headChanged[p]
    /\ ~retargeted[p]
    /\ IF SafeGuard THEN ~BaseBusy ELSE TRUE
    /\ pending' = [pending EXCEPT ![p] = "submitting"]
    /\ UNCHANGED <<held, merged, mergedCount, delivered, reopened, ghState,
                   activeRequests, headChanged, retargeted>>

\* GitHub accepts PUT and daemon journals the UUID in the same pass.
GitHubAcceptsWithUuid(p) ==
    /\ pending[p] = "submitting"
    /\ ghState[p] = "idle"
    /\ activeRequests[p] < 2
    /\ ghState' = [ghState EXCEPT ![p] = "active"]
    /\ activeRequests' = [activeRequests EXCEPT ![p] = @ + 1]
    /\ pending' = [pending EXCEPT ![p] = "polling"]
    /\ UNCHANGED <<held, merged, mergedCount, delivered, reopened, headChanged, retargeted>>

\* GitHub accepts PUT, then daemon crashes before journaling the UUID.
\* The base stays reserved via `pending[p] = "submitting"`.
GitHubAcceptsCrashBeforeUuid(p) ==
    /\ pending[p] = "submitting"
    /\ ghState[p] = "idle"
    /\ activeRequests[p] < 2
    /\ ghState' = [ghState EXCEPT ![p] = "active"]
    /\ activeRequests' = [activeRequests EXCEPT ![p] = @ + 1]
    /\ UNCHANGED <<pending, held, merged, mergedCount, delivered, reopened,
                   headChanged, retargeted>>

\* After restart, reconciling `submitting` gets 409 with the existing UUID
\* and adopts it without creating a second GitHub request.
RestartReconcile(p) ==
    /\ pending[p] = "submitting"
    /\ ghState[p] = "active"
    /\ pending' = [pending EXCEPT ![p] = "polling"]
    /\ UNCHANGED <<held, merged, mergedCount, delivered, reopened, ghState,
                   activeRequests, headChanged, retargeted>>

\* GitHub transitions the request to `enqueued` (final for the UUID).
PollEnqueued(p) ==
    /\ pending[p] = "polling"
    /\ ghState[p] = "active"
    /\ ghState' = [ghState EXCEPT ![p] = "enqueued"]
    /\ pending' = [pending EXCEPT ![p] = "enqueued"]
    /\ UNCHANGED <<held, merged, mergedCount, delivered, reopened,
                   activeRequests, headChanged, retargeted>>

\* GitHub finishes merging the PR asynchronously before the merger polls it.
GitHubMerges(p) ==
    /\ ghState[p] \in {"active", "enqueued"}
    /\ ~headChanged[p]
    /\ ~retargeted[p]
    /\ ghState' = [ghState EXCEPT ![p] = "merged"]
    /\ activeRequests' = [activeRequests EXCEPT ![p] = 0]
    /\ UNCHANGED <<pending, held, merged, mergedCount, delivered, reopened,
                   headChanged, retargeted>>

\* GitHub reports the PR merged at the shipped head: record `pr_merged` once.
PollMerged(p) ==
    /\ (  (pending[p] \in {"polling", "enqueued"} /\ ghState[p] \in {"active", "enqueued"})
       \/ (pending[p] \in {"submitting", "polling", "enqueued"} /\ ghState[p] = "merged"))
    /\ ~headChanged[p]
    /\ ~retargeted[p]
    /\ mergedCount[p] < 2
    /\ ghState' = [ghState EXCEPT ![p] = "merged"]
    /\ merged' = [merged EXCEPT ![p] = TRUE]
    /\ mergedCount' = [mergedCount EXCEPT ![p] = @ + 1]
    /\ pending' = [pending EXCEPT ![p] = "none"]
    /\ activeRequests' = [activeRequests EXCEPT ![p] = 0]
    /\ UNCHANGED <<held, delivered, reopened, headChanged, retargeted>>

\* Definitive failure or timeout: hold `merge_failed` and atomically clear
\* `pending` so other PRs on the same base can proceed.
PollFailed(p) ==
    /\ pending[p] \in {"submitting", "polling", "enqueued"}
    /\ ghState[p] \in {"idle", "active", "enqueued"}
    /\ ~held[p]
    /\ held' = [held EXCEPT ![p] = TRUE]
    /\ pending' = [pending EXCEPT ![p] = "none"]
    /\ ghState' = [ghState EXCEPT ![p] = "failed"]
    /\ activeRequests' = [activeRequests EXCEPT ![p] = 0]
    /\ UNCHANGED <<merged, mergedCount, delivered, reopened, headChanged, retargeted>>

\* Human retries a `merge_failed` hold (`hall retry`).
Retry(p) ==
    /\ held[p]
    /\ ~delivered[p]
    /\ ~reopened[p]
    /\ held' = [held EXCEPT ![p] = FALSE]
    /\ ghState' = [ghState EXCEPT ![p] = "idle"]
    /\ UNCHANGED <<pending, merged, mergedCount, delivered, reopened,
                   activeRequests, headChanged, retargeted>>

\* Delivery watch records `delivered` when GitHub reports MERGED; fenced by `pending`.
Deliver(p) ==
    /\ ghState[p] = "merged"
    /\ ~delivered[p]
    /\ IF SafeGuard THEN pending[p] = "none" ELSE TRUE
    /\ delivered' = [delivered EXCEPT ![p] = TRUE]
    /\ UNCHANGED <<pending, held, merged, mergedCount, reopened, ghState,
                   activeRequests, headChanged, retargeted>>

\* Delivery watch reopens an open PR on feedback/conflict; fenced by `pending`.
WatchReopen(p) ==
    /\ ~merged[p]
    /\ ~delivered[p]
    /\ ~reopened[p]
    /\ IF SafeGuard THEN pending[p] = "none" ELSE TRUE
    /\ reopened' = [reopened EXCEPT ![p] = TRUE]
    /\ pending' = [pending EXCEPT ![p] = "none"]
    /\ UNCHANGED <<held, merged, mergedCount, delivered, ghState,
                   activeRequests, headChanged, retargeted>>

\* External actor pushes a new head or retargets the PR onto another branch.
ExternalHeadPush(p) ==
    /\ pending[p] = "none"
    /\ ~merged[p]
    /\ ~delivered[p]
    /\ ~reopened[p]
    /\ ~headChanged[p]
    /\ headChanged' = [headChanged EXCEPT ![p] = TRUE]
    /\ UNCHANGED <<pending, held, merged, mergedCount, delivered, reopened,
                   ghState, activeRequests, retargeted>>

ExternalRetarget(p) ==
    /\ pending[p] = "none"
    /\ ~merged[p]
    /\ ~delivered[p]
    /\ ~reopened[p]
    /\ ~retargeted[p]
    /\ retargeted' = [retargeted EXCEPT ![p] = TRUE]
    /\ UNCHANGED <<pending, held, merged, mergedCount, delivered, reopened,
                   ghState, activeRequests, headChanged>>

\* Terminal stutter once every PR is delivered, reopened, or drifted.
Done ==
    /\ \A p \in PRs :
        pending[p] = "none" /\ (delivered[p] \/ reopened[p] \/ headChanged[p] \/ retargeted[p])
    /\ UNCHANGED vars

Next ==
    \/ Done
    \/ \E p \in PRs :
        \/ ReserveAndSubmit(p)
        \/ GitHubAcceptsWithUuid(p)
        \/ GitHubAcceptsCrashBeforeUuid(p)
        \/ RestartReconcile(p)
        \/ PollEnqueued(p)
        \/ GitHubMerges(p)
        \/ PollMerged(p)
        \/ PollFailed(p)
        \/ Retry(p)
        \/ Deliver(p)
        \/ WatchReopen(p)
        \/ ExternalHeadPush(p)
        \/ ExternalRetarget(p)

Spec == Init /\ [][Next]_vars

\* --- Safety Invariants ---

TypeOK ==
    /\ pending \in [PRs -> PendingStates]
    /\ held \in [PRs -> BOOLEAN]
    /\ merged \in [PRs -> BOOLEAN]
    /\ mergedCount \in [PRs -> 0..2]
    /\ delivered \in [PRs -> BOOLEAN]
    /\ reopened \in [PRs -> BOOLEAN]
    /\ ghState \in [PRs -> GhStates]
    /\ activeRequests \in [PRs -> 0..2]
    /\ headChanged \in [PRs -> BOOLEAN]
    /\ retargeted \in [PRs -> BOOLEAN]

\* One shipped head never gets two `pr_merged` events.
AtMostOneMergedEvent ==
    \A p \in PRs : mergedCount[p] <= 1

\* One shipped head never has two asynchronous merge requests in progress.
AtMostOneActiveRequest ==
    \A p \in PRs : activeRequests[p] <= 1

\* At most one PR on a base is merging or awaiting delivery at a time.
SingleBaseMerge ==
    Cardinality({p \in PRs : pending[p] # "none" \/ (merged[p] /\ ~delivered[p])}) <= 1

\* Only the exact shipped head on the expected base can ever be credited as merged.
OnlyShippedHeadAndBaseMerge ==
    \A p \in PRs : merged[p] => (~headChanged[p] /\ ~retargeted[p])

\* A pending async merge is never discarded by a concurrent reopen.
NoReopenWhilePending ==
    \A p \in PRs :
        (pending[p] # "none" \/ ghState[p] \in {"active", "enqueued"}) => ~reopened[p]

\* Delivery watch never records `delivered` before the merger records `pr_merged`.
NoDeliverWhilePending ==
    \A p \in PRs : delivered[p] => (pending[p] = "none" /\ merged[p])

\* A terminal `merge_failed` hold never leaves the base reserved.
NoPendingOnHold ==
    \A p \in PRs : held[p] => (pending[p] = "none")

=============================================================================
