# 0102. Reserve macOS runners for code changes on main

Status: Accepted, 2026-12-28. Amends [0094](0094-ci-runs-what-a-change-can-break.md).

## Context

Jobs on `macos-latest` waited 15 minutes for a macOS 26 runner and timed
out before testing. Record and release pushes competed for the same runners.

## Decision

Compare the old and new tips of main using the pull request rules in 0094.
Documentation changes run formatting and the Linux docs tests. Version bumps
run formatting. Force pushes, missing history and empty diffs run everything.
Pull requests still use Linux and Windows only.

For a full push or a failed classification, run four parallel jobs on
`macos-15`. Three select suite modules, including a group for Unix-only
tests. The fourth skips exactly those filters and runs the other targets.
Only the first job writes the shared Rust cache. The required Linux check
`test (macos-latest)` verifies the matrix result or an explicit docs or
version skip.

## Consequences

Parallel jobs repeat the workspace build. To check the five-minute goal
after a cache hit, compare the elapsed times of all four jobs on a full
push, including each job's build and test steps. Rebalance the filters if
one part dominates.
