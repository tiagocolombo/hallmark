# Installing Hallmark

Hallmark is one binary, `hall`, plus a Claude Code plugin that the binary
installs for you. You need `git` and [Claude Code](https://claude.com/claude-code)
(`claude`). `gh` is optional; it's used for GitHub issues and pull requests.

1. [Install `hall`](#1-install-hall), using one of the methods below.
2. [Set it up](#2-set-up) once per machine, then once per repo.

## 1. Install `hall`

### From a release

Every merge to `main` gets a version, but only some versions are published
as releases, so the latest release can be behind `main`
([ADR 0040](decisions/0040-a-version-for-every-merge.md)); `hall update`
then brings you up to date. Homebrew publishing is off (ADR 0023), so there
is no `brew` formula.

Each release has archives for macOS (Apple silicon and Intel), Linux (x86_64
and arm64, glibc; x86_64 musl) and Windows (x86_64), each with a `.sha256`
checksum. Each release also has the installer scripts below.

**macOS and Linux:**

```sh
curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/tiagocolombo/hallmark/releases/latest/download/hallmark-installer.sh | sh
```

**Windows (PowerShell):**

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/tiagocolombo/hallmark/releases/latest/download/hallmark-installer.ps1 | iex"
```

The installers put `hall` in `~/.cargo/bin` (`%USERPROFILE%\.cargo\bin` on
Windows) and add that directory to your PATH. Set `HALLMARK_NO_MODIFY_PATH=1`
to leave PATH alone.

To install by hand, download your platform's archive from the
[releases page](https://github.com/tiagocolombo/hallmark/releases), check it
against its `.sha256`, unpack it and put `hall` on your PATH.

### From source

With Rust 1.89 or newer, and a C compiler for the bundled SQLite:

```sh
# Straight from git:
cargo install --git https://github.com/tiagocolombo/hallmark --locked

# Or from a clone:
git clone https://github.com/tiagocolombo/hallmark.git
cargo install --path hallmark --locked
```

### With Nix

From a clone, with only nixpkgs:

```sh
nix-build nix                     # ./result/bin/hall
nix profile install --file nix
```

The flake (`nix build .#hall`) also builds `hall`, but it takes the dev shell
from a private input (`tiagocolombo/rig`), so evaluating it needs access to that
repository. Use the `nix` directory above instead.

Overlay users can use `overlays.default`, which adds `pkgs.hallmark`.

## 2. Set up

In the repository you want reviewed:

```sh
hall setup
```

That one command does every step and reports each one; it is safe to repeat:

1. **`hall` on your PATH.** Hooks and the daemon use its absolute path, but you
   type `hall`. When its directory isn't on PATH (`cargo install` into
   `~/.cargo/bin` on a machine whose Rust comes from Nix), setup links it into
   `~/.local/bin` if that is on PATH, or tells you the line to add to your
   shell profile. `hall doctor` checks it too.
2. **The Claude Code plugin** (skills, agents, hooks, schemas and MCP), written into
   Hallmark's data directory and installed at user level through a local
   marketplace, with hook commands that use the absolute path of this `hall`.
   Hallmark also sets up each [other engine](#coding-engines) it finds.
3. **The status line**: `statusLine` in `~/.claude/settings.json` points at
   `hall statusline`. The rest of the file is kept as it was. A status line of
   your own is kept too: that step is skipped and `--force` replaces it.
   `CLAUDE_CONFIG_DIR` is honored.
4. **The repo** (`hall init`): `.hallmark.toml` from the gates it detects and
   your answers, a stub `.hallmark/review.md`, the journal and a marked
   Hallmark section in `CLAUDE.md`, `AGENTS.md` and `GEMINI.md`. It keeps
   your other instructions and tells you which files to commit.
5. **Your user config**, `<user data dir>/hallmark/config.toml`, with the
   defaults, if you have none yet.
6. **The daemon** starts now. Setup also registers it to start at login
   with the PATH you ran `hall setup` from. Setup, `hall daemon start --at-login`
   and `hall daemon stop --at-login` leave the login service alone when you use a
   linked worktree build, change HOME, or use a different data directory,
   even with a permanent `HALL_HOME`. On Linux the service belongs to
   `~/.local/share/hallmark` even if you set `XDG_DATA_HOME`.
   If `claude` or `gh` aren't on that PATH,
   set `tools.claude` and `tools.gh` (`hall config set --user tools.gh
   <path>`). If your gates need a toolchain shell such as `nix develop`, wrap
   them (see [Configuration](configuration.md#gates-that-need-a-toolchain-shell)).
7. **A phone topic**: a private, random ntfy topic, if you have no phone
   channel yet, with how to subscribe.
8. **`hall doctor`** reports a login service that points to a missing
   binary or another Hallmark home. If you enabled start at login, the
   installed hall automatically repairs the existing definition using
   its own path and your default data directory. The running daemon
   does the same periodically and logs each repair. The same home and
   worktree restrictions apply. A main checkout build only reports faults.
   Neither check creates a missing service or repairs one after
   `hall daemon stop --at-login`. Other fixes go in `next`.
   Text and JSON show Claude
   and each engine selected by a role, vendor, budget or fallback once,
   plus every declared custom CLI and API provider. Repository-defined
   engines are probed only once the repository is initialized (`hall init`);
   in an uninitialized checkout, `hall doctor` checks only Claude, and when
   `hall setup` initializes a repository for the first time, its built-in
   `hall doctor` step also checks only Claude so a newly cloned
   `.hallmark.toml` cannot run custom commands or send keys before you
   review it. Run `hall doctor` afterwards to probe the repository's
   configured engines.

   Doctor checks CLI versions and sign-in status (saved credentials for
   Gemini and OpenCode). A CLI that answers but whose sign-in can't be told
   passes and says so. Custom commands must support `--version` without
   running a model. For direct APIs, doctor requests the model list (for
   OpenRouter, the key's status) with the configured environment or stored
   key. A key is required where a run would require it: the provider names
   `api_key_env` and isn't on loopback. No prompt is sent or tokens spent.

   A failed engine makes `healthy` false. Doctor reports suspensions, depleted
   credits and rate limits returned by these checks, along with active
   Hallmark cooldowns and role chains whose engines are all still limited.
   It leaves the cooldown file unchanged. A pass means no limit was reported. Some
   services only disclose a balance or enforce a quota during generation.

**The first time, on a terminal, `hall setup` asks first.** When you have no
user config yet, or the repo has no `.hallmark.toml`, the wizard offers to go
through every setting, section by section: the base branch, the gates and the
shell they run in (`nix develop`, devbox, mise, direnv), how work is shipped,
models and budget caps, merging, the Library, the sandbox, where `claude` and
`gh` are, notifications and the daemon. Each shows its default, so Enter keeps
it, `-` goes back to it and `?` explains it. Or skip for now: the defaults are
written, and nothing is asked again. The wizard writes nothing until you
confirm, and then runs the steps above. `hall setup --interactive` (or `-i`)
asks again any time, `--defaults` never asks, and off a terminal (a script, an
agent) nothing is asked. `hall init` on its own asks the same way about the
repo's settings. Every answer can also be set later with `hall config`; see
[Configuration](configuration.md#changing-settings).

`--dry-run` shows the plan without doing anything; `--no-statusline`,
`--no-daemon` and `--no-notify` skip a step. Each step also has its own command
(`hall setup claude [--statusline]`, `hall init`, `hall daemon start
--at-login`, `hall notify test`, `hall doctor`).

Restart Claude Code so it loads the plugin.

**In Hallmark's own repository**, `rig install` does all of it: it runs
`cargo install --path . --locked` and then `hall setup` from the installed copy.

### Coding engines

Open **Settings → AI engines** in `hall web` to check hooks, plugin and
skills, and MCP for each engine. **Set up Hallmark** installs or repairs
that engine and refreshes its status. Checking uses no model tokens.
From a terminal, `hall doctor` lists repairs for installed or configured
engines. Add `--dry-run` to any setup command to preview its changes.

| Command | User-level files |
| --- | --- |
| `hall setup claude` | Claude Code plugin in Hallmark's local marketplace |
| `hall setup antigravity` | Plugin under `~/.gemini/config/plugins/hallmark` with rules, skills, hooks and MCP |
| `hall setup codex` | `config.toml`, `hooks.json`, `AGENTS.md` and skills in `$CODEX_HOME` or `~/.codex` |
| `hall setup gemini` | Extension under `~/.gemini/extensions/hallmark` with `GEMINI.md`, skills, hooks and MCP |
| `hall setup opencode` | `opencode.json`, instructions, skills and `plugins/hallmark.js` under `~/.config/opencode` |

Restart the engine to load the changes. In Codex, use `/hooks` to trust
the hooks. If you move `hall`, rerun setup to refresh the absolute paths.

## Upgrading

### `hall update`

```sh
hall update            # install the latest main, unless this hall is it
hall update --check    # only say whether an update is available
```

`hall --version` shows the version and the commit this `hall` was built from.
`hall update` asks the repository for the latest commit on `main` with
`git ls-remote`, and when that isn't the commit this `hall` was built from, it
runs `cargo install --git … --rev <that commit> --locked --force` into the
`bin` directory this `hall` runs from. When the commits match, it changes
nothing and says so. Then it has the new `hall` rewrite the Claude Code plugin
(if you installed it) and restarts a running daemon on the new binary. A
daemon in the middle of a run (a review, a fix) finishes that run on the old
binary first, then restarts on the new one by itself: `hall update` says so,
and there is nothing for you to do. A daemon you stopped, before or after the
update, stays stopped
([ADR 0110](decisions/0110-the-daemon-comes-back-by-itself.md)). Restart
Claude Code afterwards.

The web app (`hall web`) has the same update: its **Update and restart**
button runs `hall update` and starts the new `hall web` on the same port and
token. A `hall update` run in a terminal doesn't touch a running `hall web`,
which keeps serving the old page until you stop it and run `hall web` again.

Main carries the versions: every merge is tagged `vX.Y.Z` on it, versioned
by semver from conventional commits
([ADR 0035](decisions/0035-semver-from-conventional-commits.md),
[ADR 0040](decisions/0040-a-version-for-every-merge.md)). `hall update`
reads the tags too, and names your version, the latest version and the version
it installed. It remembers the latest version, and when it is newer than your
`hall`, `hall doctor` and the start of each Claude Code session say so. A
session starts a background check at most once a day; `HALL_UPDATE_CHECK=off`
turns that off.

It needs `cargo` (or `tools.cargo` in your user config, or `HALL_CARGO`) and git access to the repository: git and
cargo both use your git credentials, and never prompt for them. `--source`
(or `HALL_UPDATE_SOURCE`) installs from another repository, such as a fork or
an SSH URL, and `--branch` from another branch. A `hall` installed with Nix,
or run from a build directory, is left to the tool that installed it. A `hall`
built without git (a crate tarball, the Nix package) doesn't know its commit,
so `hall update` always installs.

### By hand

Upgrade the binary the same way you installed it: rerun the installer, use
`cargo install … --locked --force`, `nix profile upgrade`,
or `rig install` in Hallmark's repo. Then **rerun `hall setup`**. The plugin is
embedded in the binary, so this refreshes the skills, agents and hooks to
match, re-points the hooks and the status line if `hall` moved, and restarts
the daemon when it runs an older `hall`. Then restart Claude Code.

### Upgrade notes

- **Gates have their own timeout.** They no longer run under
  `[budget.review] timeout`: each stops at `gates_timeout` (default 20m) or its
  own `timeout`. If you raised the review timeout for a slow gate, run
  `hall config set gates_timeout <value>`; `hall doctor` warns when it finds
  that. See [configuration](configuration.md).
- **Headless runs are sandboxed.** `claude_args` in `.hallmark.toml` is now
  refused (every `hall` command exits 2, and the hooks stay silent, so the
  edit and push gates are off in that repo's sessions until you fix it) when
  it holds `--mcp-config`, `--plugin-dir`, `--settings`, `--add-dir`,
  `--tools`, `--allowedTools` or a permission-bypass flag. Remove them.
  Fixer and dev runs can only write the worktree, temp and git directories,
  and reach no network host unless it is listed. A gate that writes
  `~/.cargo/registry` or `~/.npm`, or downloads packages, fails with
  "Operation not permitted": add the cache subdirectories to both
  `[sandbox] allow_write` and `allow_read` (a cache that is only in
  `allow_write` is writable but not readable) and the hosts to `domains`. A
  list you set replaces the default, so `allow_read` must also list the
  default entries you still use (see the default list in
  [configuration](configuration.md)). A
  command that fails with "operation not permitted: node" (or `cargo`,
  `python`) before it starts comes from a toolchain under your home
  directory that isn't in `[sandbox] allow_read`: add its directory to the
  default list, don't replace it. On
  Linux and WSL2 install bubblewrap and socat, or set `[sandbox] mode = "off"`.
- **Take `~/.cargo` out of `allow_write`.** Earlier docs advised listing it.
  It still works, but every sandboxed run can then write `~/.cargo/bin` (the
  programs you run, `hall` among them) and `~/.cargo/config.toml`. Replace it
  with `~/.cargo/registry` and `~/.cargo/git`.
- **`allow_read` and `deny_read` may not overlap.** An `allow_read` entry that
  equals, contains or lies inside a `deny_read` one is refused (`hall` commands
  exit 2). That includes the default `allow_read`: if your `deny_read` names a
  path in one of those directories, set `allow_read` to a list without it.

## Windows notes

- Use the PowerShell installer or the `x86_64-pc-windows-msvc` zip. `hall`
  needs no bash, Python or Node. Hooks call `hall.exe` directly.
- `git` and `claude` must be on PATH. Git for Windows is fine.
- A daemon started by `hall daemon start` runs with no console window, and so
  do the `git`, `gh`, `claude` and gate commands it runs. The `--at-login`
  task is started by Task Scheduler and shows one console window for as long as
  it runs; its children share that window and open none of their own.
- If `hall` lives under a path with spaces, setup quotes it in the hook and
  status line commands.
- `hall daemon start --at-login` registers the daemon with Task Scheduler.
- Moving `hall.exe` means rerunning `hall setup`.
