# 0101. Every project starts on autopilot

Status: Accepted, 2026-12-28. Amends 0080 and 0084.

## Context

ADR 0080 and ADR 0084 gave a project two default autopilot levels: Autopilot
when `hall project new` made it, Assisted when `hall init` or `hall project
add` registered a repository that was already there. The same backlog then
moved by itself in one project and waited in another, for a reason nobody saw.

The registry stores the level of each project, but not whether someone chose
it. An added project has a bare `assisted` either way.

## Decision

- **Autopilot is the default level of every project**, made or added. `hall
  project new` and `hall project add` take `--autopilot` for another level;
  after `hall init`, `hall config set autopilot <level>` changes it.
- **A registered project keeps its level.** What the registry stores counts,
  and running `hall init` or `hall project add` again doesn't change it. An
  entry with no level, from before 0.4, still reads as `assisted`. So an
  update never starts a backlog.
- **`hall config get autopilot`** compares the stored level with the one
  default. A kept `assisted` is therefore shown with the source `project`: the
  registry decides it, not the default. We can't tell whether it was chosen,
  and don't guess.
- **`hall config unset autopilot`** moves any project to the default,
  autopilot.
- **A repository that isn't registered** is on `assisted`: nobody registered
  it to have its backlog started. This also holds when the registry can't be
  read.

The Builder's default doesn't change: on in projects `hall project new` makes,
off in added ones.

## Consequences

- In an added project the daemon starts backlog items within `[plan] wip`.
  With the Builder off, they have a branch and a worktree, and wait for a
  session to build them.
- A project removed from the registry and added again is a new registration,
  so it starts on autopilot unless `--autopilot` says otherwise.
- `hall config unset autopilot` on a project kept on `assisted` starts its
  backlog. Before, it changed nothing there.
