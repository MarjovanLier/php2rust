---
paths:
  - "src/convert/**/*.rs"
---

# ADR 0024: Check and render a value that goes into a typed place in one module

Rationale: `docs/adr/0024-a-value-goes-into-a-place-through-one-module.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

- A value that goes into a declared type (return, argument, property, match or `?:` arm, map value, shape field, model field, parameter or property default, list element, append) goes through `src/convert/places.rs`: `placed` checks, owns and wraps it; `checked_for` only checks it, for a place whose caller owns or lends the value itself; `fault` gives the problem without refusing, for a caller that records a write first. Do not call `null_for_plain`, `map_clash` or `misplaced` for such a value at a caller.
- The place selects which checks run and in which order. Do not make a place run a check it did not run before in a refactor: that is a spec-first fix with its own folder.
- The place gives the messages that differ by place (null, an int where PHP keeps the int, a value that is no member of a union); the module writes every other stop message. Pin a difference between two places in the module's unit tests.
- An argument keeps its own lending code after the module's checks. The P2R-47 exact-type check of an append to a list variable stays with the append. A joined value and a built-in function's argument are operands, not places.
