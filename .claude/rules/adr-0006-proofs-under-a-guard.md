---
paths:
  - "scripts/prove.sh"
  - "verus/**"
  - "src/printer.rs"
  - "src/convert/numbers.rs"
  - "src/convert/helpers.rs"
  - "src/convert/helper_code/**"
---

# ADR 0006: Run Kani and Verus proofs locally, through a memory guard, not in CI

Rationale: `docs/adr/0006-proofs-run-locally-under-a-memory-guard.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

- Never run Kani or Verus without the script: Kani has no memory limit, and macOS refuses `ulimit -v`.
- CI does not check a proven function: `octal_overflow` in `src/printer.rs`, the `#[kani::proof]` in `src/convert/numbers.rs`, `twelve_hour` and `meridian` in `src/convert/helpers.rs`, and `php_compare` in `src/convert/helper_code/php_compare.rs`. Before you commit a change to one, run both script commands.
- The proof over `php_compare` needs `PROVE_MAX_MB=12288` (10.1 GB peak); so does a run of every Kani proof.
- A helper text in `src/convert/helper_code/` is read with `include_str!` and compiled for tests and Kani with `include!`, so it needs no copy.
- `verus/octal.rs` is a copy of `octal_overflow`. When the function changes, change the copy.
- `twelve_hour` and `meridian` are copies of the 12-hour code in the date helper texts; `the_copies_match_the_helpers` fails when a helper text changes, and then the copy and the proof change with it.
- The script turns on `trim_prefix_suffix` for Kani builds only, so normal builds stay on the pinned Mago. Remove the flag when a Kani release ships a nightly where that feature is stable.
