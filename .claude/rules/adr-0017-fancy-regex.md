---
paths:
  - "src/convert/patterns.rs"
  - "src/convert/helpers.rs"
  - "Cargo.toml"
  - "tests/support/crates/**"
---

# ADR 0017: Run patterns with look-around on fancy-regex in the output

Rationale: `docs/adr/0017-look-around-on-fancy-regex.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

The owner chose `fancy-regex` and a panic at its backtrack limit on 29 Nov 2026.

- A `preg_replace` pattern without look-around stays on the `regex` crate. Only a pattern with `(?=`, `(?!`, `(?<=` or `(?<!` goes to `fancy-regex`, so no other output changes. Every `preg_split` pattern has `u` and runs on `fancy-regex` in Unicode mode (P2R-580).
- A pattern without `u` runs in `BytesMode::Ascii` on the subject's bytes. Never write `(?-u)` into a `fancy-regex` pattern: the crate refuses it.
- The tool checks each `fancy-regex` pattern with the same version and mode as the output, so the output's `expect` on the compile holds.
- Pin `fancy-regex` with `=x.y.z` in `Cargo.toml` and in `tests/support/crates/Cargo.toml`; `tests/lockfile.rs` checks that both locks hold one version.
- A search that reaches the backtrack limit panics (P2R-60). Do not turn it into PHP's `null` or `false`.
- Before a new look-around or `u` form converts, compare it with every target PHP version (ADR 0009) over a corpus with a control case, and record the counts in the ADR.
