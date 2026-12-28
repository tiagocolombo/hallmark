---
id: L-0325
kind: rule
scope: ["plugin/skills/hallmark-setup/SKILL.md", "src/runner.rs"]
lens: repo_rules
source: ["H-0092/F9"]
status: accepted
used: 0
---
# When the sandbox failure mode changes, the setup skill's list of sandbox modes must say what each mode does without a sandbox, and must name the bubblewrap and socat requirement.

The hallmark-setup skill lists the [sandbox] mode values for the person to pick from. If the runner's failIfUnavailable rule changes so that a mode fails instead of falling back, the skill's description of that mode becomes a silent-fallback claim that the code no longer honours. Check the mode descriptions in the setup skill against the runner's failIfUnavailable expression whenever that expression changes, and check that the Linux and WSL2 requirement is stated.
