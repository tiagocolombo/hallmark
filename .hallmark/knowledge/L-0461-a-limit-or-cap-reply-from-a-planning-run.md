---
id: L-0461
kind: rule
scope: ["src/intake.rs"]
lens: operability
source: ["H-0127/F1"]
status: accepted
used: 0
---
# A limit or cap reply from a planning run may advise hall drop and hall new only when an item was booked for the request.

hall new books an item before its run, so drop-and-retry advice fits there; a plan books nothing, so the same words send a person to an item that does not exist. Check whether an item was booked before adding that advice, and test each planner's limit with and without a booking.
