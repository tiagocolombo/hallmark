---
id: L-0480
kind: rule
scope: ["src/web/assets/app.css"]
lens: first_principles
source: ["H-0132/F3"]
status: accepted
used: 0
---
# A new web CSS rule must match the specificity of the rule it sits beside, or the more specific rule silently wins.

In the web app stylesheet, a selector such as a list inside a columns container with a narrow class outranks a bare class selector added to the same element. A spacing rule written as a bare class therefore never applies. When adding a rule to an element that already has a more specific rule, write it with the same parent selector and check the computed gap or margin, not only that the rule exists.
