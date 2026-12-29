-------------------------- MODULE HeldConflict --------------------------
(*
  One shipped PR. A watch reads an index snapshot before GitHub replies.
  Another actor can hold, release, deliver, or record the same observation
  before the journal transaction. Reopen models conflict work only.
  Fence = FALSE lets the stale snapshot authorize the write.
*)
CONSTANT Fence
VARIABLES phase, notice, pending, duplicate, unsafeReopen
vars == <<phase, notice, pending, duplicate, unsafeReopen>>

Init ==
    /\ phase = "open"
    /\ notice = FALSE
    /\ pending = "idle"
    /\ duplicate = FALSE
    /\ unsafeReopen = FALSE

Hold ==
    /\ phase = "open"
    /\ phase' = "held"
    /\ UNCHANGED <<notice, pending, duplicate, unsafeReopen>>

Release ==
    /\ phase = "held"
    /\ phase' = "open"
    /\ notice' = FALSE
    /\ UNCHANGED <<pending, duplicate, unsafeReopen>>

Deliver ==
    /\ phase \in {"open", "held"}
    /\ phase' = "delivered"
    /\ notice' = FALSE
    /\ UNCHANGED <<pending, duplicate, unsafeReopen>>

ReadConflict ==
    /\ pending = "idle"
    /\ phase \in {"open", "held"}
    /\ ~notice
    /\ pending' = IF phase = "held" THEN "observe" ELSE "reopen"
    /\ UNCHANGED <<phase, notice, duplicate, unsafeReopen>>

OtherWatch ==
    /\ phase = "held"
    /\ notice' = ~notice
    /\ UNCHANGED <<phase, pending, duplicate, unsafeReopen>>

Observe ==
    /\ pending = "observe"
    /\ (~Fence \/ (phase = "held" /\ ~notice))
    /\ notice' = TRUE
    /\ duplicate' = notice
    /\ pending' = "idle"
    /\ UNCHANGED <<phase, unsafeReopen>>

Reopen ==
    /\ pending = "reopen"
    /\ (~Fence \/ phase = "open")
    /\ unsafeReopen' = (phase # "open")
    /\ phase' = "reopened"
    /\ pending' = "idle"
    /\ UNCHANGED <<notice, duplicate>>

Discard ==
    /\ pending # "idle"
    /\ pending' = "idle"
    /\ UNCHANGED <<phase, notice, duplicate, unsafeReopen>>

Done ==
    /\ phase \in {"reopened", "delivered"}
    /\ pending = "idle"
    /\ UNCHANGED vars

Next == Hold \/ Release \/ Deliver \/ ReadConflict \/ OtherWatch
        \/ Observe \/ Reopen \/ Discard \/ Done

Spec == Init /\ [][Next]_vars

HeldObservationOnly == notice => phase = "held"
NoDuplicateObservation == ~duplicate
SafeReopen == ~unsafeReopen
=============================================================================
