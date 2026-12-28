# 0098. Protocol Spec Loop and Runtime Verification

**Status:** Accepted
**Amends:** [0037](0037-repo-skills.md), [0062](0062-the-verifier.md), [0068](0068-planning-like-a-team.md), [0084](0084-the-builder-autopilot-and-acceptance.md), [0097](0097-built-in-tla-specs-and-locked-contracts.md)

## Context

ADR 0097 embedded pure-Rust TLA+ model checking (`everystate`, zero JVM) and
locked verification contracts into `hall`. Two verification gaps remained
between an autonomous dark factory and production reliability:

1. **Closing the formal spec loop end-to-end:**
   - Real-world JSONL traces emitted by application tests are often sparse
     (skipping internal steps or repeating observations), requiring
     config-driven `-hidden` and `-stutter` defaults for automatic
     `hall spec check` runs.
   - A passing TLA+ spec does not by itself prove the implementation enforces
     its named invariants: invariant-to-code/trace mapping was previously
     checked only by prose review rather than mechanically.
   - Humans rarely read raw TLA+ before coding, leaving room for the
     "same-direction bug" where an agent misunderstands a threshold or protocol
     rule consistently across both implementation and tests.
2. **Runtime verification:**
   - The Verifier (ADR 0062) was strictly static (`Read`/`Grep`/`Glob` + read-only
     `git`), so it could not run a targeted test, `hall spec check`, or live
     smoke check to empirically confirm or refute a blocking finding.
   - Repositories had no standard place to record once how to boot, seed,
     authenticate against, and smoke-test their live application for sessions,
     the Builder (ADR 0084), and the Verifier.

## Decision

### 1. Complete the TLA+ loop
- **Config-driven conformance defaults:** Add `[specs] conform_hidden` (default
  `0`) and `[specs] conform_stutter` (default `false`), used automatically by
  `hall spec check` and `hall spec conform` when not overridden on the CLI.
- **Mechanical invariant traceability (`hall spec audit`):** Add `hall spec
  audit [<path>]` and `[specs] check_invariants` (default `false`, opt-in or
  `--check-invariants`). Every non-type `INVARIANT` and `PROPERTY` in
  `specs/*.cfg` (excluding `TypeOK`, `TypeInvariant`, `TypeInv`) must either be
  referenced by identifier in repository source/test files (outside `specs/`,
  `docs/`, and Markdown) or be covered by a companion JSONL trace under
  `[specs] traces`.
- **Deterministic pre-code explanations (`hall spec explain`):** Parse `.tla`
  and `.cfg` directly in Rust to emit a deterministic plain-English invariant
  summary and Mermaid `stateDiagram-v2` (zero LLM involvement, so the summary
  cannot drift from the checked spec). Ship the `spec-designer` plugin agent
  and `schemas/protocol_spec.json` for pre-code protocol modelling.
- **Concrete boundary examples in PM criteria:** Instruct the Product Manager
  agent (`plugin/agents/pm.md`) to include concrete boundary input/output
  examples (e.g. `$100 -> $100, $101 -> $90.90`) and explicit safety invariants
  for concurrent/stateful work.

### 2. Add runtime verification
- **Opt-in sandboxed executable Verifier (`verify_exec = false`):** When
  `verify_exec = true` (and `verify` names a model), the Verifier's allowed
  tools extend its read-only baseline with scoped command prefixes for
  `hall spec:*`, `hall verify:*`, `verify_command`, and the repo's configured
  `run_commands()` (gates + `dev_commands`), running strictly inside `[sandbox]`
  (with `local_binding = true`) and **never** granting `Edit`, `Write`,
  `MultiEdit`, `NotebookEdit`, or bare `Bash`.
- **Live-app `/verify` skill and `hall verify`:**
  - Add `"verify"` to `skills::KNOWN` (`.hallmark/skills/verify/SKILL.md`),
    always read from the base branch per ADR 0012 so a branch cannot weaken its
    own live verification recipe.
  - Ship the built-in `hallmark-verify` plugin skill teaching Claude both a
    one-time learning flow (discover startup, seed, auth, smoke journeys,
    teardown and write `.hallmark/skills/verify/SKILL.md`) and pre-review live
    verification before `hall propose-ready`.
  - Inject `.hallmark/skills/verify/SKILL.md` (when present on `base`) into
    development sessions (`src/hooks.rs`), the Builder (`src/builder.rs`), and
    the executable Verifier (`src/assayer/verify.rs`).
  - Add `hall verify` (`--status`, `--init [--force]`, `--run`, `--timeout`)
    and `verify_command` in `.hallmark.toml`.

## Consequences

- Zero new external binaries or JVM dependencies: `hall spec audit`,
  `hall spec explain`, and `hall verify` run directly inside `hall`.
- Backward-compatible by default: `verify_exec` defaults to `false`,
  `check_invariants` defaults to `false`, and `verify_command` defaults to `""`.
- Base-branch trust (ADR 0012) is preserved across every new surface:
  `.hallmark/skills/verify/SKILL.md` is read from `base.sha`, never from the
  branch under review, and the executable Verifier never receives file-editing
  tools.
