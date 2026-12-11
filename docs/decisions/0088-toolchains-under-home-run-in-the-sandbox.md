# 0088. Toolchains under the home directory run in the sandbox

Status: Accepted, 2026-11-28. Amends 0053.

## Context

ADR 0053 sets `permissions.blockReadsOutsideWorkingDirectories` on every
headless run, so file tools read only inside the run's directories. With
Claude Code 2.1.332, the same setting also keeps sandboxed commands from
**starting** a program outside the run's directories, the system paths and
the Nix store. A `node` from fnm or nvm, a `cargo` from rustup, or a
`python` from pyenv fails with `operation not permitted: node` before it
runs, so a fixer can't run the gates of a repo whose toolchain lives in the
home directory (`docs/spikes.md`, spike 7).

The probes (spike 7) found:
- `sandbox.filesystem.allowRead` makes a directory readable and runnable
  by commands, and not writable;
- paths that don't exist are ignored.

What Claude Code does with a path in both `denyRead` and `allowRead` was
not run, and its settings reference says `allowRead` takes precedence.

`permissions.additionalDirectories` also lets the program run, but it makes
the directory writable, so it was rejected. A `Read(…)` allow rule had no
effect on the sandbox.

The sandbox denies reads of the whole home directory, and re-allows a few
files by name (`~/.gitconfig`, `~/.config/git/*`), which is why
`git config --global` works. `allow_read` adds named holes to that wall.
A cache that a toolchain reads (`~/.cargo/registry`) is not readable
through `allow_write` alone: it must be in `allow_read` too. `deny_read` is
the line that matters for secrets, and it is unchanged.

Only fnm's node was probed. nvm, mise (and its shims), pyenv and rustup's
cargo are **unverified**: the default list is inferred from where they
install, not measured.

## Decision

- `[sandbox] allow_read` lists the paths a run's commands may read and run
  programs from, never write. It is passed as the sandbox's
  `filesystem.allowRead`.
- **The default** names where common version managers and installers put
  their programs: fnm (its versions and multishells), nvm, Volta, Bun,
  Deno's `bin`, cargo's `bin`, `registry` and `git` and rustup, mise (and
  `~/.local/bin`, where its binary lives), asdf, pyenv, rbenv, SDKMAN,
  Go's `bin`, and a Nix profile.
- **The default avoids credentials:** `~/.cargo/bin`, `~/.cargo/registry`
  and `~/.cargo/git`, never `~/.cargo`, which holds registry tokens. A test checks that no default overlaps
  `deny_read`.
- **The two lists never overlap.** An `allow_read` entry that equals,
  contains or lies inside a `deny_read` one (after expanding `~`) is refused
  when `.hallmark.toml` is read. For a wildcard `deny_read` pattern, the
  entry is checked against the directory the pattern starts in and what it
  matches; a file deeper inside an entry is not looked for.
- **A list you set replaces the default**, as for `deny_read` and
  `remove_env`.
- `blockReadsOutsideWorkingDirectories`, `allow_write` and `deny_read` are
  unchanged.

## Consequences

- Gates that use a toolchain from a version manager run in fixer and dev
  runs without turning the sandbox off.
- Those directories become readable by a run's commands. They hold
  programs and libraries, not secrets, and no write is allowed there.
- A toolchain somewhere else needs its directory added. The configuration
  and install docs say how to recognise the error.
- Native Windows runs have no sandbox, so the setting has no effect there.
