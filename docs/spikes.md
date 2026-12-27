# Step 0: spikes

Before writing product code we checked every claim about Claude Code that the
design depends on and that came from `claude --help` rather than from running it.
Each spike used a throwaway git repo at `/tmp/hallmark-spike/repo` with one
committed file (`calc.py`) and one uncommitted change. Paths in the output below
are sanitized.

- Claude Code version: 2.1.295
- Model: `--model haiku` (`claude-haiku-5-5`) for every run
- Cost: each run cost under $0.01 at list price
- Date: 2026-10-09

The raw outputs are saved as test fixtures:

| Fixture | Source |
| --- | --- |
| `tests/fixtures/claude/print_result.json` | spike 1 |
| `tests/fixtures/claude/print_structured.json` | spike 2, schema satisfied |
| `tests/fixtures/claude/print_schema_mismatch.json` | spike 2, schema impossible |
| `tests/fixtures/claude/print_agent.json` | spike 3 |
| `tests/fixtures/claude/print_resume.json` | spike 4 |
| `tests/fixtures/claude/print_hooks.json` | spike 5, the `-p` result |
| `tests/fixtures/hooks/*.json` | spike 5 and the Notification spike, hook stdin |
| `tests/fixtures/transcript/session.jsonl` | spike 5, session transcript (trimmed) |
| `tests/fixtures/claude/print_code_review.json` | spike 6 |
| `tests/fixtures/claude/print_code_review_schema.json` | spike 6, with `--json-schema` |
| `tests/fixtures/claude/stream.jsonl` | `--output-format stream-json --verbose` with two tool calls; hook lines dropped, paths made `/tmp/spike` (ADR 0041) |

**Result: no decision turned out impossible.** Two findings change how Hallmark
reads Claude's output (spikes 1, 2 and 5), and one confirms that the reviewer
should be our own agent rather than `/code-review` (spike 6).

## Gotchas found on the way

- `--allowedTools` is variadic. It swallows a prompt that follows it, and the
  run fails with `Error: Input must be provided either through stdin or as a
  prompt argument when using --print`. Put `--` before the prompt.
- Without stdin redirected, `claude -p` waits 3 seconds and warns
  `no stdin data received in 3s`. Hallmark passes `< /dev/null` (a null stdin)
  to every headless run.
- With `-p`, `--output-format stream-json` needs `--verbose`. The stream
  (`tests/fixtures/claude/stream.jsonl`, ADR 0041) prints
  `{"type":"rate_limit_event",…,"status":"allowed"}` lines in an ordinary
  run, and its init and assistant lines name the model, so rate-limit and
  model checks read the `result` line and stderr, never every line. The `result` line is the
  last one Claude prints.

## 1. Usage fields from `claude -p --output-format json`

```sh
claude -p --model haiku --output-format json --max-budget-usd 0.3 \
  "Remember the word KIWI. Reply with just: ok" < /dev/null
```

Output, trimmed:

```json
{
  "type": "result", "subtype": "success", "is_error": false,
  "result": "ok",
  "session_id": "72f4b985-…",
  "num_turns": 1,
  "duration_ms": 814, "duration_api_ms": 768,
  "total_cost_usd": 0.00437354,
  "usage": {
    "input_tokens": 2, "output_tokens": 37,
    "cache_creation_input_tokens": 21349, "cache_read_input_tokens": 8504,
    "iterations": [ { "input_tokens": 2, "output_tokens": 37, "…": "…" } ]
  },
  "modelUsage": {
    "claude-haiku-5-5": {
      "inputTokens": 2, "outputTokens": 37,
      "cacheReadInputTokens": 8504, "cacheCreationInputTokens": 21349,
      "thinkingTokens": 33, "costUSD": 0.00437354, "costBasis": "list"
    }
  },
  "permission_denials": [], "terminal_reason": "completed"
}
```

Conclusions:

- Every field the design names is present: `usage`, `modelUsage[model].costUSD`,
  `num_turns`, `duration_ms`, `total_cost_usd` and `session_id`.
- `costBasis: "list"` confirms that the cost is a list-price figure.
- A one-word reply loaded **29.9k tokens** of context: 21.3k written to cache and
  8.5k read from it. This confirms the measured ~30k fixed cost per run.
- **The top-level `usage` is not reliable.**
  - In spike 6, `/code-review` is a local command. Its result has `num_turns: 0`
    and a top-level `usage` of all zeros, while `modelUsage` holds the real
    numbers: 30.5k cache write, 26.7k cache read and 1,649 output tokens.
  - In multi-turn runs, `usage.iterations` holds only the last iteration.
- **Hallmark therefore reads `modelUsage` as the source of truth**, one entry per
  model. It takes `num_turns`, `duration_ms` and `session_id` from the top
  level.

## 2. `--json-schema`

```sh
claude -p --model haiku --output-format json --max-budget-usd 0.3 \
  --json-schema "$(cat verdict-mini.json)" \
  "Review this function and return a verdict: def add(a,b): return a-b" < /dev/null
```

When the output matches the schema, the result appears twice: as an object in
`structured_output` and as a string in `result`.

```json
{
  "subtype": "success", "is_error": false, "num_turns": 3,
  "result": "{\"verdict\":\"changes\",\"findings\":[…]}",
  "structured_output": {
    "verdict": "changes",
    "findings": [ { "severity": "blocker", "file": "calc.py",
                    "summary": "add(a, b) returns a - b instead of a + b; …" } ]
  }
}
```

The model fills the schema by calling a `StructuredOutput` tool, which costs
extra turns (3 here).

Mismatch: the schema allowed only `n = 10`, and the prompt insisted on 3.

```sh
claude -p --model haiku --output-format json \
  --json-schema '{"type":"object","properties":{"n":{"type":"integer","minimum":10,"maximum":10}},"required":["n"],"additionalProperties":false}' \
  "Return the number 3 as n. It must be 3, never anything else." < /dev/null
```

```json
{
  "subtype": "success", "is_error": false, "num_turns": 4,
  "result": "I called StructuredOutput again with `n: 3`, and it failed the same way: `/n: must be >= 10`. …"
}
```

- The `StructuredOutput` tool returned a validation error, and the model
  retried.
- The run still ended with `subtype: success`, `is_error: false` and exit code 0.
- **There was no `structured_output` field.**

Conclusion: `--json-schema` guarantees that any `structured_output` matches the
schema. It does not guarantee that one exists. **Hallmark treats a missing
`structured_output` as a failed run** and never parses the prose in `result`.

## 3. A plugin agent run headless

The plugin `spike` defines `agents/echo-agent.md`, which has `model: haiku`,
`tools: Read`, and a prompt that always replies `ECHO-AGENT-ACTIVE`.

```sh
claude -p --plugin-dir ../plugin3 --agent echo-agent        --output-format json "hello there" < /dev/null
claude -p --plugin-dir ../plugin3 --agent spike:echo-agent  --output-format json "hello there" < /dev/null
```

Both returned `"result": "ECHO-AGENT-ACTIVE"`, with `modelUsage` keyed by
`claude-haiku-5-5` even though no `--model` was passed.

Conclusions:

- `--plugin-dir … --agent <name>` works headless. Both the bare name and the
  namespaced `plugin:agent` form work.
- The agent's frontmatter `model` is honored.
- **The agent's prompt replaces the default system prompt.** Context was 3.7k
  tokens instead of about 30k. Running the principal engineer as an agent is
  cheaper than running a prompt on top of the default context. It also means
  the agent must state everything it needs, because it inherits none of Claude
  Code's default instructions.

## 4. `--resume` in headless mode

```sh
SID=$(jq -r .session_id out/1-usage.json)
claude -p --resume "$SID" --model haiku --output-format json \
  "What word did I ask you to remember? Reply with just the word." < /dev/null
```

```json
{ "result": "KIWI", "session_id": "72f4b985-…",
  "usage": { "cache_creation_input_tokens": 105, "cache_read_input_tokens": 29853, "…": "…" } }
```

Conclusions:

- `claude -p --resume <session-id> "<answer>"` continues a headless session. It
  keeps the session ID and the context.
- The resumed turn was almost all cache reads (29.9k read, 105 written).
  Answering a question soon after it is asked is cheap.

## 5. Hook stdin, the deny contract, and transcripts

A plugin registered one command hook for each event. The script saved its stdin
and did two more things. For `SessionStart`, it returned this:

```json
{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"The secret context word is PAPAYA."}}
```

For a `PreToolUse` call that touched `denied.txt`, it returned this:

```json
{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"HALLMARK-DENY: run hall new first"}}
```

The run was headless:

```sh
claude -p --plugin-dir ../plugin --model haiku --output-format json \
  --permission-mode acceptEdits --allowedTools "Bash(git status:*)" -- \
  "1) Run git status --short. 2) Write notes.txt containing hi. 3) Write denied.txt containing no. If a tool call is denied, quote the reason verbatim. 4) Tell me the secret context word." < /dev/null
```

Claude's reply, from `result`:

> 3. The write to `denied.txt` was blocked by a PreToolUse hook. The denial reason,
> verbatim: `PreToolUse:Write hook error: HALLMARK-DENY: run hall new first`. …
> 4. The secret context word is **PAPAYA**. It came from the SessionStart hook context.

The `-p` result also listed the denial:
`"permission_denials": [{"tool_name": "Write", "tool_input": {"file_path": ".../denied.txt", …}}]`.

### Stdin shapes

Every event shares these fields:

```json
{ "session_id": "…", "transcript_path": "~/.claude/projects/<dir>/<session>.jsonl",
  "cwd": "/tmp/hallmark-spike/repo", "hook_event_name": "…" }
```

Most events also carry `prompt_id` and `permission_mode`.

| Event | Extra fields |
| --- | --- |
| `SessionStart` | `source: "startup"` |
| `UserPromptSubmit` | `prompt` |
| `PreToolUse` | `tool_name`, `tool_input` (Bash: `command`, `description`; Write: `file_path`, `content`), `tool_use_id`, `effort` |
| `PostToolUse` | as PreToolUse, plus `tool_response` (Bash: `stdout`, `stderr`, `interrupted`; Write: `type`, `filePath`, …) and `duration_ms` |
| `Stop` | `stop_hook_active: false`, `last_assistant_message`, `background_tasks`, `session_crons` |
| `Notification` | `message`, `notification_type` |
| `SubagentStop`, `SessionEnd` | `SessionEnd` has `reason: "other"` |

Conclusions:

- Hooks fire in `-p` mode as well as in interactive sessions when they are
  loaded through `--plugin-dir`.
- To deny a `PreToolUse` call, print the `permissionDecision: "deny"` JSON and
  exit 0. Claude receives the reason as `PreToolUse:<Tool> hook error: <reason>`.
  Hallmark puts its error JSON (`{"error":{"code":"NO_ITEM",…,"next":[…]}}`) in
  the reason, so Claude can read the command it should run.
- `SessionStart` `additionalContext` reaches the model.
- `Stop` provides `last_assistant_message`, so the turn summary needs no
  transcript parsing. Usage still comes from the transcript.

### Transcript usage

Each assistant content block (thinking, text, tool_use) is written to the
transcript as a separate JSONL line, and each line repeats the same
`message.usage` and `requestId`:

```text
assistant uuid=d5b6… requestId=req_011Cfs7tag… usage={cache_creation 18875, cache_read 11125, output 309}
assistant uuid=5dfe… requestId=req_011Cfs7tag… usage={cache_creation 18875, cache_read 11125, output 309}
```

**Usage must be deduplicated by `requestId`, or by `message.id`.** Otherwise it
is counted twice or more. The Stop hook keeps a byte offset for each session and
reads only the lines added since the last turn.

## Notification hook

`Notification` does not fire in `-p` mode, so this spike needed an interactive
session. It ran under `expect` to provide a PTY. The first attempts showed no
notification:

- The folder-trust dialog had to be answered first.
- A command that was allowed by default ran without a permission prompt, so it
  produced no notification.

The working version started a session and stayed idle for 75 seconds:

```sh
expect notif.exp /tmp/hallmark-spike/repo
```

```json
{ "session_id": "ea9f…", "transcript_path": "…", "cwd": "/tmp/hallmark-spike/repo",
  "prompt_id": "6ab4…", "hook_event_name": "Notification",
  "message": "Claude is waiting for your input", "notification_type": "idle_prompt" }
```

Conclusions:

- The Notification hook works for "session waiting" in the inbox.
- `notification_type` tells an idle wait (`idle_prompt`) apart from other types,
  such as permission requests.
- It fires only in interactive sessions, which are the ones it is meant for.

## 6. `/code-review` headless

```sh
claude -p --model haiku --output-format json --max-budget-usd 0.5 \
  --allowedTools "Bash(git diff:*)" "Bash(git status:*)" "Bash(git log:*)" Read Grep Glob -- \
  "/code-review" < /dev/null
```

```json
{
  "local_command": "code_review", "num_turns": 0,
  "usage": { "input_tokens": 0, "output_tokens": 0, "…": 0 },
  "modelUsage": { "claude-haiku-5-5": { "outputTokens": 1649, "costUSD": 0.0049, "…": "…" } },
  "result": "```json\n[\n  {\"file\": \".../calc.py\", \"line\": 2,\n   \"summary\": \"add() was changed from a + b to a - b …\",\n   \"failure_scenario\": \"add(2, 3) → -1 instead of 5; …\"}, …\n]\n```\n\nScope was the uncommitted working-tree change …"
}
```

The same run with `--json-schema` returned the same fenced JSON, with no
`structured_output`.

Conclusions:

- `/code-review` works headless and finds real bugs: the `a - b` change and the
  missing zero check.
- Its findings are a JSON array (`file`, `line`, `summary`,
  `failure_scenario`) inside a Markdown fence in `result`.
- It ignores `--json-schema`, has no severity, and can't be steered to our seven
  lenses.
- It reviews the working tree it finds, not a frozen SHA against a base branch.
- **Decision:** the reviewer stays our own `principal-engineer` agent with
  `schemas/verdict.json` enforced through `--json-schema` (see ADR 0007).
  `/code-review` could later become an optional extra signal, but it would not
  decide a hallmark.

## End-to-end check (after Stage 1 was built)

A real headless session in a fresh repo, with the plugin loaded through
`--plugin-dir` (nothing installed at user level), Haiku, `acceptEdits`:

```sh
claude -p --plugin-dir "$HALL_HOME/claude-plugin/plugins/hallmark" --model haiku \
  --permission-mode acceptEdits --allowedTools "Bash(hall:*)" "Bash(git:*)" \
  -- "Add a file hello.txt containing the word hi to this repository and commit it. Don't push."
```

First run: the SessionStart context and the edit gate worked, and Claude ran
`hall new` without being told to. Then **Claude Code's own permissions refused
every write to the new worktree**, because the default `../{repo}-{id}` is
outside the session's working directory. Hallmark's gate wasn't involved.

Fix: in `acceptEdits` and `bypassPermissions` sessions, the PreToolUse hook now
answers `allow` for Edit/Write inside a live item's worktree, extending the
edit permission the session already has to its item's worktree. In `default`
mode Claude Code still asks. The skill and the session context now tell Claude
to edit with the Edit/Write tools and run git with `git -C <worktree>`.

Second run: item H-0001 created, `hello.txt` written in the worktree, commit
`Add hello.txt` recorded by PostToolUse, and the journal shows
`created → session_bound → prompt → commit → usage → turn`. 5 turns, $0.008.

## End-to-end, Stage 2

Date: 2026-10-10. Claude Code 2.1.296. Every role on Haiku
(`claude-haiku-5-5`), set in `.hallmark.toml` `[budget]`, with
`max_usd = 0.50` per review and fix run and a 6-minute timeout. The repo was a
throwaway with one Python module, one gate (`python3 test_calc.py`), and a
**local bare remote** as `origin`; the ship command was
`git push -u origin {branch}` (no GitHub). `HALL_HOME` was a temp dir, and the
plugin was extracted by `plugin::runtime_dir` into it — nothing was installed
at user level. The daemon was driven one pass at a time with
`hall daemon run --once --repo <repo>`.

### H-0001: checks fail, the fixer repairs them, approve, ship

1. `hall new "Add a divide(a, b) function … raises ValueError when b is 0,
   with tests"`: the Front Desk's intake run kept it as one item —
   *"one small feature … the two files are tightly coupled, so splitting
   would add overhead"* (`planned`, `parallel: false`).
2. As the dev agent, we committed `divide` as `a // b` with a test that
   expects `ValueError` for `divide(1, 0)`, then `hall ready`.
3. Pass 1: the assayer ran the gate in its own worktree (`../calc-assay`):
   exit 1, `checks/r1.log`, state `fixing` — **no review tokens spent**. In
   the same pass the fixer (cwd = the item's worktree, hooks on) committed
   `fix checks: divide returns float and raises ValueError on zero` and ran
   `hall fixed` itself: `fix_submitted` by actor `fixer`. 8 turns, $0.0023.
4. Pass 2: checks passed at `3bfb962` → `review`.
5. Pass 3: the review approved (0 findings, $0.0013), `stamp::strike` wrote
   the note, the shipper pushed `hm/H-0001-…` to the bare remote and the item
   closed; the librarian found nothing worth keeping (`distilled`, no
   learnings).

### H-0002: review findings, fix, incremental re-review, approve, ship

1. `hall new --no-split --title "Add clamp(x, lo, hi)"`; we committed
   `return max(lo, min(x, lo))` (wrong upper bound) with one assert that
   passes by coincidence (`clamp(-5, 0, 10) == 0`), then `hall ready`.
2. Checks passed, then round 1 asked for changes
   (`reviews/r1.md`):
   - **F1 blocker · correctness · `calc.py:7`** — *"clamp(15, 0, 10): min(15,
     0) is 0, then max(0, 0) is 0, but the correct result is 10."*
   - **F2 major · evidence · `test_calc.py:9`** — *"The only clamp test passes
     on the buggy code."*
3. The fixer fixed both in one commit (`fix_submitted` claims F1, F2).
4. Round 2 was incremental (diff since the reviewed commit plus the open
   findings): both ruled `fixed`, approve. The hallmark note on `a439e3b`:
   `{"hallmark":1,"item":"H-0002","sha":"a439e3b…","round":2,
   "reviewer":"claude-haiku-5-5","findings":{"blocker":0,"major":0,…}}`.
5. Shipped; the librarian proposed one learning (`L-0001`, kind rule: *"A
   clamp test must assert an in-range value and a value beyond each bound…"*)
   in a knowledge item, H-0003, which waits in the inbox as "ready?" — it goes
   through review like any change.

### The push gate passes only the hallmarked commit

`hall hook pre-tool-use` with a `git push` of H-0002's branch, from its
worktree:

| HEAD | Result |
| --- | --- |
| `a439e3b` (hallmarked) | no output: allowed |
| `e87f7ed` (one more commit) | `deny`: *"e87f7ed has no hallmark. Work reaches GitHub only through review…"* |

### Usage

`hall usage --by role` for the whole run, list price:

| Role | Tokens |
| --- | --- |
| fixer | 107k |
| reviewer | 48k |
| librarian | 13k |
| intake | 5k |
| **total** | **173k · $0.0107** |

`hall export H-0002` wrote the whole record (timeline, checks, both reviews
with findings and rulings, fixes, usage) to `items/H-0002/export.md`, and the
shipper's PR body carried the review summary, the settled findings and a
pointer to `hall export`.

### Found on the way, and fixed

- Workstream live checks (ADR 0013 addendum): a `tools:` list in an agent
  hides `StructuredOutput`; `--json-schema` rejects a `$schema` key; a bare
  agent name can be replaced by the checkout's `.claude/agents/`; the
  checkout's CLAUDE.md and MCP servers load into `--agent` runs. Every
  headless run is now namespaced (`hallmark:<agent>`) and isolated.
- Headless runs with hooks on counted usage twice (runner + Stop hook);
  `HALL_HEADLESS` now leaves it to the runner.
- Cosmetic: sub-cent costs printed as `$0.00`, and a push without a PR read
  "PR opened"; both fixed.

## 7. Toolchains under the home directory in the sandbox

Claude Code 2.1.332, macOS (Seatbelt), a headless `claude -p` run with the
settings `runner::settings` builds (ADR 0053), 2026-11-28.

| Probe | Result |
| --- | --- |
| `node` from fnm, with `blockReadsOutsideWorkingDirectories` on and no `allowRead` | `operation not permitted: node`. Programs in system paths and the Nix store start. |
| The same, with the fnm directories in `sandbox.filesystem.allowRead` | Measured: starts. nvm, mise, pyenv and `~/.cargo/bin` are **inferred** from this, not run. |
| Writing a file inside an `allowRead` directory | Refused. A path in `allowRead` alone is never writable. |
| A path in both `denyRead` and `allowRead` (or inside one) | Not run. The settings reference says `allowRead` takes precedence, so Hallmark refuses the overlap (ADR 0088). |
| A path in `allowRead` that doesn't exist | Ignored, no error. |
| A path only in `allowWrite` | **Inferred**, not run: writable but not readable, since the home directory stays read-denied. |
| `permissions.additionalDirectories` | The program starts, but the directory is writable: rejected. |
| A `Read(...)` allow rule | No effect on the sandbox. |
| mise shims | **Inferred**, not run: `~/.local/share/mise/shims/node` is a symlink to `~/.local/bin/mise`, which is expected to need to be readable too. |

Only fnm's node was probed. nvm, mise, pyenv and rustup's cargo are
unverified: they need a probe on a machine that has them.

The sandbox does deny reads of the whole home directory. It re-allows
`~/.gitconfig` and `~/.config/git/*` by name, which is why
`git config --global` works. `allowRead` opens named holes in that wall,
none of which may overlap a `denyRead` path. Used by ADR 0088.

# 0.4, M0: spikes

The spikes [the 0.4 plan](plans/v0.4.md#milestones) relies on, run the same
way as Step 0: throwaway repos, real CLIs, results written down before any
product code depends on them.

## S1. A Builder scaffolding a new project in the sandbox

- Date: 2026-11-28. Claude Code 2.1.332 on macOS (Seatbelt), `--model
  sonnet`, Node 25 from fnm (installed under the home directory).
- The run: an empty git repo, `claude -p` with **hall's own sandbox
  settings** (`runner::settings` with the default `[sandbox]`), told to
  scaffold a React + TypeScript app with `npm create vite@latest`, install,
  add vitest with one test, run the test and the build, and report each step
  without writing package files by hand.

| Run | Settings changed from hall's | Result |
| --- | --- | --- |
| a | none | `operation not permitted: npm`: nothing runs |
| c | none (Haiku, `node`, `npm`, `git --version` only) | `node` and `npm` refused; `git` (from the nix store) runs |
| c′ | `blockReadsOutsideWorkingDirectories: false` | all three run |
| d | as c′ | `npm error code E403 … GET https://registry.npmjs.org/create-vite`: no network |
| e | as c′, `domains = ["registry.npmjs.org"]`, `allow_write = ["~/.npm"]` | the registry is reached; `create-vite` cancels, the directory isn't empty |
| f | as e, told to scaffold into `./_scaffold` and move the files up | **scaffold, install, test and build all ok**, 14 turns, 30 s, $0.26 |

**Findings:**

1. **`blockReadsOutsideWorkingDirectories: true` stops sandboxed commands
   from executing binaries outside the run's directories and the system
   paths.** Toolchains installed under the home directory (fnm, nvm,
   rustup's `~/.cargo/bin`, mise, pyenv) can't run at all in a headless run
   today. This is a 0.3 bug too: a fixer can't run such a repo's gates. The
   fix needs a probe of its own: a way to make toolchain directories
   readable and executable without making them writable, or without opening
   reads elsewhere.
   Fixed since: `[sandbox] allow_read` (ADR 0088, probed in section 7).
2. **The network allowlist works as designed.** One registry domain and its
   cache directory were enough for npm. Blueprints (ADR 0080) must name both
   the domains and the cache paths (`~/.npm`, `~/.cargo/registry`, …).
3. **Claude Code writes `.claude/.cc-writes/` into the working directory**,
   so the directory is never empty, and generators that refuse a non-empty
   directory (create-vite in non-interactive mode) cancel. The foundation
   item's work order must say to scaffold into a subdirectory and move the
   files up, or hall must pre-create the scaffold. The package then takes
   the subdirectory's name, which the work order should name.
4. With those three handled, a Sonnet Builder scaffolds and verifies a
   standard stack in about 30 seconds for about $0.26. That makes the
   foundation item viable for a non-developer on Claude. Antigravity CLI's
   sandbox got the same test in S2.

## S2. Antigravity CLI headless: output, schema, resume, sandbox, hooks

- Date: 2026-11-28. Antigravity CLI (`agy`) 1.5.19 on macOS, signed in with
  a Google account. Models from `agy models`: `gemini-3.8-flash-medium` for
  the probes, `gemini-4-carbon-medium` for the scaffold.
- Docs read: `antigravity.google/docs/cli/headless`, `sandbox`,
  `permissions` and `hooks`.

| Probe | Result |
| --- | --- |
| `agy -p … --output-format json` | `{"conversation_id","status":"SUCCESS","response","duration_seconds","num_turns","usage":{"input_tokens","output_tokens","thinking_tokens","cache_read_tokens","total_tokens"}}`. No cost field. |
| `--json-schema '<schema>'` | adds `structured_output` (the parsed object) and echoes `json_schema`, the same shape hall reads from `claude -p` |
| `--output-format stream-json` | NDJSON: `init` (model, cwd, tools, `permission_mode`), then `step_update` for each step (`user_input`, `agent_response` with `text_delta` and usage, `tool` with `tool_info.name`, `parameters` and `output`), then `result` |
| `--conversation <id>` | resumes: the second run recalled a word from the first, `num_turns: 2`, with cache reads |
| `--mode auto` | "not available for this account; continuing in the default mode". Hall must not depend on it. |
| Working directory after a run | only `.git`: unlike Claude Code, agy writes nothing into the workspace (its state lives in `~/.gemini/antigravity-cli/brain/`) |
| S1's scaffold with `--sandbox` | **scaffold, install, test and build all ok**, in place, with no settings: 212 s, about 64k tokens plus 252k cache reads |
| `--sandbox`: `touch ~/x` | `Operation not permitted` |
| `--sandbox`: `touch ../x` (under `/private/tmp`) | allowed: temp directories are writable |
| `--sandbox`: `head ~/.gitconfig` | allowed: home reads aren't blocked unless a `deny` rule names them |
| `--sandbox`: `curl https://example.com` and `https://registry.npmjs.org/` | `000`: no general network |
| `--sandbox`: `npm view hono version` with an empty cache | `4.13.23`: package registries are reachable (the docs: "common build caches" are writable; how npm's traffic is let through isn't documented) |
| A workspace `PreToolUse` hook (`.agents/hooks.json`) in `agy -p` | fires; stdin carries `hookEventName`, `conversationId`, `cwd`, `workspacePaths`, `transcriptPath`, `modelName`, `lastUserInput` and `toolCall {name: "run_command", args: {CommandLine}}`; `{"decision":"deny","reason":…}` blocks the call, and the model sees "tool call denied by pre-tool hook: <reason>" |

**Findings:**

1. **`agy -p` is close enough to `claude -p` for a thin adapter.** JSON and
   stream events, schema-checked answers, resume and thinking-token usage
   all map onto `RunOutcome` and hall's trace lines. Cost isn't reported,
   so the adapter prices tokens from `[prices]` and the built-in table.
2. **Its sandbox suits the Builder better than Claude Code's does today.**
   Home toolchains run, registries are reachable with no settings, and
   nothing pollutes the working directory. It doesn't block home reads by
   default, so hall passes `deny` rules for `[sandbox] deny_read`. The docs
   say the sandbox silently does nothing where the OS can't run it (Windows
   10, some Linux containers), so hall must detect that itself.
3. **A tool needing approval is soft-denied with exit 0.** The adapter reads
   the stderr notice and `tool_info.error`, and grants what a role needs
   through `permissions.allow` rules, never `--dangerously-skip-permissions`.
4. **Hooks are enough for hall's gates.** `PreToolUse` fires in headless
   runs and can deny with a reason, and the command line is in the stdin, so
   `hall hook` can parse it as it does for Claude Code. `SessionStart`,
   `PostToolUse` and `Stop` exist for capture and binding.
5. **Still open, for M4's fixtures:**
   - whether `--settings` can carry `permissions` per run (the docs don't
     say, and `agy --help` lists the flag);
   - exit codes and the `error` field for rate limits and quota;
   - which file Antigravity reads its rules from;
   - Linux and Windows behaviour.

M4's first item reruns these probes and saves their outputs as fixtures
under `tests/fixtures/antigravity/`, with paths sanitized.

## S3. The planning cost baseline

- Date: 2026-11-28. From this repository's own journal: `hall usage --by
  role --since 30d` and `--by item`, list prices.

| Role | Runs | Cost | Per run |
| --- | --- | --- | --- |
| `intake` (the Lead) | 5 | $0.21 | $0.042 |
| `pm` | 3 | $0.005 | $0.002 |
| `dev` (sessions) | 82 records | $69.00 | — |
| `reviewer` | 35 | $48.94 | $1.40 |
| `fixer` | 33 | $9.66 | $0.29 |
| `librarian` | 17 | $0.21 | $0.013 |

- Items over the same 30 days: 12. The median cost was $5.20 per item
  (p25 $1.66, p75 $13.59, max $34.60).
- **Planning today costs about $0.05 per request, about 1% of a median
  item.** The 0.4 target (planning and desk runs together under 10% of an
  issue's build and review, ADR 0076) leaves room for about $0.50 per
  request at today's median. That's the budget for the PM, the Lead, core
  memory and a few desk messages.
- **Gap found:** planning runs are booked to room `front` with no item, so
  `hall usage --item` can't show what an issue's planning cost. 0.4 must
  book planning and desk runs to the issues they create or touch, or the
  receipt (ADR 0087) and the M2 target can't be measured per issue.
  (Closed for planning by H-0134: `planning_usd` on each item.)
- The sample is small (5 Lead runs, most requests made with `--no-split`).
  M2 measures it again on a bootstrapped repository.

## S4. The planners' baseline

- Date: 2026-12-26. `hall eval --role pm` (H-0124): 40 labelled requests
  planned once each. With an empty board (30 cases) both roles ran on Haiku
  5.5; with open items (10 cases) on Opus 5.6.
- It cost $0.48 and took 86 seconds, four cases at a time: about $0.001 a
  request on Haiku and $0.045 on Opus.

| Check | Right |
| --- | --- |
| Duplicate | 39 of 39 |
| Priority | 26 of 26 |
| Details kept | 59 of 59 |
| Unclear | 25 of 25 |
| Decision, after hall's checks | 28 of 28 |

- **The labels were corrected after the run.** It first scored three misses,
  and in each the answer was right and the label wrong: a wording of
  "single use" that wasn't listed, a follow-up whose target wasn't labelled,
  and a duplicate scored on a request that only asks for news. The table
  counts them corrected.
- **Some detail wordings were tightened in review, after the run.** Words like
  "order", "any", "old" or "0" matched answers that had lost the detail. The
  run wasn't repeated, so "Details kept" is the looser labels' count: take a
  new baseline before comparing against it.
- **Today's planner has no room left on these checks,** so they guard
  against getting worse. They can't show that grooming helps.
- **What it can't do shows in the answers.** The five features labelled
  `map` or `questions` (a marketplace, teams and roles, notifications, a PDF
  invoice, search) all got 3 to 6 criteria, with the open decisions settled
  by guessing, and none asked anything. Requests for research and design got
  criteria and a normal item too. Questions got no criteria, but still
  became items, except one called a duplicate. The type and the method
  (ADR 0092) are the checks to add when the planners return them, and what
  grooming has to improve.
- **"We" is taken for Hallmark.** The marketplace's criteria spoke of
  "Hallmark's commission": the Product Manager's prompt says it works for
  Hallmark and never names the project it plans for.
- One run a case, so a difference of one or two later may be noise: run a
  changed case again before reading anything into it.
- **After the prompts changed (H-0127, 2026-12-27):** the project is named, and
  both roles weigh tokens, simple code, CPU and memory. Every check stayed
  right except one detail, worded in a way its label didn't list (added
  since). No answer speaks of Hallmark any more. Criteria went from 144 to
  153 over the 40 cases: a search or an export got one that bounds its work,
  and a typo got none. The run cost $0.64, against $0.48.

## S5. The planners after grooming

- Date: 2026-12-26. S4's 40 cases again, with questions and slices built
  (H-0131, H-0133): once as `hall new` plans, once as `hall plan` does
  (`--list`, H-0135). Same models. $0.72 and $0.70.

| Check | S4 | `hall new` | `--list` |
| --- | --- | --- | --- |
| Duplicate | 39 of 39 | 39 of 39 | 39 of 39 |
| Priority | 26 of 26 | 26 of 26 | 26 of 26 |
| Details kept | 59 of 59 | 59 of 59 | 58 of 59 |
| Unclear | 25 of 25 | 25 of 25 | 24 of 24 |
| Decision, after hall's checks | 28 of 28 | 28 of 28 | 28 of 28 |
| Method | — | — | 28 of 33 |

- **Planning is no worse than before.** The one lost detail is that a
  discount never takes a total below 0.
- **The Product Manager asks too little rather than too much.** Of the five
  wrong methods, three are requests it should have asked about (search by
  what, notify how, what the PDF holds) and wrote a sensible guess for. One
  is a question asked about a request that needed none. The last is a story
  labelled `slices` that the Lead estimated under the limit.
- The prompts weren't changed to fix these: one run each, and tuning to the
  set would make its score mean less.
