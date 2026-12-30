# 0110. Hall loads the Nix dev shell for sandboxed agy runs

Accepted. Amends ADR 0103.

ADR 0103 gave `agy`'s sandbox a `write_file` rule for the Nix daemon's socket.
On macOS that rule doesn't open a Unix socket, so every
`nix develop --command <cmd>` gate failed with "cannot connect to socket", and
fixer runs were held with their edits unchecked.

## Decision

**Hall enters the dev shell on the host, before the run, and passes its
variables on.** It does so for a sandboxed run on macOS or Linux that is
permitted a `nix develop --command <cmd>` (or `-c`) command. The gate itself
still runs inside the sandbox: `agy` finds a small, read-only `nix` script
first on `PATH`, which starts `<cmd>` directly. Everything else given to that
script goes to the real `nix`. The run may also type `<cmd>` by itself.

**Only the main checkout's flake runs on the host.** Entering a shell runs the
flake's `shellHook` outside the sandbox, so a branch must never supply it:

- `nix develop` runs in the main checkout, never in the worktree;
- the worktree's `flake.nix` and `flake.lock` must be identical to the main
  checkout's, and the configuration must come from there (ADR 0012);
- it gets no variable that the run itself is denied (`remove_env`), can't
  write the lock file, and stops after two minutes or the run's own time
  limit.

When any of this doesn't hold, or the shell fails, nothing is loaded and the
run goes on as in ADR 0103: the gate is refused and the next engine takes over.
There is no setting to skip these conditions.

**Only the default shell is loaded.** `nix develop .#ci --command <cmd>`, or one
with other options, goes to the real `nix`.

The run keeps its own temporary directories, because the shell's are outside
the sandbox. In every other variable but `PATH`, paths into the main checkout
are changed to the worktree's, so `$PWD/target` is the item's own.

`PATH` also decides what starts on the host, so a branch must not add to it:

- it keeps the main checkout's directories: `$PWD/bin` from a `shellHook` is
  the main checkout's `bin`, never the worktree's;
- entries that aren't absolute, such as `./bin`, are dropped;
- the shell's programs come before the host's;
- `agy` itself is looked up on the host's own `PATH`, not the shell's.

## Consequences

- An item that changes `flake.nix` or `flake.lock` can't run its Nix gates
  under `agy` until it is merged.
- A file the flake reads, such as `rig.toml`, isn't compared. The run gets the
  main checkout's version of the shell, and the checks after it, which run
  `nix develop` in the worktree, use the item's.
- Each such run spends the time it takes to enter the shell.
