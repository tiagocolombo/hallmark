------------------------- MODULE FailoverClaim -------------------------
(*
  A run that goes from engine to engine while its claim on the item can run
  out and be replaced (ADR 0113).

  Models src/lease.rs (`claim`, `release_claim`, `Watch::begin`) and
  src/runner/routing.rs:
  - Runs and holders are apart: one holder can claim the item again, for
    another run, while an earlier run of its own still goes on.
  - Every claim has its own identity, whoever holds it.
  - A claim runs out while its run goes on, and the file stays until someone
    claims the item.
  - `begin` takes the lock that every claim and release takes, checks the
    claim, and renews it. An engine starts only after that.
  - A run that is done ends its own claim and no other.

  Failing over undoes no edits, so no edit can be lost to it.

  What the mutations (`*.neg*.cfg`) take away:
  - Fence = "none": no check at all.
  - Fence = "holder": the holder's name is checked, not the claim.
  - Locked = FALSE: checking and renewing don't shut claims out.
  - Ends = "holder": a run that is done ends whatever claim its holder has.

  Checked against the code by `random_histories_keep_the_invariants_of_the_failover_spec`
  in src/lease.rs, which runs these actions on the real file.

  Not modelled: an engine that goes on after its claim ended. `begin` gives
  the claim more time than the engine may take, and `Watch::lost` stops the
  engine once another claim is there.
*)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Runs,         \* each claims the item once, e.g. {"r1", "r2", "r3"}
    Holders,      \* who claims, e.g. {"a", "b"}
    Fence,        \* "claim" (the real check), "holder" or "none"
    Locked,       \* TRUE, or FALSE when claims don't wait for the lock
    Ends          \* "claim" (the real release) or "holder"

None == "none"
MaxClaims == Cardinality(Runs)
Phases == {"new", "between", "checked", "engine", "ended"}

VARIABLES
    claim,        \* [holder, id, live]: the lease file; id 0 when there is none
    nextId,       \* identity of the next claim
    run,          \* [r \in Runs -> [phase, holder, id]]: the claim it began with
    lock,         \* the run inside `begin`, or None
    stray,        \* an engine started without its run's own claim
    robbed        \* a run ended another run's claim

vars == <<claim, nextId, run, lock, stray, robbed>>

NoClaim == [holder |-> None, id |-> 0, live |-> FALSE]

Init ==
    /\ claim = NoClaim
    /\ nextId = 1
    /\ run = [r \in Runs |-> [phase |-> "new", holder |-> None, id |-> 0]]
    /\ lock = None
    /\ stray = FALSE
    /\ robbed = FALSE

Free == lock = None \/ ~Locked

To(r, phase) == run' = [run EXCEPT ![r].phase = phase]

\* This very claim is live.
Holds(r) ==
    /\ claim.live
    /\ claim.holder = run[r].holder
    /\ claim.id = run[r].id

\* What the code checks.
Passes(r) ==
    CASE Fence = "claim" -> Holds(r)
      [] Fence = "holder" -> claim.live /\ claim.holder = run[r].holder
      [] OTHER -> TRUE

\* `lease::claim`: nobody else's live claim stands in the way. The holder's
\* own, or an expired one, is replaced.
Claim(r, h) ==
    /\ Free
    /\ run[r].phase = "new"
    /\ ~claim.live \/ claim.holder = h
    /\ claim' = [holder |-> h, id |-> nextId, live |-> TRUE]
    /\ run' = [run EXCEPT ![r] = [phase |-> "between", holder |-> h, id |-> nextId]]
    /\ nextId' = nextId + 1
    /\ UNCHANGED <<lock, stray, robbed>>

\* Time passes, inside the lock too.
Expire ==
    /\ claim.live
    /\ claim' = [claim EXCEPT !.live = FALSE]
    /\ UNCHANGED <<nextId, run, lock, stray, robbed>>

\* `begin` takes the lock and finds the claim live.
Check(r) ==
    /\ Free
    /\ run[r].phase = "between"
    /\ Passes(r)
    /\ stray' = (stray \/ ~Holds(r))
    /\ lock' = r
    /\ To(r, "checked")
    /\ UNCHANGED <<claim, nextId, robbed>>

\* `begin` renews the claim, even if it ran out since the check: nobody could
\* claim the item meanwhile. The engine starts.
Start(r) ==
    /\ run[r].phase = "checked"
    /\ claim' = [holder |-> run[r].holder, id |-> run[r].id, live |-> TRUE]
    /\ lock' = IF lock = r THEN None ELSE lock
    /\ To(r, "engine")
    /\ UNCHANGED <<nextId, stray, robbed>>

\* The engine fails in a way that hands the run to the next engine.
Fail(r) ==
    /\ run[r].phase = "engine"
    /\ To(r, "between")
    /\ UNCHANGED <<claim, nextId, lock, stray, robbed>>

\* The run is over: done, failed, or because its claim was. `release_claim`
\* removes the claim if it is the run's own, live or not.
Finish(r) ==
    /\ Free
    /\ run[r].phase \in {"between", "engine"}
    /\ LET mine == claim.id = run[r].id
           ends == IF Ends = "claim" THEN mine ELSE claim.holder = run[r].holder
       IN /\ claim' = IF ends THEN NoClaim ELSE claim
          /\ robbed' = (robbed \/ (ends /\ ~mine))
    /\ To(r, "ended")
    /\ UNCHANGED <<nextId, lock, stray>>

Done ==
    /\ \A r \in Runs : run[r].phase = "ended"
    /\ UNCHANGED vars

Next ==
    \/ Expire
    \/ Done
    \/ \E r \in Runs :
        \/ \E h \in Holders : Claim(r, h)
        \/ Check(r)
        \/ Start(r)
        \/ Fail(r)
        \/ Finish(r)

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ claim.holder \in Holders \cup {None}
    /\ claim.id \in 0..MaxClaims
    /\ claim.live \in BOOLEAN
    /\ nextId \in 1..(MaxClaims + 1)
    /\ \A r \in Runs :
        /\ run[r].phase \in Phases
        /\ run[r].holder \in Holders \cup {None}
        /\ run[r].id \in 0..MaxClaims
    /\ lock \in Runs \cup {None}
    /\ stray \in BOOLEAN
    /\ robbed \in BOOLEAN

\* A renewal never puts an earlier claim back over a later one.
OnlyTheLatestClaim == claim.id \in {0, nextId - 1}

\* An engine starts only under its run's own live claim.
FallbackHoldsItsClaim == ~stray

\* A run that ends late never frees an item that a newer run works on.
EndsOnlyItsClaim == ~robbed

=============================================================================
