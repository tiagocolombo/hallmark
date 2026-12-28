---
id: L-0352
kind: rule
scope: ["src/assayer/prompt.rs"]
lens: correctness
source: ["H-0098/F1"]
status: accepted
used: 0
---
# When review skip globs are set, the review diff and numstat in prompt.rs must run with rename detection off, so a rename into a skipped path still shows the removal.

Git's default rename detection folds a moved file into a single numstat line under its new path, so a reviewed file moved into a skipped folder looked like a new skipped file. With skip globs set, the diff and the numstat must both be taken with renames off, and numstat lines must be filtered by their parsed path rather than a suffix match. Tell it apart by checking that moving a reviewed file into a skipped path still lists the old file as deleted.
