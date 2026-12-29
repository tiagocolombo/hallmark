# 0103. Headless agy runs can run the gates, or say they couldn't

Accepted. Amends ADR 0101.

`agy`'s sandbox refused to start `nix` (`zsh:1: operation not permitted:
nix`), so fixer and Delivery runs edited blind. They then stopped without a
commit, or committed unchecked work (H-0162).

## Decision

**The repo's `[sandbox]` reaches `agy` too.** Unless `mode = "off"`, every
`agy` run gets these `--settings` allow rules. A read-only run that is permitted
no gate or `dev_command` gets only the `read_file` ones: it has nothing to run,
and `agy` would let its edit and web tools use the others.

| Setting | Rule |
| --- | --- |
| `allow_read` | `read_file(...)` for the path and what is in it |
| `allow_write` | `write_file(...)` for the path and what is in it |
| `unix_sockets` | `write_file(...)` for the socket itself |
| `domains` | `read_url(<host>)` |

`--sandbox` stays on, `deny_read` stays denied, and `unsandboxed(*)` is denied,
so no command can ask to run outside the sandbox.

**A permitted gate or `dev_command` brings what it needs.** Hall reads the
command's text and looks its program up on `PATH`; it runs nothing and calls
no model.

- Any command: read its own program, and the file a link leads to.
- `nix`: read `/nix/store`, `/nix/var/nix/profiles` and `~/.nix-profile`, read
  and write `~/.cache/nix`, and connect to the Nix daemon's socket. Because
  `agy --sandbox` (macOS Seatbelt) cannot open Unix domain sockets via
  `write_file(...)` rules, when a sandboxed Unix run has a permitted
  `nix develop --command <inner>` (or `-c`) gate and `flake.nix` is present,
  Hall pre-loads the dev shell environment on the host (`nix develop --command
  env -0`), adds a read-only `nix` shim to `PATH` that execs `<inner>` directly
  inside `agy --sandbox`, and also permits `<inner>` directly.
- `cargo`: read `~/.cargo/bin` and `~/.rustup`, read and write
  `~/.cargo/registry` and `~/.cargo/git`. Never `~/.cargo`, which holds
  registry tokens (ADR 0088).

Anything else a command needs goes in `[sandbox]`, as for Claude Code. A run
that isn't allowed the command gets none of this, and neither does a
configuration that comes from a linked worktree, which an agent can edit.

**A blocked gate fails the run.** When a writer's last try at a permitted
command was refused, by the sandbox or by `agy`'s permissions, the run fails
with "could not run a gate in the engine's sandbox", whatever it reported. The
next engine in the fallback chain takes over, even when the worktree changed:
the edits are made and only their check is missing. Other launch failures still
need an unchanged worktree. When no later engine finishes, the blocked gate is
the run's failure, even if another engine is rate-limited. With no fallback, the
edits stay in the worktree. A fixer or Delivery run that addresses CI or
comments isn't started again over them: the item is held, and the hold names the
refused gate. A Builder goes on from its own uncommitted edits, and a conflict
rebase is aborted and tried again.

Hall recognises a refusal by a line of output from the shell, `nix` or `cargo`.
`nix`'s and `cargo`'s own errors, and a shell line that names a permitted
command's program, count wherever they stand, since the typed line may print
more after them. Another shell line counts only as the last one. A test that
prints "operation not permitted" while failing isn't a refusal.
A sandbox refusal counts when the command is typed some other way too, if its
program is one that a permitted command starts with. A retry that `agy` denies
ran nothing, so it clears no earlier refusal.

## Unverified

No live `agy` run has checked these rules. That its sandbox takes paths,
sockets and hosts from `read_file`, `write_file` and `read_url` rules, and that
`unsandboxed` is an action it knows, is still to be probed (docs/spikes.md S2).
If one of them doesn't hold, the gate is refused and the run fails over as
above.

`agy` applies `write_file` rules to its own edit tool as well, so `allow_write`
is a little wider there than for Claude Code, whose file tools stay in the
worktree. `local_binding` has no `agy` rule and isn't passed on.
