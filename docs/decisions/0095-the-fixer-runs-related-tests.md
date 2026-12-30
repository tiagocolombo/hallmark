# 0095. The fixer runs the related tests; the checks run them all

Status: Accepted, 2026-12-27. Amended by [0114](0114-the-fixer-checks-its-own-diff.md).

## Context

The fixer was told to run every gate before it recorded a fix. The checks then
ran the same gates again on the commit it made. Each round paid for the whole
test suite at least twice, and the fixer's model run waited for it.

## Decision

- **While fixing**, the fixer runs the failing test and the tests of what it
  touched. It narrows the repository's own test gate by adding arguments to
  the end of the command, which its allowed commands already permit. A gate
  that can't be narrowed runs whole.
- **Before it records the fix**, it runs the quick gates (format, lint, types)
  in full: they are cheap, and a failure there costs a whole round.
- **The checks run every gate in full** on the committed code, as before. They
  alone decide, and only their results enter the gate cache.

The fixer chooses what is related. Hallmark has no map from code to tests for
every language, and it doesn't need one here: a wrong choice costs another
round, never a wrong pass.

## Consequences

- A fix that breaks a test elsewhere is found by the checks, and the item goes
  back to fixing under the same limits.
- A test command that takes no arguments at its end gains nothing.
