---
id: L-0292
kind: map
scope: ["src/web/**", "src/cli.rs"]
lens: first_principles
source: ["H-0087"]
status: accepted
used: 0
---
# hall web is a localhost server that runs allow-listed hall commands as child processes behind a token and a Host check, so the CLI stays the API.

The web app serves an embedded page from src/web/assets and runs hall subcommands in child processes, never touching the repo itself. Its guards are a random token, a Host header check, and an allow-list of subcommands and flags that cli.rs defines (update may not take --branch or --source). Page actions must be recorded as the person, so the server scrubs agent and headless markers from the child environment. Review changes here by checking each guard still holds, not just the page output.
