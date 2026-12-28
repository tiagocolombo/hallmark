---
id: L-0114
kind: rule
scope: ["src/commands/wizard.rs"]
lens: correctness
source: ["H-0038/F6", "H-0094/F5"]
status: accepted
used: 0
---
# In every wizard question, '?' must print the full help and '-' must reset, including yes/no and choice questions, not only the list questions.

The wizard's intro promises that '?' explains a setting, and the help was shortened to one sentence in the prompt line. Yes/no and choice questions once answered '?' with a short error, so the explanation a person needs (for example why false matters for merge.require_ci) was never shown. Check that the yes/no and choice branches route '?' to the help before reading the answer, and that '-' resets to the default; a test should fail if either branch is reverted.
