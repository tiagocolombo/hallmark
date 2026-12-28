---
id: L-0324
kind: map
scope: ["src/runner.rs", "src/config.rs"]
lens: security_tenancy
source: ["H-0092", "H-0118"]
status: accepted
used: 0
---
# Headless runs are sandboxed by the runner, which builds an inline --settings per role from the [sandbox] config, including allow_read and deny_read, and refuses loosening claude_args in config.rs.

runner.rs passes each claude -p run its sandbox settings through --settings: sandbox enabled with failIfUnavailable, allowUnsandboxedCommands false, denied credential reads, a short network allowlist, blockReadsOutsideWorkingDirectories, and the [sandbox] allow_read list as sandbox.filesystem.allowRead. config.rs parses [sandbox], refuses an allow_read entry that overlaps a deny_read path, refuses LOOSENING_ARGS in claude_args, and reads these from the main checkout only. Hooks run outside this sandbox, so review of the sandbox should check hooks separately.
