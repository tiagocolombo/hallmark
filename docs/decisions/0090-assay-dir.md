# 0090. The Assay Office's checkouts go in `assay_dir`

Status: Accepted, 2026-12-06. Amends 0018, 0026. Since 2026-12-27 it also
holds `<repo>-assay-base`, the base's latest commit for the planners to read
(H-0136), which amends the "cwd the main checkout" of 0024.

## Context

The Assay Office makes its checkouts next to the main checkout, at paths
fixed in code (ADR 0018, 0026):

- one kept checkout for each check slot: `../<repo>-assay`,
  `../<repo>-assay-2`, … up to `[parallel] checks`;
- one checkout for each review while it runs: `../<repo>-review-<id>`.

Item worktrees can go anywhere, because `worktree` is a setting. These
can't, although "nothing repo-specific is hardcoded" is a project rule. For
someone who keeps every project in one folder, each repo that uses Hallmark
adds two permanent folders there, and a third comes and goes with each
review (issue #204).

## Decision

- **One setting, `assay_dir`**, at the top level of `.hallmark.toml`: the
  directory that holds every checkout the Assay Office makes. It is relative
  to the main checkout (where `worktree` runs), absolute, or starts with `~/`.
  Its one placeholder is `{repo}`. The default, `".."`, gives exactly the
  paths of ADR 0018 and 0026, so nobody's checkouts move.
- **The names inside are fixed**: `<repo>-assay`, `<repo>-assay-<k>` and
  `<repo>-review-<id>`, as before. The slot locks (by slot number, in the git
  directory), the check logs and `git worktree list` read the same.
- **Checked when the file is read**: an empty value, or a placeholder other
  than `{repo}`, is a usage error, like a loosening `claude_args`.
- **Checked when it's used**: a directory inside the git directory is
  refused, and the checks or the review stop with that reason. That needs the
  repo's paths, so it happens when the assayer resolves the setting. A
  directory inside the main checkout is allowed; the docs say to ignore it in
  git.
- **Not a path template.** A template with `{slot}` and `{id}` can't say
  today's default (slot 1 has no number), a template without `{slot}` would
  put two slots in one folder, and a free path could name the main checkout
  or an item worktree, where `git checkout -f` and `git clean -fd` would
  delete work. With fixed names the last path part is always one of the
  assayer's own.
- **Not derived from `worktree`.** That setting is a command
  (`just worktree {branch}`, a team's own tool), so there is no directory to
  read from it. Someone who moves both sets the two keys together:

  ```toml
  worktree  = "git worktree add ../.worktrees/{repo}/{id} -b {branch}"
  assay_dir = "../.worktrees/{repo}"
  ```

- **No rule for a linked worktree's file.** ADR 0053 ignores a linked
  worktree's `claude_args` and `[sandbox]` when the main checkout has no
  `.hallmark.toml` (ADR 0012's fallback). `assay_dir` needs no such rule: the
  same file already supplies `gates`, which run as the person outside the
  sandbox, so a directory name adds no power.

## Consequences

- With the default, nothing changes.
- After a change, the next check or review makes new checkouts in the new
  directory, and the first checks there start with a cold build cache. The
  checks cache (keyed by tree, command, gates and OS) and the slot locks
  stay valid.
- The old slot checkouts stay on disk and registered with git until the
  person removes them (`git worktree remove --force ../<repo>-assay`, then
  `git worktree prune`), as the higher slots do today when
  `[parallel] checks` goes down. The sweeper removes only item worktrees
  (ADR 0040, sweep finished worktrees), and these hold build caches that
  can be large.
- The reviewer's confinement follows its working directory (ADR 0053), so it
  is the same wherever the review checkout is. A directory under a
  `[sandbox] deny_read` path would stop the reviewer reading its own
  checkout.
- Two repos with the same directory name that share one absolute
  `assay_dir` would want the same checkouts; the second stops with the
  existing "is not one of this repo's assay worktrees" error.
