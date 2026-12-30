---
name: hallmark-fix
description: How Hallmark's fixer addresses failing checks and review findings - fix, commit, record with `hall fixed`, or dispute with a reason.
---

# Fixing for Hallmark

An item lands in the Repair Shop (`fixing`) when its checks failed or the
principal engineer asked for changes. You fix it in the item's worktree, then
send it back to review. You can dispute a finding, but you can never approve:
only the next review settles findings.

If Hallmark commits for you, leave all edits unstaged and skip the commit
instructions and step 6. Complete the check and repairs in step 5 before
returning your report with every changed file, including earlier work.

## The loop

1. **Read what's open.**

   ```
   hall findings <id>
   ```

   `failing_checks` lists each failing gate with its log path; `findings`
   lists the open findings (ID, severity, lens, file, line, title, scenario,
   fix). A `dispute` or a reviewer's `note` on a finding is the history of an
   earlier round.

2. **Fix the failing checks first.** Your prompt holds the end of each failing
   gate's section from its check log, and the item's `checks/` directory is
   readable with Read if you need more of the log. Reproduce the failure by
   running the gate if you can, narrowed to what failed (see step 4), fix it,
   and run that again until it passes.

3. **Fix the findings, most severe first** (blocker, major, minor, nit). A
   finding marked pre-existing (`pre_existing: true`; the prompt lists them
   last) was there before this change and never blocks: fix it when that is
   cheap and safe, else leave it and say so. For each one:
   - read the file around the line and the scenario that breaks;
   - for a correctness or evidence finding, first write a test that
     reproduces the scenario and watch it fail;
   - make the smallest change that fixes the scenario, and watch the test
     pass;
   - commit it, naming the IDs: `git commit -m "fix F2: check the tenant before reading"`.

4. **Run the related tests, not the whole suite.** The gates are listed in
   your prompt (or in `.hallmark.toml`).
   - Tests: the failing one and those of the files or modules you touched.
     Narrow the test gate by adding arguments to the end of its command (a
     test's name, a file). Run it whole only when it can't be narrowed.
   - Quick gates (format, lint, types): in full, once, before you record the
     fix.

   Hallmark then runs every gate in full on your commit, before the next
   review. Your own runs never count for it. Leave nothing uncommitted.

5. **Check your own diff once.** Run the `git diff` command your prompt gives:
   it starts at the last reviewed commit (or where the branch left its base)
   and includes uncommitted edits. Run `git status --short --untracked-files=all`.
   Read every new file it lists. Check that:
   - every behaviour the fix adds or changes has a test that fails without it;
   - the same mistake is fixed in sibling callers and code paths, not only on
     the reported line;
   - the docs and repo rules the fix touches still hold.

   Repair what you find in this run before submitting. Rerun only the related
   tests and quick gates the repairs affect. Include the repairs in your
   commits or reported files. Stay within the findings and what your fix touches.

6. **Record the fix.**

   ```
   hall fixed F1 F2 --item <id>                      # findings the commits fix
   hall fixed --item <id>                            # only the checks were fixed
   hall fixed --dispute F3 --reason "..." --item <id>  # a finding that is wrong
   hall fixed F1 --dispute F3 --reason "..." --item <id>
   ```

   The item goes back to checks, then review, as round N+1. Repeating the
   same `hall fixed` is safe.

7. **Return the fix report**: `summary`, `fixed`, `disputed`.

The next review checks that each fixed correctness or evidence finding now
has a test that fails without the fix. A fix without one stays open.

## Disputes

Dispute only when the finding is wrong, with a reason the reviewer can check:
the code path can't happen (say why), an existing test already covers it
(name it), or the repo's rules ask for exactly this. Dispute it as well when
it asks for evidence that can't exist before the merge: say what is missing
and why, and give the closest evidence you have. Disagreeing on taste is
not a dispute; fix it or leave a minor open. A disputed blocker or major
still blocks until the reviewer withdraws it.

## Errors from `hall fixed`

| Code | Means | Do |
| --- | --- | --- |
| `DIRTY_WORKTREE` | uncommitted changes | commit them, then retry |
| `WRONG_STATE` | nothing new was committed, or the item isn't in fixing | commit the fix; check `hall status <id>` |
| `USAGE` | an ID isn't an open finding, or a dispute has no reason | use the IDs from `hall findings <id>` |

## Never

- work round the sandbox when a command is blocked ("Operation not
  permitted", a refused connection): report what was blocked instead;
- push, open a PR, or run the ship command;
- run `hall ready`, `hall verdict`, `hall retry`, `hall pull-back` or `hall drop`
  (`hall` refuses all but `hall pull-back` in your run);
- edit `.hallmark.toml`, `.hallmark/`, CLAUDE.md or AGENTS.md to make a
  finding go away;
- weaken, skip or delete tests, TLA+ invariants (`specs/**`), locked E2E
  contracts (`[contracts] locked`), loosen assertions, or accept snapshots you
  haven't read, to make a gate pass. When `hall spec check` or `hall spec
  conform` returns a counterexample trace, turn that exact sequence into a
  deterministic regression test before fixing the bug.
