# 0078. Engines: headless runs on any model

Status: Accepted, 2026-11-28. Supersedes 0006 in part; amends 0013. Part of
the 0.4 plan ([docs/plans/v0.4.md](../plans/v0.4.md), section 3). Also amended by [0099](0099-codex-writers.md).

## Context

Every headless run is `claude -p … --output-format stream-json
--json-schema …` (ADR 0006, 0013), built in `runner.rs`. The `Runner` trait
and the `FakeRunner` are already the seam. Hallmark's guarantees (states,
journal, gates, verdicts, the hallmark) don't depend on which model ran, but
the runner does. An independent review is stronger when the reviewer comes
from another vendor than the author, and people come with the harness they
already pay for.

## Decision

### The engine interface

Every headless run goes through an **engine** adapter.

- An engine takes a `RunRequest`:
  - role, instructions and prompt;
  - working directory, and access (`read` or `write`);
  - the answer's JSON Schema;
  - timeout and budget;
  - a session to resume.
- It returns a `RunOutcome`: the structured answer, usage by kind, a session
  id, and how the run ended.
- Each adapter turns its output into hall's own trace lines, so `hall
  trace`, the web app and the Gazette don't care which engine ran.
- Hall validates every answer against `plugin/schemas/`, whatever produced
  it.

### Engines and when they ship

| Engine | Runs | Sandbox | Ships in |
| --- | --- | --- | --- |
| `claude` | `claude -p`, today's shape, snapshots unchanged | Claude Code's (ADR 0053) | 0.4.0 |
| `antigravity` | `agy -p`, headless | Antigravity's terminal sandbox (`--sandbox`) | 0.4.0 |
| `codex` | Codex CLI, headless | Codex's own | 0.4.x |
| `api` | hall's own small loop, or `pi` (decided by a spike), on any vendor's API or an OpenAI-compatible endpoint | read-only tools, confined by hall | 0.4.x |
| `fake` | the scripted runner | — | 0.4.0 |

Antigravity CLI comes first because one adapter brings three things:
- a second vendor for independent review;
- a second harness for development sessions (ADR 0079);
- a sign-in with a Google account that a non-developer can do from the web
  app.

Spike S2 (`docs/spikes.md`) found `agy -p` close to `claude -p`, so the
adapter is small:
- `--output-format json|stream-json` gives a `status`, a `conversation_id`
  and usage by kind, including thinking tokens, but no cost, so hall prices
  it (`[prices]`);
- `--json-schema` returns `structured_output`, in the same shape hall reads
  today;
- `--conversation <id>` resumes a session;
- `--sandbox` confines writes to the workspace, temp and build caches,
  blocks home writes and general network, and still reaches package
  registries.

Three differences shape the adapter:
- a tool action that needs approval is soft-denied with exit 0, so hall reads
  the stderr notice and each step's `tool_info.error`;
- the sandbox is a silent no-op where the OS can't run it, so hall checks
  for it and refuses `write` roles there unless `[sandbox] mode = "off"`;
- reads under the home directory aren't blocked by default, so hall passes
  `deny` rules for its `deny_read` paths.

### Read roles never write

A role with `read` access touches no file. Its structured answer (a plan, a
verdict, a design note, memory entries, a desk decision) is applied by hall:
a design note is committed to the item, an entry goes through `hall memory`,
and a decision runs the command it names.

Only the Builder, the Fixer and Delivery's rebases need `write`. Every other
role can therefore run on any engine, including one with no OS sandbox. The
`api` engine never gets `write` in 0.4, unless `[sandbox] mode = "off"` is
set on purpose and shown as a warning everywhere.

### Roles, tiers and vendor profiles

- `[roles.<role>]` takes `engine`, `model`, `tier`, `effort`, `max_usd` and
  `timeout`. A model can be written `engine:model` anywhere one is asked
  for. Today's keys (`review_model`, `[budget.review]`, …) stay as aliases
  for the `claude` engine.
- **Tiers.** Roles ask for a tier, not a model:
  - `strong`: the PM, the Lead, the Architect, the reviewer;
  - `standard`: the Builder, the Fixer, the verifier;
  - `fast`: the Librarian, the fast path, Exchange answers.

  `[engines] vendor` picks a **vendor profile** that maps each tier to a
  model and an effort. A non-developer picks a vendor and is done, and a
  developer can override any role.
- **Cross-vendor review by default.** With two vendors signed in, setup
  suggests a reviewer on a different vendor than the Builder.

### Usage, limits and keys

- Each adapter reports tokens by kind. `[prices]` covers models the built-in
  table doesn't know, and unknown models are counted in tokens only.
  Running out of usage, or hitting a rate limit, becomes today's pause (ADR
  0055). Budgets (ADR 0016) are unchanged.
- In 0.4.0 every engine signs in through its harness. API keys arrive with
  the `api` engine in 0.4.x and live in the OS keychain, never in config,
  the journal or a sandboxed run's environment.
- `hall eval --engine --model` (ADR 0065) scores any engine as reviewer.
  `hall doctor` checks each harness against the versions hall was tested
  with.

## Consequences

- With `claude` for every role, nothing changes. That is the migration
  default, and the snapshots must stay identical.
- Each engine is an adapter with its own fixtures from M0. Harnesses change
  fast, so the adapter tests and the version check in doctor are the early
  warning.
- Prompts become prompt packs rendered per engine: a Claude Code plugin
  agent, Antigravity CLI instructions, and later Codex and the `api` system
  prompt. `plugin/schemas/` stays the single definition of every answer.
- Answer quality varies by model. Tiers are chosen by eval scores (ADR
  0087), not by name.
