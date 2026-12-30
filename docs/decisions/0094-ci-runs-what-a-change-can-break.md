# 0094. CI runs what a change can break

Status: Accepted, 2026-12-27. Amended by [0106](0106-macos-ci.md), and by
[0087](0087-measured-quality.md): the benchmark runs on every change, so a
version-only one also builds `hall` on Linux and runs it.

## Context

Every pull request ran the whole suite on Linux, macOS and Windows, and took
as long as the slowest: 17 to 20 minutes on Windows. Of the last 200 commits on
main, 84 only moved the version and 8 only changed documentation. The gates
had already run the suite on a Mac before each review.

## Decision

- **Main runs everything**, on all three systems.
- **A pull request that changes code runs the whole suite** on Linux and
  Windows. macOS waits for main.
- **Only documentation** (`docs/`, `.hallmark/`, Markdown at the root): the
  format check and the tests that read the docs.
- **Only the version** (nothing but `version = "…"` lines in `Cargo.toml` and
  `Cargo.lock`, and the changelog): the format check. Release pull requests
  merge at once, and main tests the same code after it.
- **Windows runs in three parts**, side by side. The third runs whatever the
  other two don't name, so no test can fall between them.
- **Only main saves build caches.** Pull requests read them.

What to run is worked out from the content of the change, never from a
branch's name, which anyone can choose. Anything it doesn't recognise, or a
failure to work it out, runs everything.

The jobs keep the names the ruleset requires. GitHub counts a job skipped by
its own condition as passed, so the ruleset doesn't change.

We don't pick single tests from the code that changed. Almost every
integration test runs `hall` from end to end, so shared code reaches nearly
all of them, and Rust has no dependable map from code to tests. A wrong guess
would let a change merge on green.

## Consequences

- A change that breaks only macOS is found on main, where the merger then
  stops until it is fixed.
- The parts of the Windows run drift apart in length as tests are added. The
  filters at the top of the job balance them.
