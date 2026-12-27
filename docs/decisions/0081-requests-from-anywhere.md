# 0081. Requests from anywhere: lists, not integrations

Status: Accepted, 2026-11-28. `--from`, and M0's export fixtures, moved to
0.4.x on 2026-12-26. Part of the 0.4 plan
([docs/plans/v0.4.md](../plans/v0.4.md), section 6).

## Context

People keep their wishes in other tools: Linear, Jira, GitHub Issues, a
spreadsheet, a document. Hallmark reads one GitHub issue at a time
(`--issue`). Integrating with each tracker means an API client, credentials,
a sync model and drift for every tool, which is a large and permanent cost
for a feature whose real need is to get a list in once.

## Decision

Hallmark reads lists of requests. It doesn't integrate with other trackers.

- `hall plan --from <file | url | ->` takes a list in whatever shape it
  comes: Markdown, plain text, CSV or JSON, such as an export from any tool.
- A URL is fetched with a plain HTTP GET, as `curl` would. `--header` passes
  a token, which is never stored.
- The PM reads the text and splits it into requests. Each request keeps its
  source (the URL, a line, an issue key) on the story. The requests are then
  planned like any other (ADR 0076).
- The web app's *Add requests* takes the same input: paste, drop a file, or
  a URL.
- Nothing is synced back. `--issue` keeps working for GitHub issues as it
  does today.

## Consequences

- Any tool works, including ones that don't exist yet, at the cost of one PM
  run per list.
- Status doesn't flow back to the source tool. A team that needs two-way
  sync keeps it outside Hallmark.
- Splitting real exports is a judgment call. M0 pins it with fixtures from
  Linear, Jira and GitHub exports in CSV and JSON.
- A URL fetch reaches the network from hall itself, not from a sandboxed
  run. It is a plain GET with no stored credentials.
