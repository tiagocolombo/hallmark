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
home directory (`docs/spikes.md`, S1).

The probes found:
- `sandbox.filesystem.allowRead` makes a directory readable and runnable
  by commands, and not writable;
- `denyRead` still wins inside it;
- paths that don't exist are ignored.

`permissions.additionalDirectories` also lets the program run, but it makes
the directory writable, so it was rejected. A `Read(…)` allow rule had no
effect on the sandbox.

The probes also showed that sandboxed programs could already read home
files that `deny_read` doesn't name: `git config --global` reads
`~/.gitconfig` in 0.3. The read block covers file tools, and commands that
name a path outside the run; it isn't a filesystem wall. `deny_read` is the
line that matters for secrets, and it is unchanged.

## Decision

- `[sandbox] allow_read` lists the paths a run's commands may read and run
  programs from, never write. It is passed as the sandbox's
  `filesystem.allowRead`.
- **The default** names where common version managers and installers put
  their programs: fnm (its versions and multishells), nvm, Volta, Bun,
  Deno's `bin`, cargo's `bin` and rustup, mise, asdf, pyenv, rbenv, SDKMAN,
  Go's `bin`, and a Nix profile.
- **The default avoids credentials:** `~/.cargo/bin`, never `~/.cargo`,
  which holds registry tokens. A test checks that no default overlaps
  `deny_read`.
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
