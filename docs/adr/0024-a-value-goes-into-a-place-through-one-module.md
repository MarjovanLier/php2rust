# Check and render a value that goes into a typed place in one module

Status: accepted by the owner on 5 Dec 2026.

A place is where a converted value meets a declared Rust type: a return, an argument, a property assignment, a match arm, a `?:` arm, a map value, a shape field, a model field, a parameter default, a property default, a list literal element, and an append to a list variable or a list property. The checks of a value at a place and the Rust that carries it there are in one module, `src/convert/places.rs`. The module takes the converted value, its found type, the declared type and the place, and gives the Rust expression or stops the conversion. Before this, each place called the steps itself: the null check with its own message, `declared_value`, the int-to-float rule of a docblock type, `kept`, `stored` or `owned`, and `wrapped`. The list literal and the two appends did not call `declared_value` and repeated part of its rules by hand. Five fix commits (`f97e1df`, `e30cd8d`, `a1addbc`, `4761f63`, `8ec6982`) each took one rule to more places.

## Considered Options

- One sequence of checks for every place: rejected for this move, because the places do not run the same checks today. A list literal stops a value that is no member of its union with the P2R-797 message, where a return stops it with a P2R-231 message. A list element never becomes a float, where a return widens an int (P2R-25). A `?:` arm stores its value before the null check, and the two defaults run no null check. One sequence would change stop lines, or convert an input that stops today, and the folders cover only the inputs they hold. So the place selects which checks run, in the order each place runs them now, and the module makes the differences visible in one table.
- A fault value for each check, with each place mapping every fault to its message, as ADR 0007 and ADR 0008 do: rejected, because most messages are the same at every place. The place gives the messages that differ: the null message, the stop for an int where PHP keeps the int, and the stop for a value that is no member of a union.
- The PHP expression as input, so that the module also converts the value: rejected, because a match arm and a list literal convert their values before the place is known.
- The narrowed type of Mago against the stored Rust type (`later_type` in `variables.rs` and the property reads in `classes.rs`) in the same module: left for later, because it decides the found type, not what a place accepts.

## Consequences

- A rule that applies to a value at a place is added to `places.rs`, and the table of places shows which places run it.
- A check that a place runs and that needs more than the two types (the PHP type of a model field, with its exemption for the literal `null`, and Mago's type of a shape field's value) stays with the caller or comes in as a fact from it.
- The checks are a pure function of the found type, the declared type, the place and the members of the unions, with unit tests in the module that pin where two places differ. The stop folders still compare each message byte for byte.
- The ownership step is a choice of the caller: kept, stored with the statement's span, owned, or none. An argument takes the module's checks and keeps its own lending code (P2R-231), because how a parameter borrows is not a fact of the place.
- The exact-type check of an append to a list variable (P2R-47) stays with the append, because its message names the list's type.
- A value joined into a string and the argument of a built-in function are operands, not places: they have no declared Rust type, and their null checks (`NULL_JOINED`, `NULL_BUILT_IN`) stay where they are.
- The move changes no output: `cargo test` passes with no change to an expected file. Making two places run the same check is a separate fix, with the spec first (ADR 0003) and a folder for the input that changes.
