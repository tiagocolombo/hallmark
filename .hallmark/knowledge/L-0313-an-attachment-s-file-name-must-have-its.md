---
id: L-0313
kind: rule
scope: ["src/gazette/mod.rs"]
lens: correctness
source: ["H-0091/F4"]
status: accepted
used: 0
---
# An attachment's file name must have its stem and extension cleaned separately, so a non-ASCII stem does not drop the extension and hide the image plate.

safe_name mapped a name such as 截图.png to dashes in the stem and then trimmed the result, which left png with no dot. The image type then went undetected and the page showed a file link instead of a plate. When changing attachment naming, test a name whose stem is entirely non-ASCII and check that the extension survives with its original case.
