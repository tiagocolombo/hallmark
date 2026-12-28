--------------------------- MODULE HallmarkLoop ---------------------------
(*
  Formal specification of Hallmark's item lifecycle, worker leases, and
  commit-bound hallmark approval (ADR 0004, ADR 0014, ADR 0097).

  Models src/state.rs, src/lease.rs, src/assayer/checks.rs, and src/shipper.rs:
  - Workers claim a lease before running Checks, Review, Fixing, or Ship.
  - A lease can expire while a worker is still in flight (slow check/model run).
  - A second worker or a human PullBack can act concurrently.
  - SafeGuard = TRUE models Hallmark's real transact() fencing check:
      cur.state == expected /\ cur.round == claimed_round /\ cur.sha == claimed_sha
  - SafeGuard = FALSE (HallmarkLoop.neg.cfg) removes that fencing guard to prove
    the invariants catch stale writes and unreviewed commits shipping.
*)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Workers,      \* e.g. {"w1", "w2"}
    MaxRound,     \* e.g. 2
    MaxRejects,   \* e.g. 2
    SafeGuard     \* TRUE (guarded transact) or FALSE (unprotected stale write)

States == {"Development", "Checks", "Review", "Fixing", "Hallmarked", "Escalated", "Closed", "Dropped"}
None == "none"

VARIABLES
    state,          \* current item state
    round,          \* current review round (0..MaxRound)
    sha,            \* current commit version (1..MaxRound+1)
    hallmarkSha,    \* SHA that holds a valid refs/notes/hallmark, or 0
    rejects,        \* consecutive rejected reviews
    leaseHolder,    \* worker currently holding live lease, or None
    inflight,       \* [w \in Workers -> [phase, round, sha]]
    shippedCount,   \* how many times a PR was shipped
    shippedSha      \* last shipped SHA (0 if none)

vars == <<state, round, sha, hallmarkSha, rejects, leaseHolder, inflight, shippedCount, shippedSha>>

IdleWork == [phase |-> None, round |-> 0, sha |-> 0]

Init ==
    /\ state = "Development"
    /\ round = 0
    /\ sha = 1
    /\ hallmarkSha = 0
    /\ rejects = 0
    /\ leaseHolder = None
    /\ inflight = [w \in Workers |-> IdleWork]
    /\ shippedCount = 0
    /\ shippedSha = 0

\* Human sends item to review (`hall ready`): freezes current sha, starts next round.
Ready ==
    /\ state = "Development"
    /\ round < MaxRound
    /\ state' = "Checks"
    /\ round' = round + 1
    /\ hallmarkSha' = 0
    /\ UNCHANGED <<sha, rejects, leaseHolder, inflight, shippedCount, shippedSha>>

\* Human pulls item back (`hall pull-back`) from any live in-loop state and edits (new sha).
PullBack ==
    /\ state \in {"Checks", "Review", "Fixing", "Hallmarked", "Escalated"}
    /\ sha < MaxRound + 1
    /\ state' = "Development"
    /\ sha' = sha + 1
    /\ hallmarkSha' = 0
    /\ leaseHolder' = None
    /\ UNCHANGED <<round, rejects, inflight, shippedCount, shippedSha>>

\* Worker claims lease for current phase (Checks, Review, Fixing, or Hallmarked->Ship).
Claim(w) ==
    /\ leaseHolder = None
    /\ inflight[w].phase = None
    /\ state \in {"Checks", "Review", "Fixing", "Hallmarked"}
    /\ leaseHolder' = w
    /\ inflight' = [inflight EXCEPT ![w] = [phase |-> state, round |-> round, sha |-> sha]]
    /\ UNCHANGED <<state, round, sha, hallmarkSha, rejects, shippedCount, shippedSha>>

\* Lease expires while worker w is still running its slow command/model call.
ExpireLease(w) ==
    /\ leaseHolder = w
    /\ leaseHolder' = None
    /\ UNCHANGED <<state, round, sha, hallmarkSha, rejects, inflight, shippedCount, shippedSha>>

\* Worker finishes Checks (pass -> Review).
FinishChecksPass(w) ==
    /\ inflight[w].phase = "Checks"
    /\ IF SafeGuard
       THEN /\ state = "Checks"
            /\ round = inflight[w].round
            /\ sha = inflight[w].sha
            /\ state' = "Review"
       ELSE /\ state' = "Review"
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<round, sha, hallmarkSha, rejects, shippedCount, shippedSha>>

\* Worker finishes Checks (fail -> Fixing).
FinishChecksFail(w) ==
    /\ inflight[w].phase = "Checks"
    /\ IF SafeGuard
       THEN /\ state = "Checks"
            /\ round = inflight[w].round
            /\ sha = inflight[w].sha
            /\ state' = "Fixing"
       ELSE /\ state' = "Fixing"
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<round, sha, hallmarkSha, rejects, shippedCount, shippedSha>>

\* Worker finishes Review (Approve -> strikes hallmark on exact SHA).
FinishReviewApprove(w) ==
    /\ inflight[w].phase = "Review"
    /\ IF SafeGuard
       THEN /\ state = "Review"
            /\ round = inflight[w].round
            /\ sha = inflight[w].sha
            /\ state' = "Hallmarked"
            /\ hallmarkSha' = inflight[w].sha
       ELSE /\ state' = "Hallmarked"
            /\ hallmarkSha' = inflight[w].sha
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<round, sha, rejects, shippedCount, shippedSha>>

\* Worker finishes Review (RequestChanges -> Fixing or Escalated).
FinishReviewReject(w) ==
    /\ inflight[w].phase = "Review"
    /\ IF SafeGuard
       THEN /\ state = "Review"
            /\ round = inflight[w].round
            /\ sha = inflight[w].sha
       ELSE TRUE
    /\ IF rejects + 1 >= MaxRejects
       THEN /\ state' = "Escalated"
            /\ rejects' = rejects + 1
       ELSE /\ state' = "Fixing"
            /\ rejects' = rejects + 1
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<round, sha, hallmarkSha, shippedCount, shippedSha>>

\* Fixer commits a fix and resubmits to Checks.
FinishFix(w) ==
    /\ inflight[w].phase = "Fixing"
    /\ round < MaxRound
    /\ sha < MaxRound + 1
    /\ IF SafeGuard
       THEN /\ state = "Fixing"
            /\ round = inflight[w].round
            /\ sha = inflight[w].sha
       ELSE TRUE
    /\ state' = "Checks"
    /\ round' = round + 1
    /\ sha' = sha + 1
    /\ hallmarkSha' = 0
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<rejects, shippedCount, shippedSha>>

\* Shipper pushes hallmarked commit and closes the item.
FinishShip(w) ==
    /\ inflight[w].phase = "Hallmarked"
    /\ IF SafeGuard
       THEN /\ state = "Hallmarked"
            /\ sha = inflight[w].sha
            /\ hallmarkSha = inflight[w].sha
       ELSE TRUE
    /\ state' = "Closed"
    /\ shippedCount' = shippedCount + 1
    /\ shippedSha' = inflight[w].sha
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<round, sha, hallmarkSha, rejects>>

\* Worker discards stale in-flight work when transact() sees state moved on.
DiscardStale(w) ==
    /\ inflight[w].phase # None
    /\ SafeGuard
    /\ ~(state = inflight[w].phase /\ round = inflight[w].round /\ sha = inflight[w].sha)
    /\ leaseHolder' = IF leaseHolder = w THEN None ELSE leaseHolder
    /\ inflight' = [inflight EXCEPT ![w] = IdleWork]
    /\ UNCHANGED <<state, round, sha, hallmarkSha, rejects, shippedCount, shippedSha>>

\* Human drops an item (terminal).
Drop ==
    /\ state \notin {"Closed", "Dropped"}
    /\ state' = "Dropped"
    /\ leaseHolder' = None
    /\ UNCHANGED <<round, sha, hallmarkSha, rejects, inflight, shippedCount, shippedSha>>

\* Terminal stutter so completed runs do not report spurious deadlocks.
Done ==
    /\ state \in {"Closed", "Dropped", "Escalated"}
    /\ \A w \in Workers : inflight[w].phase = None
    /\ UNCHANGED vars

Next ==
    \/ Ready
    \/ PullBack
    \/ Drop
    \/ Done
    \/ \E w \in Workers :
        \/ Claim(w)
        \/ ExpireLease(w)
        \/ FinishChecksPass(w)
        \/ FinishChecksFail(w)
        \/ FinishReviewApprove(w)
        \/ FinishReviewReject(w)
        \/ FinishFix(w)
        \/ FinishShip(w)
        \/ DiscardStale(w)

Spec == Init /\ [][Next]_vars

\* --- Safety Invariants ---

TypeOK ==
    /\ state \in States
    /\ round \in 0..MaxRound
    /\ sha \in 1..(MaxRound + 1)
    /\ hallmarkSha \in 0..(MaxRound + 1)
    /\ shippedCount \in 0..2

\* Never ship the same item twice (even if a lease expired mid-ship).
NoDoubleShip ==
    shippedCount <= 1

\* Anything shipped must carry a valid hallmark matching the shipped SHA.
OnlyHallmarkedCommitShips ==
    (shippedCount > 0) => (shippedSha = hallmarkSha /\ shippedSha > 0)

\* In Hallmarked state, hallmarkSha must match the current HEAD sha.
HallmarkMatchesHead ==
    (state = "Hallmarked") => (hallmarkSha = sha)

\* --- Liveness ---

FairSpec ==
    Spec
    /\ WF_vars(Ready)
    /\ WF_vars(Drop)
    /\ \A w \in Workers :
        /\ WF_vars(Claim(w))
        /\ WF_vars(FinishChecksPass(w))
        /\ WF_vars(FinishReviewApprove(w))
        /\ WF_vars(FinishShip(w))
        /\ WF_vars(DiscardStale(w))

EventuallyTerminates ==
    <>(state \in {"Closed", "Dropped", "Escalated"})

=============================================================================
