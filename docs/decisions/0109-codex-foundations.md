# 0109. Require permission for Codex foundations that need registries

Accepted. Amends [0053](0053-sandbox-every-headless-run.md) and
[0099](0099-codex-writers.md).

The foundation generator may need to download packages and write their
caches before the project has gates. Codex's `workspace-write` sandbox
cannot limit network access to the Architect's registry hosts or enforce
`deny_read`. An install script could read credentials and send them anywhere.

When the stack needs registries, Hall holds the item if Codex is the primary
Builder and skips Codex as a fallback. A person can set `[sandbox]`
`allow_codex_foundation = true` in the main checkout to allow that run.
Hall then adds the stack's package caches as writable roots and enables
network access to every host. Git operations remain mediated and running
foundation gates on the host still requires separate consent.
