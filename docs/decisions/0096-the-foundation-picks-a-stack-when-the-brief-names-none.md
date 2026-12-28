# 0096. The foundation picks the stack itself when the brief names none

Status: Accepted, 2026-12-27. Amends 0080's stack rule. Amended by 0100: the
Architect picks the stack, not the builder.

## Context

ADR 0080 says the Architect picks a new project's stack, and that with no
blueprint the foundation item first asks a product question with two or three
stack options. No blueprints exist yet. `hall project new --brief` now plans
the brief (H-0144), and a question on every brief that names no stack would
hold the foundation, and with it every other item, until someone answers.

## Decision

The foundation is the first decision of a brief's plan, and Hallmark writes
it. It asks no question. A stack the brief names is kept, word for word, in
the foundation's request. When the brief names none, the builder picks the
simplest stack that suits the brief, and its first acceptance criterion says
so. The person can still overrule the pick in review, as with any item.

When blueprints exist, 0080's rule applies again: a blueprint's stack is used,
and the question returns only when there is no blueprint and the brief names
no stack.

## Consequences

A brief with no stack gets a plan that can be applied at once. The cost is a
stack chosen without asking; the first review is where it can be changed.
