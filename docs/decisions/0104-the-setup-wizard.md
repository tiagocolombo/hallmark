# 0104. The web app's settings are a setup wizard

Status: Accepted, 2026-12-28. Amends 0052, 0078. Amended by 0108.

## Context

The web app listed every setting by its name in the file, most of them with
an open text field. Someone who didn't know that a reviewer on Codex is
`roles.review.model = "codex:<model>"`, or that a cap is written `4M`,
couldn't set either. Nothing said whether an engine's CLI was installed or
signed in, so a wrong choice showed up later as a failed run.

## Decision

- **Settings opens on six steps:** AI engines, who does what, limits,
  automation, your project, notifications. Any step opens on its own and
  shows what is set now. *All settings* keeps every key, with a search, and
  *System* has the daemon, `doctor` and the extensions.
- **`hall engines check [engine]`** gives each engine a state: `ready`,
  `signed_out`, `not_installed`, `not_found_by_hall` (installed in a folder
  hall doesn't look in) or `unknown`. It asks each CLI for its version, its
  sign-in and its models, never for a model run. CLIs are checked in
  parallel with a time limit, so one that hangs is `unknown` and the others
  still show.
- **Unknown is said, never guessed.** Gemini CLI and OpenCode have no
  documented command that tells whether someone is signed in. A saved
  sign-in or a key makes them ready; without one they are `unknown`.
- **hall shows the commands and doesn't run them.** Installing runs a
  vendor's script and signing in opens a browser, so the page gives the
  command to copy and a *Check again* button. An API key is typed in the
  terminal (`hall engines key set <name> --stdin`): a key sent from the page
  would be in a process's arguments (ADR 0052).
- **Only when asked.** The check runs when the engines step opens and when
  someone presses *Check again*, never on the page's timer.
- **Choices where there are choices.** Models come from the CLI itself.
  Effort shows only for Claude, the one engine hall passes it to. A value
  that isn't in a list is kept and shown. An engine that can't write files
  isn't offered for building or fixing.
- **`engine:model` in one key.** The page writes `roles.<role>.model`, which
  decides both. A limit is changed in the key that sets it already
  (`roles.<role>` before `budget.<role>`).
- **hall says the defaults.** Each `hall config` entry carries `default`, so
  the page's words can't drift from the code.
- **Settings save by themselves.** Toggles, choices and valid role
  engine/model pairs save on change; text, number, list and custom-amount
  fields save on blur or Enter (Enter adds a line in a list), never per
  keystroke. Escape restores the saved value, invalid input stays visible
  with a plain error without writing the file, and clearing a field resets
  it to the default ("Back to the default").

## Consequences

- The install and sign-in commands are the vendors', read on 2026-12-28.
  They live in `src/engine/check.rs` and can go stale.
- The sign-in state is what the CLI says. A sign-in the vendor has since
  revoked can still read as ready until a run fails.
- The words for a setting are in `src/web/assets/settings.js`; a test fails
  when they name a setting that doesn't exist. A setting without words shows
  its help text under *All settings*.
