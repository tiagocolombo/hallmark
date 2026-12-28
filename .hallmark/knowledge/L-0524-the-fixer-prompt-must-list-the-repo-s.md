---
id: L-0524
kind: rule
scope: ["src/fixer.rs"]
lens: first_principles
source: ["H-0154/F2"]
status: accepted
used: 0
---
# The fixer prompt must list the repo's dev_commands narrow test commands, not only the gates.

dev_commands is the setting for narrower test runs by the fixer, and tools() permits those commands. If the prompt lists only gates, a gate that cannot be narrowed by appending arguments (such as a make target) runs whole on every fix. To tell: check that the prompt built in fixer.rs includes dev_commands and that a test asserts it appears.
