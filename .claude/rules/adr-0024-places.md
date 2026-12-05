---
paths:
  - "src/convert/**/*.rs"
---

# ADR 0024: Check and render a value that goes into a typed place in one module

Rationale: `docs/adr/0024-a-value-goes-into-a-place-through-one-module.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

- A value that goes into a declared type (return, argument, property, match or `?:` arm, map value, shape field, model field, parameter or property default, list element, append) goes through `src/convert/places.rs`. Do not call the null check, `declared_value`, `kept`, `stored` and `wrapped` in sequence at a caller.
- The place selects which checks run and in which order. Do not make a place run a check it did not run before in a refactor: that is a spec-first fix with its own folder.
- The place gives the messages that differ by place (null, an int where PHP keeps the int, a value that is no member of a union); the module writes every other stop message.
- The caller chooses the ownership step. An argument keeps its own lending code after the module's checks. The P2R-47 exact-type check of an append to a list variable stays with the append.
