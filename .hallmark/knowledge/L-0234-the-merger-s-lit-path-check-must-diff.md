---
id: L-0234
kind: rule
scope: ["src/merger.rs"]
lens: security_tenancy
source: ["H-0080/F3"]
status: accepted
used: 0
---
# The merger's lit-path check must diff with rename detection off and split NUL-terminated output, so a file moved out of a lit path still counts as touching it.

With rename detection on, git prints only the new path of a rename, so moving a file out of a lit path such as .github/ or a config file looks untouched. Git also C-quotes non-ASCII paths unless -z is used. The freshness and lit checks should use --no-renames with -z and split on NUL. Pin it with a test that moves a file out of a lit path.
