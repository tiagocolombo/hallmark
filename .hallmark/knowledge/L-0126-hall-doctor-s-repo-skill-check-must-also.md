---
id: L-0126
kind: rule
scope: ["src/commands/doctor.rs"]
lens: operability
source: ["H-0047/F1"]
status: accepted
used: 0
---
# hall doctor's repo-skill check must also look in the item worktrees, not only the main checkout, because a skill written in an unmerged item's worktree is the normal way such a skill appears.

The reviewer held that skills_check tested only the main checkout's .hallmark/skills directory, so a misnamed skill written in an item's worktree (the flow hallmark-setup recommends) printed no skills line and went unflagged. The fix is for doctor to scan the worktrees as well, or to say plainly that it only inspects base. The finding was still open when the item was approved, so verify whether it was fixed before relying on it. A doctor change should be checked against a skill that exists only in a worktree.
