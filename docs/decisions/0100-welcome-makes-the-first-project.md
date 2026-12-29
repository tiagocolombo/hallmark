# 0100. Welcome makes the first project in a background run

Status: Accepted, 2026-12-28. Amends 0052 and 0082.

## Context

Someone who installs hall and runs `hall` has no project, so the terminal app
and `hall web` have nothing to show them. ADR 0052's page runs a command in a
repository the app knows, and waits for its reply. Here there is no
repository, and planning takes minutes: a request that long is lost on a
reload, and a second one would pay for the plan twice.

## Decision

- **`hall` opens hall web on Welcome** on a terminal, when no project is
  registered and a browser can open here (macOS and Windows; elsewhere a
  display and `xdg-open`; never over SSH). Otherwise it opens the terminal app
  as before.
- **`/api/welcome` is the one call outside the allowlist.** `POST` takes a
  name and a brief, or `retry`, and runs one fixed command, `hall project new`,
  under the projects root. The page can't pass it any other argument, and
  `/api/run` still refuses `project`. The token and Host checks apply.
- **One run, in the background.** The server checks the name and the brief
  first, so a refused form creates nothing. A lock in `<user data
  dir>/welcome` is held while the run goes. On Unix the run holds it too, as
  its stdin, so it still counts when the server that started it has ended.
- **Where it is, is read, not stored.** `welcome/state.json` keeps only what
  was asked and how the last run ended. The registry says the project exists,
  its journal has the plan, and the plan's `planning` lock says when answered
  stories are being planned again (`replanning`), so a reload, a second
  `hall web` or a crash can't show something else or start a second run.
- **The page reads only that state,** every three seconds and only during a
  run.
- **Welcome stays the first page** until any of the plan is applied or
  another project is registered. After that a reload of its address leads to
  the board.

## Consequences

- A first project needs no terminal after `hall`: answering the Product
  Manager's questions (`hall answer`), updating the plan (`hall plan again`),
  applying it (`hall plan apply`, idempotent under the repository lock),
  starting the daemon and accepting merged stories (`hall accept`) all go
  through `/api/run`.
- Ctrl-C in the terminal ends the run with the server. Welcome then says it
  stopped and offers to try again, which goes on with the same project.
- On Windows a run whose server was killed reads as stopped while it still
  goes. Trying again doesn't plan twice: planning a brief has its own lock.
