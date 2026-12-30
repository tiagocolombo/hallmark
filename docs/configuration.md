# Configuration

`.hallmark.toml` is optional. `hall init` writes one with the gates it detects.
`hall` reads it from the main checkout, never from an item's worktree, so an
item can't change its own gate
([ADR 0012](decisions/0012-config-from-the-main-checkout.md)).
`hall schema config` prints the full schema.

## Changing settings

You never need to edit the TOML by hand
([ADR 0033](decisions/0033-configurable-setup.md)).

- In the web app (`hall web`), **Settings** opens on a six-step setup wizard
  (AI engines, who does what, limits, automation, your project, notifications)
  with *All settings* and *System* beside it
  ([ADR 0104](decisions/0104-the-setup-wizard.md)). The engines step checks
  installed CLIs and sign-in status without running a model, and shows
  copyable install/sign-in commands when anything is missing. For Claude, pick
  an exact model (Opus 5.6) or the latest of a kind (`opus`, which moves to
  each new version); *Another model…* takes any name. *One AI for everything*
  offers the same list, or a mix that suits each job. Every setting
  saves automatically on change, blur or Enter (Escape restores the saved
  value, clearing a field returns it to the default, and invalid values stay
  visible with a plain message without touching the file). The automation step
  explains [the sandbox](#the-sandbox): what it covers and doesn't, and each
  `[sandbox]` setting in plain words with its default, with a warning on the
  ones that loosen it.
- The terminal setup wizard asks about every setting, section by section, each with
  its default: Enter keeps it, `-` goes back to the default, `?` explains it.
  It runs on a terminal when Hallmark is first set up: `hall init` in a repo
  without `.hallmark.toml` asks about the repo's settings, and the first
  `hall setup` (no user config yet) asks about everything, your tools and
  notifications included. Its first question offers to skip for now: then a
  basic file with the defaults is written, and `hall setup --interactive`
  asks again whenever you like. `--defaults` writes the defaults without a
  question, and nothing is asked off a terminal. The wizard writes nothing
  until you confirm
  ([ADR 0055](decisions/0055-the-setup-wizard-asks-first.md)).
- `hall config` reads and writes any single key. It keeps the file's comments
  and checks each value before writing.

```sh
hall config list                  # every key, its value, and where it comes from
hall config list budget           # only keys under budget
hall config get ship
hall config set budget.daily 4M
hall config set gates "make test" "make lint"   # a list takes several values
hall config set claude_args -- --verbose        # `--` before values that start with -
hall config unset budget.daily    # back to the default (4M)
hall config set budget.daily none # no daily cap
hall config set --user tools.gh /opt/homebrew/bin/gh
```

Repo keys go to the main checkout's `.hallmark.toml`. Commit them like any
other change. `--user` keys go to your user config,
`<user data dir>/hallmark/config.toml`, which `hall setup` creates with the
defaults, along with keys only it has, such as `tools.*`. In Claude Code, ask
Claude to "set up Hallmark" and the
`hallmark-setup` skill walks you through the same questions.

Two keys are kept in neither file, because they belong to the project on your
machine. `hall config` writes them to the project registry:

- `autopilot`: who starts backlog items (`manual`, `assisted` or `autopilot`,
  [ADR 0084](decisions/0084-the-builder-autopilot-and-acceptance.md)). On
  `autopilot`, the default, the daemon starts them, within `[plan] wip`; on
  the other two, you do. A project registered before `autopilot` was the
  default for every project keeps its level, such as `assisted`, shown with
  the source `project`; `hall config unset autopilot` moves it to the default
  ([ADR 0102](decisions/0102-every-project-starts-on-autopilot.md)). A
  repository that isn't registered is on `assisted`.
- `target`: where finished work goes
  ([ADR 0083](decisions/0083-shipping-targets.md)). `github` ships with the
  `ship` command; `local` merges it into the base on this machine, and is
  refused while the repository has an `origin` remote. A repository you added
  ships with its `ship` command until you set `target` to `local`; adding an
  `origin` later sends its work to the `ship` command again; `hall
  config unset target` goes back to that.

## Defaults

```toml
base        = "main"
worktree    = "git worktree add ../{repo}-{id} -b {branch}"
assay_dir   = ".."          # where the Assay Office keeps its check and review checkouts
branch      = "hm/{id}-{slug}"
ship        = "git push -u origin {branch} && gh pr create --base {base} --head {branch} --title {title} --body-file {body_file}"
update      = "git push --force-with-lease={branch}:{pr_head} origin {branch} && gh pr edit {pr} --base {base}"
review_comment = "gh pr comment {pr} --body-file {review_file}"   # every review is a PR comment; "" for none
gates       = []
gates_no_cache = []         # gates never served from the checks cache
gates_timeout = "20m"       # each gate is killed after this
fixer       = "claude -p"   # or another fix engine, run in the worktree
builder     = false         # true: items no session works on are built by headless runs: see "The Builder"
claude_args = []            # extra arguments for every headless claude -p run, never ones that loosen it
dev_commands = []           # what headless dev runs may run besides the gates
max_rejects = 3             # rejected reviews before the item is escalated to you
max_nits    = 3             # nits a review may record; the rest are dropped (ADR 0058)
verify      = "off"         # or a model ("sonnet"): refutes blocking findings before the fixer sees them (ADR 0062)
verify_exec = false         # true: verifier may run scoped test/spec/verify commands inside [sandbox] (ADR 0098)
verify_command = ""         # optional live-app smoke command run by `hall verify` (ADR 0098)
max_check_failures = 3      # failed checks in a row before the item is held for you; 0 for never
auto_ready  = true          # propose-ready goes straight to review when nothing is left to confirm
stuck_after = "30m"
sweep_branches = false      # true: the sweeper moves the branches of finished items to refs/hallmark/items/<id>
lenses      = "all"
security_review = []        # paths whose changes get a second, security-only review pass (ADR 0064)
rules       = ["CLAUDE.md", "AGENTS.md"]

[parallel]                     # how many of each run at once, per repo
checks = 2
review = 4
fix    = 4
ship   = 2

[capture]
mode = "gate"   # gate: edits need an item · ask: Claude asks you · off
free = ["docs/", "*.md"]   # paths that need no item
push_guard = "strict"      # or "parse": see "The push guard" below
push_allow = []            # scripts the strict guard lets through, as prefixes: ["make release"]

[sandbox]                   # what every headless claude -p run may reach: see "The sandbox"
mode          = "auto"      # or "required", "off"
allow_write   = []          # paths its commands may write besides the worktree, temp and git dirs
allow_read    = ["~/.local/share/fnm", "~/.local/state/fnm_multishells", "~/.nvm", "~/.volta",
                 "~/.bun", "~/.deno/bin", "~/.cargo/bin", "~/.cargo/registry", "~/.cargo/git",
                 "~/.rustup", "~/.local/bin", "~/.local/share/mise", "~/.asdf", "~/.pyenv",
                 "~/.rbenv", "~/.sdkman", "~/go/bin", "~/.nix-profile"]
                            # toolchains and caches its commands may read and run, never write.
                            # Literal, ~ or absolute paths; globs don't match.
deny_read     = ["~/.ssh", "~/.aws", "~/.azure", "~/.config/gcloud", "~/.config/gh",
                 "~/.docker/config.json", "~/.gnupg", "~/.kube", "~/.netrc", "~/.npmrc",
                 "~/.claude.json", "~/.claude/.credentials.json"]
domains       = []          # hosts its commands may reach; none by default
private_caches = false      # true: packages download into the item's own folder, not your caches (not for a sandboxed Codex)
unix_sockets  = []          # sockets its commands may connect to
local_binding = true        # its commands may listen on localhost
remove_env    = ["SSH_AUTH_SOCK", "GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN",
                 "GITHUB_ENTERPRISE_TOKEN", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY",
                 "AWS_SESSION_TOKEN"]

[merge]                     # the merger: shipped PRs merge without you
mode       = "off"          # or "auto"
command    = "gh pr merge {pr} --squash --match-head-commit {pr_head}"
require_ci = true           # false: merge without waiting for CI
update     = "files"        # or "conflicts": rebase only when GitHub says it conflicts
lit        = []             # paths a person merges, as globs
one_approval  = []          # paths that need one person's approval on the PR (ADR 0063)
two_approvals = []          # paths that need two
needs_person  = "hold"      # or "note": the reviewer's request for a person is written on the PR, not waited for (ADR 0072)

[intake]
split          = "auto"   # or "off": no Front Desk, one item, no criteria
max_parts      = 4
max_item_lines = 400      # the Lead folds a request into an open item only below this, and slices a larger one (ADR 0068)

[plan]
wip = 3                   # items in development or waiting for you before `hall start` refuses another; 0 for no limit

[budget]                       # runs are capped by default too (per-run max_usd)
daily           = "4M"     # the whole loop, per UTC day; "none" for no cap
per_item        = "800k"   # weighted by price (a cache read counts a tenth), or "$15"; "none" for no cap
review_model    = "opus"
fix_model       = "sonnet"
intake_model      = "sonnet"   # the Product Manager and the Lead (ADR 0068)
intake_fast_model = "haiku"    # both, when no other item is open; a [budget.intake] model wins over it
librarian_model   = "haiku"
build_model       = "sonnet"   # the Builder (ADR 0084)
# [budget.review] max_usd = 3.0 (or "none"), daily = "2M", effort = "high", timeout = "20m"

[extensions]                # skill packs by other authors: `hall extensions`
# mattpocock = ["planner", "developer", "reviewer", "fixer"]

[library]
search         = "builtin"   # or "qmd"
# collection   = "hallmark-<repo>"   # the qmd collection
briefing_limit = "6k"        # tokens; a low-effort review gets 2k, a medium one 4k
auto_accept    = []          # kinds that skip your approval: rule, false-positive, map, decision
retire_after   = "90d"
dir            = ".hallmark/knowledge"   # committed learnings: what `hall library import` reads
commit         = false       # true: keep the Library and the Gazette in the repo too (ADR 0066)
gazette_dir    = "docs/gazette"          # where `commit = true` puts Gazette pages
# Learnings live in <git-common-dir>/hallmark/library/; reviews read only that store.

[specs]                     # built-in zero-JVM TLA+ model checking (ADR 0097, ADR 0098)
mode             = "auto"      # auto | on | off
dir              = "specs"     # where .tla / .cfg files live
runner           = "builtin"   # builtin (everystate) | tlx | tlc
paths            = []          # globs that always trigger formal-spec review
max_memory       = "512m"      # -Xmx cap per isolated model-checker subprocess
traces           = "specs/traces"  # optional directory of test-emitted *.jsonl traces
check_coverage   = true        # fail if any TLA+ action has generated == 0
conform_hidden   = 0           # default -hidden step budget for automatic trace conformance
conform_stutter  = false       # allow action-less trace observations to match unchanged state
check_invariants = false       # true: also run `hall spec audit` during `hall spec check`

[contracts]                 # locked verification contracts (ADR 0097)
locked           = ["specs/**", "tests/e2e/**"]
require_approval = "one_approval"   # one_approval | two_approvals | lit | off
```

**Records in the repo** ([ADR 0066](decisions/0066-records-in-the-repo.md)).
The Library and the Gazette are local by default. With `[library] commit =
true`, accepted learnings go to `dir` and each closed or dropped item's Gazette
page to `<gazette_dir>/<id>.html`. Proposed learnings stay local, and usage
counts are left out so reviews don't change the files. The librarian commits
them in a records item, an ordinary item titled `Records: …`, which is
checked, reviewed, shipped and merged like any other work. Nothing is written
to the base directly. Until a records item has shipped, each waits for
your `hall ready`, so turning this on by mistake publishes nothing. After
that, one records item at a time carries whatever the base is missing. A page is copied again
when it was reprinted from more events (its PR merged), not when only the
hall that printed it changed. A records item you drop doesn't come back until
something else changes. Pages can describe security findings in detail and
inline their images, so think twice in a public repository.

## Merging

The merger is the Delivery office's last step: with `mode = "auto"` it merges
each shipped PR once it is ready, one at a time per base, so nobody has to
press Merge ([ADR 0048](decisions/0048-the-merger.md)). It is off by
default: turning it on is the loop's switch from lit to dark, and you choose
it per repo. `hall queue` shows the order and why each PR waits, on or off.
With it on, the queue also owns bringing PRs up to date: a PR that conflicts
or is behind on its own files is rebased only at its turn, once the earlier
PRs that touch the same files have merged, and the delivery watch no longer
reopens conflicting PRs itself ([ADR 0050](decisions/0050-the-queue-updates-prs-at-their-turn.md)).

| Key | Default | What it does |
| --- | --- | --- |
| `merge.mode` | `off` | `auto`: the merger merges, and brings each PR up to date at its turn. `off`: you merge, and the Delivery office rebases a PR as soon as it conflicts. |
| `merge.command` | `gh pr merge {pr} --squash --match-head-commit {pr_head}` | Merges one PR, run in the main checkout. Placeholders: `{pr}` (the PR's URL) `{pr_head}` (the hallmarked head it must still be at) `{branch}` `{base}` `{id}` `{title}`. When GitHub requires its [asynchronous stack API](https://docs.github.com/rest/pulls/pulls#merge-a-pull-request-asynchronously), Hallmark uses the command's `--squash`, `--merge` or `--rebase` flag (also `-s`, `-m`, `-r`), defaulting to squash. |
| `merge.require_ci` | `true` | Wait for the PR's CI to pass at the shipped head. `false`: merge once the PR is hallmarked, mergeable and up to date, whatever CI says, and a base tip with no check runs is green at once instead of waited on for five minutes. |
| `merge.update` | `files` | When a PR is rebased before it merges. `files`: whenever the base moved on a file it touches, so CI tests exactly what lands, and PRs on shared files go one after another. `conflicts`: only when GitHub says it conflicts; a PR GitHub merges cleanly, with green CI, merges as it is, and the base's own CI catches a bad combination ([ADR 0051](decisions/0051-merge-clean-prs-and-stop-the-line.md)). |
| `merge.lit` | `[]` | Paths a person merges, as globs relative to the repo root (`.github/`, `release-plz.toml`). A PR that touches one waits in your inbox (`lit`); `hall retry` lets the merger merge that head. |
| `merge.one_approval` | `[]` | Paths that need one person's approval before the merger merges a PR that touches them ([ADR 0063](decisions/0063-risk-tiers.md)): an approving review on GitHub by an owner, member or collaborator, of the PR's current head (an earlier head's, or a stranger's, doesn't count), or your `hall retry` on the hold, which counts as one. Until then the PR waits in your inbox like a `lit` one, saying how many approvals it has. |
| `merge.two_approvals` | `[]` | Paths that need two people's approvals (`src/billing/**`, an installer). Your `hall retry` counts as one. |
| `merge.needs_person` | `hold` | What the reviewer's request for a person (`needs_person`) does when the merger is on ([ADR 0072](decisions/0072-the-reviewers-request-can-be-a-note.md)). `hold`: it counts as one approval needed, and the PR waits like a `one_approval` one. `note`: the PR merges like any other, and the request is written in its `## Risk` and in `hall queue`. `lit` and the approval paths hold either way. |

The change sets its tier, not its author. Besides the paths, the reviewer
can ask for a person on any change (`needs_person` in its verdict, with a
reason: billing, auth, a release workflow, data that can't be got back, a
pattern others will copy); that counts as one approval needed, unless
`merge.needs_person = "note"`, which only writes it down. The tier
and the reason are the PR description's `## Risk`.

A PR is ready when its head is the commit Hallmark shipped and carries a
hallmark, GitHub calls it mergeable, CI passed at that head (unless
`require_ci = false`), nobody asked for changes, nothing it depends on is
still open, it touches no `lit` path, it has the approvals its tier asks
for, and it is up to date: it contains its
base, or the commits it lacks touch none of its files (with
`update = "conflicts"`, GitHub calling it mergeable is enough). A PR waits
for the PR it is stacked on, and for any PR its description or commits name
with `Depends on #N`, `Blocked by #N` or `After #N` until it merges. When
`#N` is an issue, the PR waits until the issue is closed. Otherwise the
oldest PR goes first.

**The merger stops the line.** In either mode, before it merges into a base
or rebases a PR onto it, the merger reads the check runs on the base's tip.
If one failed (`failure` or `timed_out`; a cancelled or running one doesn't
count), nothing merges into that base and nothing is rebased onto it, and
your office shows `base_red` with the checks that failed. Fix the base, or
re-run a flaky check: the next pass after the tip is green carries on, and
the entry leaves. A PR that fixes the base can't pass the stopped queue: merge
it by hand with your own `[merge] command` (the entry shows it). While the
tip's checks are still running, or haven't started (a tip with no check runs
counts as running for five minutes, then as green, so a repo with no CI on
the base still merges; with `require_ci = false` it is green at once, and
`hall queue` says "no CI on main"), the merger doesn't merge into the base (rebases go
on), so each merge's CI finishes before the next lands. A job waiting on a
person (`waiting`, such as a protected environment's approval) isn't
running, and checks still running after six hours stop holding the line (the
log says so once). A red base stays in your office while the checks on its
new tip are running. When GitHub can't be read,
the merger goes on, and `hall queue` says the guard is off for that base
(a base already stopped at the same tip stays stopped).

**Choosing `update`.** `files` keeps the base green by construction, at the
cost of one rebase, gate run and CI run per PR on shared files. A repo where
nearly every change touches the same docs pays that for each PR in turn.
`conflicts` merges those PRs one CI run apart, and relies on the base's CI
running on every push and on the stop-the-line guard: a bad combination stops
the queue after its own CI run, instead of being prevented.

**The PR's author can't approve it.** GitHub refuses an approving review
from the PR's author, and Hallmark posts none: the hallmark is the approval.
When the base branch requires an approving review, merge with an account that
may bypass it, such as the repository owner's, by adding `--admin`:

```toml
[merge]
mode    = "auto"
command = "gh pr merge {pr} --squash --admin --match-head-commit {pr_head}"
lit     = [".github/", "release-plz.toml"]
```

`--admin` also skips required checks, so `require_ci = false` with it merges
a PR whose CI is red, and only the base branch's own CI says so afterwards.

Keys Hallmark doesn't know are ignored, so a file written for another version
still loads. That includes `reviewer`, which earlier versions listed but never
read: the review always runs through `claude -p` (the principal-engineer
agent), and only the fix engine can be swapped, with `fixer`. A file that
still sets `reviewer` loads as before; delete the line when convenient.

## Branches of finished items

The sweeper removes the worktree of each finished item and keeps its branch
([ADR 0040](decisions/0040-sweep-finished-worktrees.md)), so `git branch`
lists every item there ever was. With `sweep_branches = true`, it also moves
the branch of each item that is over out of `git branch`, to a ref of its own
([ADR 0091](decisions/0091-the-sweeper-moves-finished-branches.md)):

```
refs/heads/hm/H-0042-retry-webhooks   ->   refs/hallmark/items/H-0042
```

- **Which items.** Those that are over: the PR merged or closed, shipped with
  no PR to watch, dropped, or a part merged into its parent. Only branches
  Hallmark made (`hall new`): an adopted branch is yours. Never a branch a
  worktree has checked out (a dirty worktree the sweeper kept, a drop with
  `--keep-worktree`), one an open item uses as its branch or base (a
  follow-up stacked on it), or one a later item adopted.
- **One per daemon pass,** after that pass's worktree, recorded as
  `branch_swept` in the item's journal. `hall status <id>` shows the ref as
  `branch_ref`. Items that ended before you turned it on go the same way, one
  a pass; `hall daemon run --once --only sweeper` moves one by hand.
- **The commits stay.** A squash-merged branch's commits are in no other
  ref once its remote branch is gone, and the ref keeps them from `git gc`.
  The diff views in `hall web` and the terminal app, the librarian and
  `hall eval` keep working. The branch's `branch.<name>` config goes.
- **Bring one back** with `git branch hm/H-0042-retry-webhooks
  refs/hallmark/items/H-0042`; `hall adopt --pr` says so when it needs it.
  A branch you bring back is not moved again.
- **List them** with `git for-each-ref refs/hallmark/items`. `git branch -a`
  and `git push --all` don't see them; `git log --all` and `git push
  --mirror` do. They are local to the clone, as the branches were.

## The push guard

The push gate denies `git push`, `gh pr create`, the ship command and the
other pushes it can read ([DESIGN.md](DESIGN.md#the-hallmark-and-the-gates))
unless `HEAD` has a hallmark. `[capture] push_guard` sets what it does with
commands it can't read:

- `strict` (default): inside an item's worktree, it also denies a command that
  may push but that it can't follow: a script whose name or arguments mention
  `push`, `release`, `publish`, `notes` or `gh` (`make push`, `npm run release`,
  `./push.sh`, `python3 -c …`), a git subcommand it doesn't know (an alias such
  as `git p`), a `gh` command that changes GitHub (`gh pr merge`, a `gh api`
  write, `gh release create`), or a command word computed when it runs
  (`$(echo git) push`). The denial is `GATE_DENIED` with `hall ready` in
  `next`.
- `parse`: only what the gate reads as a push or a note write is denied.

`push_allow` lists the commands a repo needs that the strict guard would
deny, as word prefixes: `push_allow = ["make release"]` lets `make release`
and `make release VERSION=2` through. It never lets a command the gate reads
as a push through.

Whatever these say, `git notes` writes (`add`, `append`, `edit`, `copy`,
`remove`, `merge`, `prune`, and `git update-ref` on a notes ref) are denied
unless `HALL_ACTOR` is `assayer` or `shipper`: the hallmark is a note, and
only the daemon writes it.

## The security pass

`security_review` lists globs (`auth/`, `billing/**`, `.github/workflows/`,
`installer/`). When a change touches one, the principal engineer's review is
followed by a second run of the same reviewer over the same change with
only the `security_tenancy` lens, at `max` effort, asking who can reach
each changed path and what they can do
([ADR 0064](decisions/0064-the-security-pass.md)). Its new findings join
the round's verdict (the pass is told what the reviewer already reported,
and a finding at the same file and line as a reviewer finding at least as
severe is not added twice, whatever its title), its summary is appended to the review's, and a `security_pass`
event records the paths, the model and what it added. Its rulings on
earlier findings and its learnings are dropped: those are the main
review's. It shares the review budget. A budget stop or the plan limit
during the pass records no verdict: the round is reviewed again after the
grant or the reset. When the pass fails for another reason, the verdict
stands as the reviewer gave it and the event says why. Read from the base
branch, like `lenses`. A glob that doesn't parse is refused when the
config loads.

## Extensions

`[extensions]` lists, for each extension, the roles that follow its skills:
`planner` (the Front Desk), `developer` (development sessions), `reviewer`
and `fixer`. Empty or absent means off. `hall extensions enable mattpocock`
writes it for you, and `hall extensions` shows what each role gets
([ADR 0038](decisions/0038-extensions.md)).

```toml
[extensions]
mattpocock = ["reviewer", "fixer"]   # Matt Pocock's skills, for these roles only
```

| Key | Extension |
| --- | --- |
| `mattpocock` | [Matt Pocock's skills](https://github.com/mattpocock/skills), by Matt Pocock (MIT): `to-tickets` for the planner; `tdd`, `diagnosing-bugs` and `codebase-design` for the developer; `code-review` for the reviewer; `tdd` and `diagnosing-bugs` for the fixer |

The reviewer reads this table from the base branch, like its other settings,
so commit the change there. The other roles read the main checkout's file
and follow it at once.

## Placeholders

| Key | Placeholders |
| --- | --- |
| `worktree` | `{repo}` `{id}` `{branch}` `{slug}` `{base}` |
| `assay_dir` | `{repo}` |
| `branch` | `{id}` `{slug}` |
| `ship` | `{branch}` `{id}` `{base}` `{title}` `{body_file}` (the PR description: What, Why, How, Testing, How to revert and Risk) `{review_file}` (the review) `{issue}` |
| `update` | those of `ship`, plus `{pr}` (the PR's URL) and `{pr_head}` (the commit the PR's head was at when the item took it over or last shipped; or the branch's head on `origin` when this item hallmarked that commit, as after an update that pushed and then failed, ADR 0042) |
| `review_comment` | `{pr}` (the PR's URL) `{review_file}` `{branch}` `{id}` `{base}` |
| `merge.command` | `{pr}` (the PR's URL) `{pr_head}` (the hallmarked head) `{branch}` `{base}` `{id}` `{title}` |
| `fixer` | `{id}` `{worktree}` `{findings_file}` (JSON from `hall findings`; `left_uncommitted` names files an earlier run left to finish) |

Commands run through `sh -c` on macOS and Linux and `cmd /C` on Windows.

## The Builder

With `builder = true`, the daemon develops an item that is in development and
that no session works on: one headless run in the item's worktree, from its
request, its acceptance criteria and the Lead's advice. The run commits as it
goes and ends with `hall propose-ready`, and the review loop takes it from
there ([ADR 0084](decisions/0084-the-builder-autopilot-and-acceptance.md)).

- **Off by default**, since it spends model usage with nobody watching.
  `hall project new` turns it on in the project it makes, with
  `per_item = "2M"`; `hall init` and `hall project add` leave it off.
- **A new project's first item:** before the Builder starts on the foundation
  of a brief's plan, the Architect, a read-only run, picks the stack (the one
  the brief names, or the simplest that suits it) and its package registries.
  Hallmark commits its design note to the item's branch as `docs/stack.md`,
  gives the foundation Builder run those registries in its sandbox, and tells
  it to run the stack's generator in `_scaffold`, move the result up to the
  repository root without deleting existing files, add a passing test, and set
  `gates` and `[sandbox] domains` in `.hallmark.toml`. Include every registry
  the Architect chose. An explicit `domains = []` is accepted when the
  Architect recorded that the stack needs none. The run downloads
  packages into the item's own folder, never your caches, and the committed
  file must set `[sandbox] private_caches = true` when it names a registry, so
  later runs do too. It may keep a list of `allow_read` only with every entry
  the run had. The run gets the commands of its stack (npm, Cargo, Python,
  Go, Maven, Gradle or .NET), not all of `Bash`; for another stack, list its
  commands in your `dev_commands` and `hall retry` the item.
  `hall propose-ready`
  checks all of those before the foundation can be proposed. Hall ignores
  dotfiles, hidden directories, `docs/` and ancillary root files such as
  `README` and `LICENSE` when checking the layout. It refuses
  a project if all remaining new files are under one top-level directory or
  there are none. One gate must print which
  or how many tests passed, not counting skipped ones. It must rerun them every
  time: a quiet runner such as Gradle needs test logging turned on and
  `test --rerun`. Only Claude Code in [its sandbox](#the-sandbox) builds this item:
  with another engine, or no sandbox, it is held. Once it merges,
  later items use its gates and registries. The Architect runs under
  `[budget.intake]` ($0.50 per run by default), and not again once the note is
  committed. A foundation that already has code gets no Architect run, and no
  other item or added repository gets the Architect, the scaffold rules or the
  extra registries ([ADR 0080](decisions/0080-projects.md),
  [ADR 0100](decisions/0100-the-architect-picks-the-stack.md)).
- **You can take over:** open a Claude Code session in the item's worktree
  while the Builder works on it, and its run stops within seconds. Its commits
  stay on the branch, and what it hadn't committed stays in the worktree. It
  doesn't count as a failed run, and the item is the session's from then on.
  If something another engine started is still running after the stop, the live
  log says so, with the engine's pid.
- **What it leaves alone:** an item any Claude Code session has worked on, one
  you or your session pulled back without a reason (`p` in the terminal app
  gives none) or reopened, an adopted branch, the parallel parts of a split
  item, and an item started in the last minute (your session may be about to
  join it). A worktree with changes it didn't make, including any written after
  its last run ended, is held for you. A pull-back with a reason goes to the
  Builder, with your words.
- **Its own skill:** the run gets the base branch's
  `.hallmark/skills/hallmark/SKILL.md`, as your session does.
- **Budget:** a build counts toward the item's `per_item`. One over about $2
  can spend the default `800k` before the first review, which holds the item:
  set `per_item = "2M"` when you turn the Builder on yourself.
- **One item at a time** in each repo.
- **The same limits as the fixer:** its sandbox, `dev_commands`, the budgets
  and the pauses. A run may cost $5 and take 60 minutes; `[budget.build]`
  changes both.
- **When it fails:** a run that fails, or ends without proposing the item, is
  tried once more from its commits. The second failure holds the item.
  `hall retry` lets it try again, unless a session has joined the item since
  (opening the failed run counts): then the item is yours, and the reply says
  so.

## Review notes

`.hallmark/review.md` is what the principal engineer reads about this
repository before every review, from the base branch, so a branch can't
change its own review ([ADR 0018](decisions/0018-the-assay-office.md)).
`hall init` writes a stub with four sections; keep it short:

| Section | What it does |
| --- | --- |
| `## What failure looks like here` | Tells the reviewer what to look for in this repo: for docs, a claim that doesn't match the code; for config, a request routed to the wrong service. Prose; the reviewer reads it as a rule. |
| `## Sensitive paths` | One glob per list item (`` `billing/**` ``, `migrations/`). A change that touches one gets the deepest review effort, and the prompt names the files. |
| `## Paths to skip` | One glob per list item. Changes under them are left out of the diff the reviewer sees, out of the file and line counts that set the effort, and out of the Library briefing; the prompt names what was skipped. A path that is also under `## Sensitive paths` is never skipped, and a file moved into a skipped path still shows its removal from the old one ([ADR 0058](decisions/0058-review-notes-skip-paths-and-a-nit-cap.md)). For generated files, vendored code, fixtures. A rebase review (ADR 0049) skips nothing: it is already only what the rebase changed. |
| `## Invariants` | Rules the code must keep that aren't written down elsewhere. |

Globs match like `.gitignore`: a pattern without a slash matches at any
depth, a trailing slash means everything under that directory. Text inside
`<!-- -->` is ignored, so the stub's examples don't count.

`max_nits` (3 by default) caps the nits a review records: the reviewer is
told the cap, and the ledger keeps only the first that many nits of each
verdict, in the reviewer's order. The review report says how many were
dropped. With an agent author every nit becomes a commit and another
round, so the cap bounds that cost; blockers, majors and minors are never
capped.

## PR descriptions and review comments

The PR the shipper opens has a description with six sections, `## What`,
`## Why`, `## How`, `## Testing`, `## How to revert` and `## Risk` (who must
approve the merge and why, [ADR 0063](decisions/0063-risk-tiers.md)),
and nothing of the review ([ADR 0039](decisions/0039-pr-description-and-review-comments.md),
[ADR 0057](decisions/0057-testing-and-how-to-revert-in-the-pr.md)). The
author gives them with `hall propose-ready --summary … --why … --how …
--tested … --revert …`; without `--why` the request is used, without
`--how` the commit subjects. Testing always ends with the gates that passed
on the hallmarked commit; How to revert gives the `--revert` steps, then
always a line to `git revert` the commit the PR lands as on the base. When
the item has acceptance criteria ([ADR 0068](decisions/0068-planning-like-a-team.md)),
they are listed as an `Acceptance criteria` checklist under `## Why`.

Each review is a PR comment: `review_comment` posts `{review_file}` once the
PR is open, and again after every `update` (PR comments addressed, CI fixed,
a rebase), saying why the PR came back. The description isn't touched on an
update, so the comment ends with the current `**Risk**` line. `review_comment = ""` posts nothing; the review stays in
`<git-common-dir>/hallmark/items/<id>/review.md`. On another host, use its
command, such as `glab mr note {pr} --message "$(cat {review_file})"`.

An `update` that `hall init` wrote before this change posted the PR body as
a comment; Hallmark reads it as today's default. If your own `ship` or
`update` comments `{body_file}`, drop that step.

## Where the checkouts go

Hallmark's checkouts go in two places:

- **Item worktrees:** `worktree` makes them, so they go where that command
  puts them.
- **The Assay Office's checkouts** go in `assay_dir`: one kept checkout for
  each check slot (`<repo>-assay`, `<repo>-assay-2`, … up to
  `[parallel] checks`), one checkout for each review while it runs
  (`<repo>-review-<id>`), and one kept at the base's latest commit for the
  planners to read (`<repo>-assay-base`), made the first time they need it.
  The default, `".."`, puts them next to the main checkout
  ([ADR 0090](decisions/0090-assay-dir.md)).

To keep all of them out of the folder that holds your projects, set the two
keys together:

```toml
worktree  = "git worktree add ../.worktrees/{repo}/{id} -b {branch}"
assay_dir = "../.worktrees/{repo}"
```

For `~/code/app`, the checks then run in `~/code/.worktrees/app/app-assay`
and `app-assay-2`, and a review in `~/code/.worktrees/app/app-review-H-0001`.

- `assay_dir` is a directory: relative to the main checkout, absolute, or
  starting with `~/`. Its one placeholder is `{repo}`. The names inside are
  fixed.
- It can't be inside the git directory. An empty value or another
  placeholder is refused when the file is read.
- A directory inside the main checkout (`.worktrees`) works. Add it to
  `.gitignore`, or tools that scan the checkout see the copies. Tools that
  look in parent directories for their settings (a workspace file, a lint
  config) find the main checkout's too.
- Don't put it under a `[sandbox] deny_read` path: the reviewer reads its
  checkout.
- Two repos with the same directory name can't share one absolute
  `assay_dir`, even with `{repo}`, which is the same for both. Give each
  repo its own directory.

After you change `assay_dir`, the next checks and reviews use the new
directory, and the first checks there start with a cold build cache. Cached
gate results still count. Hallmark doesn't remove the old slot checkouts,
which hold their build caches. `hall doctor` lists them (`assay checkouts`)
with the commands that remove them:

```sh
git worktree remove --force ../app-assay     # and ../app-assay-2, …
git worktree prune
```

## Your own tooling

A repo with its own tooling overrides only the commands. For example, with a
task runner and a PR tool of your own:

```toml
worktree = "just worktree {branch}"
ship     = "just submit {branch}"
gates    = ["just test", "just lint"]
```

### Gates that need a toolchain shell

The daemon runs gates with `sh -c`, outside any shell you have entered. If
your tools come from `nix develop`, devbox, mise or direnv, run each gate
inside it. `hall setup --interactive` offers this when it sees `flake.nix`,
`devbox.json`, `mise.toml` or `.envrc`.

```toml
gates = [
  "nix develop --command cargo test",       # Nix flake
  # "devbox run -- npm test",               # devbox
  # "mise exec -- pytest",                  # mise
  # "direnv exec . make test",              # direnv
]
```

`hall setup --interactive` preselects a wrapper only when its program is on
PATH, and never preselects direnv: direnv refuses an `.envrc` that wasn't
allowed at the path it runs in, so `direnv allow` it in the main checkout and
in every worktree path (or use direnv's whitelist prefix) before using it.

### A toolchain in the sandbox

Headless runs work in the sandbox (see "The sandbox" below). A toolchain
installed under your home directory must be in `allow_read`, or its commands
fail with "operation not permitted" before they start. The default covers
fnm, nvm, Volta, Bun, Deno, rustup, cargo's `bin`, `registry` and `git`,
mise (and `~/.local/bin`, where its binary lives, which its shims start),
asdf, pyenv, rbenv, SDKMAN, Go's `bin` and a Nix profile; add yours if it
lives elsewhere, keeping the defaults you still want. Check the resolved
path, not the shim's: `realpath "$(which node)"`.

A cache under your home directory that a toolchain reads and writes needs
both lists: `allow_write` alone makes it writable but not readable, and
`allow_read` alone not writable. Name the cache's subdirectories, never
`~/.cargo` (which holds registry tokens) and never `~/.cargo/bin` in
`allow_write` (a toolchain directory stays unwritable). A toolchain that talks
to a daemon or downloads packages needs those allowed too. For a Nix flake and
cargo on macOS (cargo's `registry` and `git` are in the default `allow_read`;
list them again if you set your own):

```toml
[sandbox]
allow_write  = ["~/.cache/nix", "~/.cargo/registry", "~/.cargo/git"]
allow_read   = ["~/.cache/nix", "~/.cargo/bin", "~/.cargo/registry", "~/.cargo/git", "~/.rustup"]
unix_sockets = ["/private/var/run/nix-daemon.socket"]   # the resolved path, not /var/run/…
domains      = ["crates.io", "index.crates.io", "static.crates.io"]
```

### Cached gate results

A gate that passed on a tree passes again on it, so Hallmark doesn't run it
again. Each gate's result is kept under a key made of the tree checked
(`git rev-parse <sha>^{tree}`), the gate's command, a hash of `gates` and the
OS. When a later check (a fixer's commit that only rewords a message, a
rebase onto an unchanged base, another item with the same tree) asks for a
key that passed, the `checks` event records the gate with `"cached": true`
and the original run's log, and nothing runs. When every gate is cached, no
assay worktree is checked out either.

Only a pass is served. A failing gate runs every time, so a fixer's retry is
real. Only Hallmark's own full runs are kept: the narrowed tests a fixer runs
while it works never count as a passed gate
([ADR 0095](decisions/0095-the-fixer-runs-related-tests.md)). Every run is kept, red or green, one line each, in
`<git-common-dir>/hallmark/checks-cache/<key>.jsonl`: a key with both a red
and a green run is a flaky gate. Changing `gates` starts the cache over;
deleting the directory only means the gates run.

A served gate does nothing in the assay worktree, so gates run in order: once
a gate has to run, every gate before it runs too (a generator or an install
that a later gate depends on), and only the gates after the last one that
runs are served. A pass whose log is the one being rewritten (a round run
again after a stop) isn't served either.

List gates whose result depends on more than the tree, such as tests that
reach the network, in `gates_no_cache`. They always run and are never
recorded. Entries match a gate's command exactly. Because
of the order rule, every gate before a `gates_no_cache` gate runs too: put
such gates last to keep the others cached.

```toml
gates          = ["cargo test", "cargo test --features live-api"]
gates_no_cache = ["cargo test --features live-api"]
```

### Gate timeouts

Each gate is killed after `gates_timeout`, 20 minutes by default, and recorded
as failed with exit code 124. A slow gate, such as a full test suite or
mutation testing, gets its own limit with the table form; plain strings and
tables mix in one list:

```toml
gates_timeout = "20m"   # every gate without its own
gates = [
  "cargo clippy --all-targets -- -D warnings",
  { cmd = "cargo test", timeout = "40m" },
]
```

`hall config set gates_timeout 30m` changes the default, and
`hall config set gates '[{ cmd = "cargo test", timeout = "40m" }, "cargo clippy"]'`
writes the table form. Gates used to share the reviewer's run limit,
`[budget.review] timeout`; that now covers only the reviewer's run.

## The sandbox

Every headless `claude -p` run (the reviewer, the fixer, the Delivery
office's dev runs, the Front Desk, the librarian and resumed sessions) is
confined, so an agent misled by what it reads can't take your credentials or
change your machine (ADR 0053):

- **Reads stay in.** Its file tools read only inside the directories it runs
  in, and never a `deny_read` path. With the sandbox on, its commands can't
  read them either.
- **Commands run in Claude Code's sandbox:** Seatbelt on macOS, bubblewrap on
  Linux and WSL2. They write only the run's working directory, the temp dir,
  the repo's git directory (never its hooks or config) and `allow_write`.
  They start programs from the system paths, the Nix store and `allow_read`,
  which they may read but never write. An `allow_read` entry that equals,
  contains or lies inside a `deny_read` one is refused, so `~/.docker` can't
  be listed but `~/.docker/cli-plugins` can. Name a
  toolchain's `bin` and cache subdirectories, not a directory that also holds
  credentials (`~/.cargo/bin`, never `~/.cargo`). They reach only
  `domains` and `unix_sockets`. A command still needs a rule in the run's
  allowlist, and none may retry outside the sandbox.
- **Private package caches.** With `private_caches = true`, npm, Yarn, Cargo,
  pip, uv, Go, Gradle, Maven and NuGet in the runs that write code download
  into `hall-cache` in the worktree's git directory. Nothing reaches your own
  caches or another item, and the folder goes with the worktree. Each item
  downloads its packages again. Codex in its sandbox doesn't use the folder:
  it can write neither there nor to your caches. With `mode = "off"`, Codex
  uses it too.
- **A new project's first item** is built only by Claude Code in this sandbox,
  with the registries of its stack and always with private caches. With another
  engine, `mode = "off"`, or native Windows in `auto` (use WSL), it is held,
  and no setting changes that. Its new gates run only there too
  ([ADR 0109](decisions/0109-foundations-stay-in-the-sandbox.md)).
- **Edits stay in the worktree.** Dev runs accept edits inside their worktree
  only.
- **No web tools, no MCP servers.** WebFetch and WebSearch are off.
- **No credentials in its environment:** `remove_env` is removed.

`mode`:

| Mode | Commands |
| --- | --- |
| `auto` | Sandboxed. Native Windows runs them without it. Where Claude Code can't start the sandbox (Linux and WSL2 need bubblewrap and socat), the run fails; set `off` to opt out. |
| `required` | Sandboxed everywhere, native Windows included, or the run fails. |
| `off` | Not sandboxed. `deny_read`, `remove_env` and the rest still apply. |

An Antigravity Builder or fixer run is refused where `agy`'s own sandbox
doesn't run (Windows 10, for one), unless `mode` is `off`. A fallback engine
takes the run when one is configured.

Antigravity runs get `allow_read`, `allow_write`, `unix_sockets` and `domains`
as `agy` permission rules
([ADR 0103](decisions/0103-agy-runs-the-gates.md)). A gate or `dev_command`
that uses `nix` or `cargo` also opens the Nix store, the Nix daemon's socket,
`~/.cache/nix`, `~/.rustup` and cargo's `bin`, `registry` and `git`, listed
here or not. Hosts aren't added: list the ones a command downloads from.
`local_binding` isn't passed to `agy`: it applies only to Claude's sandbox. A
read-only run that is permitted no gate or `dev_command` gets only the read
rules. `nix develop --command` gates get their dev shell from Hall, loaded from
the main checkout, while the worktree's `flake.nix` and `flake.lock` are
identical to it
([ADR 0110](decisions/0110-agy-gets-the-dev-shell-from-hall.md)). Every
sandboxed run can also read its worktree's Git directory, which is the main
checkout's `.git`, so `git status`, `git log` and `git diff` work
([ADR 0112](decisions/0112-agy-runs-read-the-git-directory.md)). If the
sandbox still refuses a gate, a Builder, fixer or Delivery run fails with
"could not run a gate in the engine's sandbox", and a fallback engine goes on
from its edits.

A list you set replaces the default, so keep the defaults you still want in
`allow_read`, `deny_read` and `remove_env`.

`claude_args` can't loosen any of this. `.hallmark.toml` is refused when it
holds `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`,
`--permission-mode`, `--permission-prompt-tool`, `--settings`,
`--setting-sources`, `--add-dir`, `--allowedTools`, `--allowed-tools`,
`--tools`, `--mcp-config` or `--plugin-dir`. When the main checkout has no `.hallmark.toml`
and the file comes from a linked worktree, runs ignore its `claude_args` and
`[sandbox]`.

What it doesn't cover:

- The gates the Assay Office runs, and a `fixer` that isn't `claude -p`,
  run as you, outside the sandbox.
- Signed commits: the sandbox blocks the signing agent's socket. Add the
  socket to `unix_sockets` and remove `SSH_AUTH_SOCK` from `remove_env`, or
  don't sign commits in item worktrees.

## Your tools

Hallmark runs `claude`, `gh`, and optionally `qmd` and `cargo`. It finds them
on PATH. When they live elsewhere, say so in your user config. The daemon's
login service starts with a bare PATH, so this is the dependable way to point
it at them:

```toml
# <user data dir>/hallmark/config.toml
[tools]
claude = "/Users/me/.local/bin/claude"
gh     = "/opt/homebrew/bin/gh"
qmd    = "/usr/local/bin/qmd"     # for [library] search = "qmd"
cargo  = "/Users/me/.cargo/bin/cargo"   # for hall update
```

`HALL_CLAUDE`, `HALL_GH`, `HALL_QMD` and `HALL_CARGO` override these. With
neither, `gh` is also looked for in the Nix store.

## Where new projects go

`hall project new <name>` makes `<name>` in the projects root, `~/hallmark`
by default (ADR 0080). To use another folder:

```toml
# <user data dir>/hallmark/config.toml
[projects]
root = "~/code"     # a leading ~ is your home directory
```

or `hall config set --user projects.root ~/code`. A relative path is taken
from your home directory too. `--path` on `hall project new` puts one project
anywhere.

## Budgets

Budgets apply at four levels: per run (`max_usd`, `timeout`), per role per
day, per item, and for the whole loop per day
([ADR 0016](decisions/0016-budgets-holds-and-pauses.md)). When a cap is hit,
the item (or the loop) waits for you. `hall budget` shows the caps and today's
spend, `hall budget --set per_item=800k` changes one, and `hall budget --grant`
lets the loop go past today's daily cap without changing it.

A repo that sets no budget is still capped: `per_item = "800k"` and
`daily = "4M"` are the defaults, so a loop that goes wrong stops instead of
spending without limit. Set a cap to `"none"` to turn it off
(`hall budget --set per_item=none` writes that); removing the key brings the
default back. Role tables have no daily cap unless you set one (drop it with
`hall config unset budget.review.daily`). Each role's per-run `max_usd` has a
default that `"none"` lifts, so `none` works for `daily`, `per_item` and
`max_usd`.
The Library's distilling runs answer to the daily and room caps only: an
item that spent its `per_item` in the loop is still distilled once it closes.

One daemon can serve several repos. When any of them spends its daily cap, the
daemon pauses the model workers for every repo it serves until 00:00 UTC, even
a repo whose `daily` is `"none"`.

When a provider reports a rate limit or depleted credits, the model is
unavailable, the engine's CLI can't start, its output can't be read, or a
harness, sandbox, or permission error occurs (such as Antigravity needing an
approval nobody can give), Hall puts the failing engine on bounded per-engine
backoff (`5m`, `15m`, `30m`, capped at `60m`) and tries the remaining
configured engines in order without counting an item run failure when a
fallback succeeds
([ADR 0113](decisions/0113-self-healing-workers-and-engine-failover.md)). When
an unattended Builder, fixer or Delivery run fails over, the next engine goes on
from the commits and uncommitted edits in the worktree; Hall undoes none of
them. An
engine in per-engine backoff is skipped without spawning its CLI until its
cooldown expires or `hall` upgrades to a newer version. Hall skips other models
on the same limited engine. When the chain runs out and an engine in it was already cooling down, the item
records no failure and waits. If only plan limits are in the way, Hall pauses
the model workers of every repository until the earliest reset; a missing reset
uses a 30-minute retry interval. If an engine is in backoff after its own
failure, only the roles that depend on it wait, in that repository: checks,
other roles and other repositories go on, and `hall doctor` says why the engine
rests. When every engine of the chain failed in the same run, the item records
a failure.
A pause appears in the inbox and follows the budget notification route.
Use `hall daemon resume` to retry early after a top-up.

Recoverable infra/engine `run_failed` holds are distinguished from
human-decision holds (escalations, budget caps, repeated semantic conflicts,
`lit`/approval holds, `checks` holds, human worktree edits, and a writer that
ran and reported it can't finish). The watchman
auto-releases recoverable holds inside a journal transaction with bounded
backoff (`5m`, `15m`, `30m`, capped at 3 consecutive auto-releases) when the
cooldown elapses, a configured fallback engine becomes newly available, or the
daemon restarts on a newer `hall` version; human-decision holds are never
auto-released. In fixer, Builder, and Delivery, if an item's worktree directory
is missing while its branch still exists in Git, the worker automatically
recreates the worktree at that branch and proceeds instead of holding.

Hall remembers engine limits across runs in the same repository. Each new
run starts with the first eligible engine, so after a reset the next run
tries the primary again. Hall announces recovery after that run succeeds.
It leaves an in-progress run on the engine that started it. The Front Desk
keeps an interrupted request as one item. To split it, drop the item and
run `hall new` again after the reset.

Failed checks have a cap too: after `max_check_failures` (default 3) failed
checks in a row, the item is held for you with kind `checks`, because the
fixer's commits aren't turning the gates green. Passing checks, `hall ready`
and `hall retry` on a `checks` hold start the count again; `0` turns the cap off.

```toml
[budget]
daily    = "4M"     # whole review loop
per_item = "800k"   # then it goes to you

[budget.review]
model    = "opus"
fallback = "sonnet"  # when model can't do the run, see below
effort   = "high"
max_usd  = 3.00      # per run
daily    = "2M"
timeout  = "20m"

[budget.fix]
model   = "sonnet"
effort  = "medium"
max_usd = 1.50
```

Each role has a table with the same keys: `[budget.review]`, `[budget.fix]`,
`[budget.intake]` (the Front Desk: the Product Manager and the Lead; and the
Architect),
`[budget.librarian]` and `[budget.build]` (the Builder). A table's
`model` wins over `<role>_model`, and its `fallback` is used when `model` is
unavailable (a run that fails fast without tokens is retried once with it) or
overloaded. A fallback on another engine is also used when the engine is
rate-limited, its CLI can't start, its output can't be read, or its sandbox
refuses a gate; a second model on the same engine would fail the same way.

Every run has a per-run cap, `max_usd`, passed to Claude as
`--max-budget-usd`. When a role's table doesn't set it, the default applies:

| Role | `max_usd` default |
| --- | --- |
| `[budget.review]` | 6.00 |
| `[budget.fix]` | 2.00 |
| `[budget.intake]` | 0.50 (each run) |
| `[budget.librarian]` | 0.20 |
| `[budget.build]` | 5.00 |

The caps sit above what normal runs cost (a max-effort review of a sensitive
change can pass $5), so a run that hits one is a reviewer that wanders or a
fixer looping on a flaky gate. A run that reaches its cap stops
and is retried once; a second stop holds the item for you. Set
`max_usd = "none"` to run a role with no per-run cap (only `timeout` bounds
it), or `hall budget --set review.max_usd=none`;
`hall budget --set review.max_usd=default` (or `hall config unset
budget.review.max_usd`) goes back to the default.

## Notifications

Notification channels usually live in your user config,
`<user data dir>/hallmark/config.toml`, so your phone topic stays out of the
repo. `hall setup` creates a private, random [ntfy](https://ntfy.sh) topic if
you have none.

```toml
[notify]
desktop     = true
phone       = "ntfy://ntfy.sh/hallmark-7f3k2q"   # or telegram://<token>@<chat>
slack       = "https://hooks.slack.com/…"
quiet_hours = "22:00-07:30"   # the phone waits; the desktop still shows
remind      = "2h"
digest      = "08:30"

[notify.route]
question  = ["desktop", "phone"]
escalated = ["desktop", "phone"]
stuck     = ["desktop", "phone"]
ready     = ["desktop"]
budget    = ["desktop"]
session_waiting = ["desktop"]   # a Claude session waits for you
learnings = ["digest"]
```

Anyone who knows a topic's name can read it on the public ntfy.sh, so keep the
topic random, or host ntfy yourself. Notifications carry the item, the question
and its options, never code.

## Engines, roles, and prices

Hallmark routes each headless role through an engine adapter
([ADR 0078](decisions/0078-engines.md)). Every existing `[budget]` setting
remains an alias for the `claude` engine.

```toml
[engines]
vendor   = "claude"                      # optional vendor profile: claude, google, openai
fallback = ["antigravity:gemini-4-carbon-high"]  # cross-provider fallbacks: limit, unavailable, can't run

[engines.providers.openrouter]           # custom direct API provider (read-only roles)
kind          = "openai_compatible"      # openai_compatible, anthropic, or gemini
base_url      = "https://openrouter.ai/api/v1"
api_key_env   = "OPENROUTER_API_KEY"     # or `hall engines key set openrouter --stdin`
default_model = "anthropic/claude-sonnet-4.5"

[engines.custom.grok]                    # custom subscription CLI adapter
command     = "grok"
args        = ["--model", "{model}", "{prompt}"]
prompt_mode = "arg"                      # arg or stdin
output_mode = "json"                     # json or text
sandbox     = false                      # true only if the CLI provides its own sandbox

[roles.review]                           # per-role overrides: review, fix, intake, librarian, build
engine   = "antigravity"                 # claude, antigravity, codex, gemini, opencode, api, or provider/custom name
model    = "gemini-4-carbon-high"        # or `engine:model`
tier     = "strong"                      # strong, standard, or fast (mapped by [engines] vendor)
effort   = "high"
max_usd  = 4.0
timeout  = "20m"
fallback = ["codex:gpt-5"]

[prices.my-local-model]                  # list-price overrides in USD per million tokens
input      = 0.50
output     = 1.50
cache_read = 0.05
```

When Hall switches engines, restores the primary or exhausts its options, it shows the item, role, previous and new
engine and model, and the reason in the web Activity feed. An open web view
also shows an alert. Desktop notifications follow `[notify] desktop`; disabling
them leaves the web notices on. The notice reports the switch, not the result
of the retry. A rate limit skips candidates on the same engine.

In your user config (`<user data dir>/hallmark/config.toml`), `[tools]` also
accepts paths for `antigravity`, `codex`, `gemini`, and `opencode` (overridden
by `HALL_ANTIGRAVITY`, `HALL_CODEX`, `HALL_GEMINI`, and `HALL_OPENCODE`).
Run `hall engines` to inspect available engines and `hall explain <role>` to
preview a role's resolved configuration without spending tokens.
