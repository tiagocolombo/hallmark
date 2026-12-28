---
id: L-0107
kind: rule
scope: ["src/commands/wizard.rs", "src/settings.rs", "src/commands/init.rs"]
lens: correctness
source: ["H-0038/F9", "H-0038/F11", "H-0094/F4"]
status: accepted
used: 0
---
# Values that config set or the wizard store must be accepted by the code that later reads them, and paths must be expanded (~) and made absolute before they are saved, because a stored relative or ~ path resolves differently in each working directory.

Validation that rejects a value the reader treats as valid, such as notify.remind set to off, sends users to a documented setting they cannot write. Tool paths typed as ~/… or relative names were stored verbatim, so every later run from another directory failed. Normalise paths at write time and make the validator and the reader share the same list of accepted values. In the wizard, check each answer with settings::edit (which runs Config::parse) before the next question, so a refused value such as a loosening claude_args flag asks again instead of ending init after earlier answers were written.
