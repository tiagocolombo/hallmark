---
id: L-0106
kind: rule
scope: ["src/commands/config.rs"]
lens: security_tenancy
source: ["H-0038/F13"]
status: accepted
used: 0
---
# hall config list and get must redact secret-bearing notify values such as the Telegram bot token and Slack webhook URL, because the setup skill runs list first and its output reaches the agent and the transcript.

Other Hallmark output never echoes these channel secrets, so config list and get should show a masked form (for example the scheme and host only) unless a deliberate reveal is requested. A repo's config list falls back to the user's channels through Config::notify(), so the masking applies to inherited values too. Check this whenever a new secret-bearing key is added to the schema.
