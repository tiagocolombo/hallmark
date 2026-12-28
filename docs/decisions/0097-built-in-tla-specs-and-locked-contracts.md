# 0097. Built-in TLA+ specs and locked contracts: formal verification with zero JVM

Date: 2026-12-27
Status: Accepted. Amends 0001, 0018, 0036, 0046, 0063, 0075.

## Context

Hallmark's Assay Office runs a repo's deterministic `gates` (typecheck, lint,
unit tests) and then an independent test-first principal-engineer review
(ADR 0036). For ordinary CRUD and UI work that is enough. For a *dark* software
factory handling concurrent, stateful, financial, or distributed code—queues,
leases, retries, billing, permissions, offline sync—three failure modes remain:

1. **The same-direction bug.** When an agent writes both the implementation and
   its unit tests, a misunderstood requirement produces code and tests that
   agree with each other and both miss the real invariant.
2. **Interleaving bugs unit tests never hit.** Rare orderings (a worker lease
   expiring while work is still in flight; concurrent retries; a pull-back
   racing a verdict) are nearly impossible to catch with example-based tests,
   yet trivial for a model checker to find in milliseconds.
3. **Contract weakening.** Instructions in `CLAUDE.md` and `PreToolUse` hooks
   on `Edit`/`Write` cannot stop an agent from mutating E2E tests or formal
   specs through shell commands (`sed`, scripts) to make a failing gate pass.

TLA+ solves (1) and (2) by verifying invariants and liveness before code is
written, and trace conformance closes the spec-to-code gap by checking that
real execution traces stay inside the spec. Historically TLA+ required Java
(TLC) and tedious hand authoring, which breaks ADR 0001 (one Rust binary, zero
runtime dependencies) and stopped ordinary repos from adopting it.

### Spike findings (2026-12-27)

Before writing product code we ran an isolated spike embedding `everystate
v0.4.14` (MIT, pure-Rust core, TLC-compatible) alongside Hallmark's exact
`rusqlite 0.41.1 (bundled)` and `serde_json 1.0.151`, modelling Hallmark's own
item state machine and worker leases (`HallmarkLoop.tla`):

- **Build & size:** Zero dependency conflicts (32 crates locked total);
  `everystate` only sets `#[global_allocator]` in its binary `main.rs`, not
  `lib.rs`.
- **Speed:** 3,041 states (1,033 distinct, depth 17) checked with
  `-workers auto -Xmx512m -coverage 1 -json` in **0.01s** wall clock (~10 ms).
- **Safety, mutation & liveness:** Caught a deliberate missing-fencing-guard
  race in 7 steps (`EXIT=12`, structured JSON counterexample) and a real
  liveness deadlock (`EXIT=13`), then passed once fairness was added (`EXIT=0`).
- **Direct JSONL trace conformance:** `everystate conform -trace run.jsonl
  Spec.tla` validates partial JSONL execution traces directly against the same
  `.tla` file (no companion `TraceSpec.tla`), supports `-hidden N` for unlogged
  intermediate steps, and returns exact line numbers, per-variable diffs, and
  enabled actions on mismatch (`EXIT=20`).
- **Gotchas that shape this design:**
  1. `everystate` leaks parsed ASTs and its string table by design (*one check
     per process*) and exits via `exit_now(code)`. Every check runs in a
     short-lived child process (`hall spec _exec`), never inside the long-lived
     daemon.
  2. Recursive TLA+ definitions require a worker thread with an enlarged stack
     and `everystate::set_stack_limit(...)`.
  3. Keep `everystate`'s `sqlite` feature off (`default-features = false`) so
     it does not pull a second `rusqlite` version.
  4. Anti-vacuity checks must test `generated == 0`, not `distinct == 0`: an
     action that returns to an already-seen state (such as discarding stale
     work) has `distinct: 0` while still firing hundreds of times.

## Decision

### 1. Embed `everystate` in `hall` behind `hall spec`

Hallmark embeds `everystate` (`default-features = false`, MIT) inside the
single `hall` binary, so every Hallmark installation gets zero-JVM TLA+ model
checking and trace conformance on macOS, Linux, and Windows.

Subcommands follow the agent-first CLI contract (ADR 0002):

| Command | Does |
| --- | --- |
| `hall spec list [<path>]` | Lists discovered `.tla` specs, `.cfg` files, `.neg.cfg` mutation configs, and matching `.jsonl` trace files. |
| `hall spec check [<path>]` | Model-checks one spec or every `.tla` + `.cfg` pair under `[specs] dir`, spawning one isolated child per check so each has its own `-Xmx` memory limit and clean heap. Also runs matching `*.neg.cfg` anti-vacuity proofs and matching traces under `[specs] traces`. Fails (exit 6, `CHECKS_FAILED`) on invariant, liveness, or deadlock violations, or any action with `generated == 0` (unless `--no-coverage`). |
| `hall spec conform <spec> --trace <jsonl> [--config <cfg>] [--hidden N] [--stutter]` | Checks a real JSONL execution trace emitted by the app's tests against `<spec>`, returning structured JSON (`conforms` or `mismatch` with line, variable diffs, and enabled actions). |
| `hall spec verify-neg <spec> --config <neg.cfg>` | Anti-vacuity proof: runs `<spec>` with a mutated/broken config and **succeeds (exit 0) only when the checker catches the violation** (exit 11/12/13). |

`hall spec check` defaults to the embedded `everystate` engine
(`[specs] runner = "builtin"`). Repos with multi-million-state models may opt
into an external runner (`runner = "tlx"` or `"tlc"`) without changing their
`.tla` or `.cfg` files.

### 2. Automatic by default, quiet when unneeded (`[specs]`)

```toml
[specs]
mode           = "auto"          # auto | on | off
dir            = "specs"         # where .tla / .cfg files live in the repo
runner         = "builtin"       # builtin (everystate) | tlx | tlc
paths          = []              # globs that always require spec review / update
max_memory     = "512m"          # passed to -Xmx per spec subprocess
traces         = "specs/traces"  # optional directory of test-emitted *.jsonl traces
check_coverage = true            # fail if any TLA+ action has generated == 0
```

- **Zero clutter on `hall init`:** `hall init` does not generate boilerplate
  `.tla` files in repos that have none. If `specs/*.tla` already exists,
  `detect::gates` adds `hall spec check` automatically.
- **When a repo builds stateful/concurrent work (`mode = "auto"`):** skills
  instruct dev agents, the reviewer, and the fixer to author `.tla` + `.cfg` +
  `.neg.cfg` specs for protocols (queues, locks, leases, retries, billing,
  sync), commit them into `[specs] dir`, map every named `INVARIANT` to a
  property-based test or runtime assertion, and turn counterexamples into
  deterministic regression tests.

### 3. Locked contracts (`[contracts]`)

```toml
[contracts]
locked           = ["specs/**", "tests/e2e/**"]
require_approval = "one_approval"   # one_approval | two_approvals | lit | off
```

- **Never free:** Paths under `[specs] dir` or `[contracts] locked` are never
  treated as `[capture] free`—changing formal specs or locked E2E suites always
  requires a tracked Hallmark item.
- **Anti-tampering at review and merge:** Enforcement lives at the git diff in
  the Assay Office and the Merger (read from `base`, ADR 0012), closing shell
  (`sed`) bypasses:
  - `assayer::prompt` notifies the reviewer of every touched `[contracts]
    locked` path, `[specs] paths`, and `[specs] dir` file so unauthorized
    weakening is rejected as a blocking `evidence` finding and every named
    invariant is audited for code-level coverage.
  - Any PR that touches a `[contracts] locked` path automatically inherits
    `[contracts] require_approval` in both `merger` (holding auto-merge until
    human approval arrives) and `shipper::risk_line` (visible in `## Risk`).

### 4. Condensing spec & check output (ADR 0046)

Add `src/condense/spec.rs` (filtering `hall spec` and `everystate` output down
to violated invariants, minimal state-by-state variable diffs, dead actions,
and trace mismatch lines) and wire `src/condense` into the fixer's failing
check excerpts (`src/fixer.rs`) while keeping the full log path on disk.

## Consequences

- **Any app using Hallmark gets zero-install formal verification** as soon as
  it builds stateful or concurrent features, with no JVM and no CI setup.
- **Simple apps pay zero cost:** A repo with no `specs/*.tla` never runs the
  model checker and sees zero generated spec files.
- **Dark-factory safety:** Agents cannot weaken locked E2E suites or TLA+ specs
  via `sed` and self-merge; real runtime traces can be checked directly against
  the formal model in milliseconds.
- **Hallmark dogfoods itself:** `specs/HallmarkLoop.tla`, `HallmarkLoop.cfg`,
  and `HallmarkLoop.neg.cfg` live in this repository and are verified in tests
  (including JSONL trace conformance of real `Item` journal transitions).
