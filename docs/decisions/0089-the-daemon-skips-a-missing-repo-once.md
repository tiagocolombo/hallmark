# 0089. The daemon skips a missing repo once, not every round

Status: Accepted, 2026-11-28. Amends 0014, 0026.

## Context

The daemon starts every worker's job for every registered repository each
poll interval (ADR 0014, 0026). A repository whose directory was deleted, or
where Hallmark is no longer set up, stays in the registry. Each of its jobs
opened it, failed, wrote `skipped: the directory no longer exists` to
`daemon.log`, and rewrote the daemon state file.

With 3 missing repositories out of 11, about 21 workers and the 5-second
poll, that came to about 13 log lines and state writes a second:
- `daemon.log` held only its last 11 minutes, every line a skip, so its
  rotation threw away the history that explains a stopped daemon (ADR 0073);
- `passes` grew by about 24 a second, which looked like a busy loop;
- every write added to the open-file pressure ADR 0073 had to survive.

## Decision

- **One check per repository per round.** The daemon opens each registered
  repository once per poll interval, when it re-reads the registry. It
  already did this to read `[parallel]`.
- **No jobs for a skipped repository.** One whose directory is gone, that
  isn't set up, or that can't be read starts no worker jobs that round.
- **Said once.** When a repository starts being skipped, or is skipped for a
  new reason, the daemon logs `<name>: skipped until it's back: <why>` and
  records the reason in the state file, so `hall daemon status` shows it.
  Rounds while it stays skipped write nothing. When it can be served again,
  the daemon logs `<name>: back; its workers start again` and its jobs start
  that round. A repository removed from the registry is forgotten silently.
- A job that finds its repository gone in the middle of a round still
  reports a skip, as before. That can happen for at most one round.

## Consequences

- `daemon.log` keeps hours of real history again, and the state file is
  written only by jobs that ran.
- A missing repository costs one directory check per round, not one thread,
  repo open, log line and state write per worker.
- `hall daemon status` is unchanged. It already read each repository's
  status itself.
