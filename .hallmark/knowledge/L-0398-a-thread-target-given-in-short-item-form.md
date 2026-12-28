---
id: L-0398
kind: rule
scope: ["src/commands/threads.rs", "tests/threads.rs"]
lens: correctness
source: ["H-0111/F3"]
status: accepted
used: 0
---
# A thread target given in short item form must be canonicalised before comparing with the stored thread key.

hall threads accepts item IDs such as 42 or h-42, but a thread key is stored in the canonical H-0042 form, so a raw string compare fails for a valid finding. Canonicalise the item part and compare case-insensitively, then test the short and lowercase forms as well as the canonical one. Without that test the fix is not pinned and can regress unnoticed.
