# 0111. The daemon comes back by itself after an update or a broken login service

Status: Accepted, 2026-12-30. Amends 0017.

## Context

Twice in one day the daemon stayed off until a person noticed.

- `hall update` stopped a daemon that was in the middle of a run and asked
  the person to start it once the run ended. Nobody did, and the item it had
  just built waited for its checks.
- A debug `hall` from an item's worktree, with a temporary `HALL_HOME`,
  overwrote the person's login service. There is one per account, whatever
  home a `hall` uses. The service then named a binary that was soon gone.

## Decision

- **A restart is a request in the daemon's state, not a stop and a start.**
  - `hall update` sets `restart` to the new hall's path, and only while the
    daemon is `wanted`. For a loop that understands the request, `wanted`
    stays true throughout the handoff.
  - The loop starts no new jobs once `restart` is set, waits for its runs as
    it does for a stop, releases its lock, and starts the new hall with
    `hall daemon run --restart`.
  - The loop that starts takes the request, under the instance lock, so one
    request starts one daemon. A `--restart` loop that finds no request, or a
    daemon that isn't wanted any more, exits.
  - `hall daemon stop` clears both `wanted` and `restart`, at any moment up
    to the new loop's start.
  - On Unix the old process becomes the new one (`exec`, same pid). Two can't
    run, and systemd, which stops whatever a finished unit leaves behind,
    keeps it. On Windows it is a new detached process.
  - A daemon from before this decision drops the request on its next
    heartbeat. If the request has disappeared or no heartbeat has arrived
    by the end of the update's wait, the updater launches a detached
    `hall daemon run --restart` and records its pid in `daemon/replacement`
    under `state.lock`. This waiter can outlive the updater.
  - Only once the old loop drops `restart` does the waiter put its own pid in
    the state. Every loop ends, after its runs, when the state names another
    pid. The separate pid file keeps the request alive across legacy state
    writes. The waiter then takes the instance lock and claims the marker
    under `state.lock`.
  - The waiter never changes `wanted`: false always means that a person
    stopped the daemon. A stop from this hall also removes the marker; one
    from an older hall can't, so the waiter removes it when it sees `wanted`
    false. Either way it puts the old pid back and exits.
  - A slow loop that keeps `restart` performs its own handoff with its
    original worker and repo options.
- **Only the person's own hall touches the login service.** A `hall` whose
  home isn't the default one, that runs with another `HOME`, or that is a
  build inside a linked worktree doesn't write, load, remove or read it. The
  reply says that it was left alone, and why.
- **A broken login service is repaired.**
  - Two faults count: the binary it names is missing, or it names another
    home. `hall doctor` checks on each run, the daemon when it starts and
    every 60 polls (five minutes).
  - It is repaired only when start at login is on: `--at-login` leaves a note
    in the daemon's directory, and `hall daemon stop --at-login` removes it.
    Otherwise `hall doctor` only reports the fault.
  - A repair rewrites the definition and loads nothing. The next login reads
    it. Loading it now would start a daemon the person stopped, and unloading
    the old one could kill the daemon that repairs it.
  - A build in the main checkout doesn't repair either: the service should
    name the installed hall.
- **Tests can't reach the real one.** The guard above holds with no switch
  set. `HALL_DAEMON_SERVICE_DIR` keeps the definition in a directory of the
  test's, with a stand-in manager that writes what it was asked to
  `manager.log`.

## Consequences

- An update never needs a second command, and never interrupts a run.
- A person who sets `HALL_HOME` for good can't use `--at-login`: a permanent
  other home looks the same as a test's.
- A login service that was deleted by hand isn't brought back.
- Windows keeps no environment in the scheduled task, so there only a missing
  binary can be noticed. The daemon's check runs one `schtasks` query.
