---
id: L-0318
kind: rule
scope: ["src/runner.rs"]
lens: security_tenancy
source: ["H-0092/F2"]
status: accepted
used: 0
---
# When the runner sends a sandbox block, failIfUnavailable must be true in every mode that enables the sandbox, including auto.

In auto mode, a failIfUnavailable of false lets every command run unsandboxed on hosts without bubblewrap and socat, and nothing logs or holds that. The test that pins the sandbox settings for auto should fail if that expression goes back to requiring the required mode. The hallmark-setup skill text must also say that auto fails without a sandbox, not that it quietly runs without one.
