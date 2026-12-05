# Glossary

**Place**: where a converted value meets a declared Rust type: a return, an argument, a property assignment, a match or `?:` arm, a map value, a shape field, a model field, a parameter or property default, a list element or an append. A place selects which checks its value goes through and gives the stop messages that differ by place. `src/convert/places.rs`, ADR 0024.
