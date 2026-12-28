---
name: hallmark-verify
description: Teach Claude how to boot, seed, and verify this live application once (writing `.hallmark/skills/verify/SKILL.md`), and run live runtime verification before `hall propose-ready`.
---

# Live Application Verification (`/hallmark-verify`)

Unit tests and type checks prove individual functions, not that the real app
boots, handles auth, talks to its database, renders without runtime errors, or
completes a real user journey. This skill closes that gap in two modes:

## Mode 1: One-time learning session (create `.hallmark/skills/verify/SKILL.md`)

When the repository has no `.hallmark/skills/verify/SKILL.md` yet (check with
`hall verify --status`), teach future sessions, the Builder, and the executable
Verifier once:

1. **Discover how this repo actually runs locally:**
   - Environment setup (`.env.example`, required env vars, test secrets — never
     commit real credentials).
   - Dependencies and seed data (local DB, fixtures, migrations, mock servers).
   - Exact startup command and port/URL (e.g. `npm run dev`, `cargo run`,
     `docker compose up -d`).
   - Healthcheck / readiness probe so agents don't race startup.
   - How to authenticate or bypass auth safely in local dev/test mode.
   - 2–4 concrete end-to-end smoke journeys (HTTP requests, CLI flows, or
     headless browser / Playwright checks) and what success looks like.
   - Exact teardown command so background processes and temp state are cleaned
     up afterwards.
2. **Test every step live right now.** Don't write commands from memory — run
   them and confirm each one succeeds cleanly.
3. **Write `.hallmark/skills/verify/SKILL.md`** (start from `hall verify --init`
   inside a Hallmark item worktree so the skill lands on the base branch
   through review). Keep it concise, copy-pasteable, and deterministic.
4. **Optional smoke command:** If there is a single deterministic script that
   boots, verifies, and tears down cleanly, wire it into `.hallmark.toml`:
   `hall config set verify_command "<command>"`.

## Mode 2: Pre-review live verification (before `hall propose-ready`)

Before calling `hall propose-ready` on a feature or bug fix:

1. Read `.hallmark/skills/verify/SKILL.md` (already injected from the base
   branch) and/or run `hall verify` if `verify_command` is configured.
2. Boot the app in the item's worktree, exercise the exact behaviour and
   acceptance criteria changed by this item, and inspect logs, HTTP status
   codes, CLI output, or browser console errors.
3. For visual or UI changes, capture a screenshot and attach it to the item's
   Gazette (`hall attach <path> --caption "<what was verified>"`), keeping
   temporary screenshots out of git commits.
4. Tear down all background processes cleanly (`git status` must stay clean).
5. Report what you actually verified live in `hall propose-ready --tested "..."`.
   Never claim a live check you didn't run.
