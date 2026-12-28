---
id: L-0371
kind: rule
scope: ["src/assayer/verify.rs", "plugin/agents/verifier.md"]
lens: security_tenancy
source: ["H-0102/F1"]
status: accepted
used: 0
---
# The verifier must judge findings against the base branch's rules, not the rule files the change itself edits.

A branch can edit CLAUDE.md, AGENTS.md, .claude/ or .hallmark/ to remove the rule a reviewer cites, so a verifier that reads those files from the checkout can refute a real finding. The verifier prompt and its agent text must say those files are part of the change and tell the verifier to read rules with git show of the base ref. Check that the prompt names the base for rules whenever the verifier is touched.
