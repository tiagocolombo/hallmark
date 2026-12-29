# 0105. The next run finishes what a run left

Status: Accepted, 2026-12-29. Amends 0019 and 0030: uncommitted changes in an
item's worktree no longer always stop the fixer and the Delivery office.
Amends 0031: a CI fix that is already on the branch goes to review.

## Context

A fix run can end with edits it never committed: a timeout, a plan limit, a
crash, a report Hall refused. The next tick refused the dirty worktree and held
the item. `hall retry` released it into the same check, so only a person
cleaning the worktree could clear it. H-0162 was released five times this way,
overnight, over one finished test edit.

It had a second dead end. Its CI fix was committed on the branch but not yet on
the PR. The next run rightly changed nothing, and "changed nothing" held it.

## Decision

- **Hallmark records what each fix run leaves**, for the Repair Shop, the
  Delivery office and an external engine alike: every uncommitted file with the
  hash of its content, in `left.json` in the item's directory.
- **A file that still has that content is the next run's**, whose prompt (or
  brief, as `left_uncommitted`) names it, to finish and commit.
- **A tracked file with any other content is a person's**, and stops the item
  as before. Releasing the item (`hall retry`) hands it to the next run: the
  person has seen the files named and said to go on.
- **When Hallmark dies during a run**, there is no end to compare with. What is
  uncommitted then counts as the run's, for that review round. A rebase it left
  half done is started again.
- **A rebase waits for a clean worktree**, so a run finishes the edits first.
- **A CI fix run that changes nothing** sends the item to review when the branch
  has commits its PR doesn't. Otherwise it holds the item, as before.

Two failed runs in a row still hold the item, so a run that can't finish its
own edits reaches you.

File times were tried first, in H-0156: a file was the run's when written while
it ran. Every review found another way for a time to be wrong. Content needs no
clock.

## Consequences

- An interrupted run costs a retry, not a person.
- Edits a person makes in the worktree after a crash, before the next run, are
  taken for the run's. The run is told to undo only what is wrong.
- The Builder still tells its own edits by file time (ADR 0084).
