# Run patterns with look-around on fancy-regex in the output

Status: accepted on 29 Nov 2026. The owner chose `fancy-regex` in the output, and chose that a pattern that fails at the engine's backtrack limit panics, as a known difference (P2R-60).

The output runs a pattern of `preg_replace` and `preg_match` on the `regex` crate (P2R-260), which has no look-ahead and no look-behind. Version 3.0.3 of `StringManipulation` lowers the particles of a surname with `#\bV(?=(?:an|on)\b)#`, `#\bD(?=(?:e[nrs]?|u)\b)#` and `#\bL(?=[ae]\b)#`, and splits off its Mc and Mac prefixes with `#(?<!\p{L})((?:[Mm]a?c)+)(?! )([a-z]?)#u`. Section 33 rewrote two look-around patterns for `regex`, one proof for each form; that does not scale to the forms real code writes. `fancy-regex` is a pure-Rust engine on top of `regex-automata` that adds look-around and backtracking only where a pattern needs them, so the output needs no C compiler.

Facts this rests on, checked on 29 Nov 2026 on macOS with rustc 1.100.0 against PHP 8.3, 8.4, 8.5 and 8.6, which all link PCRE2 10.49:

- `fancy-regex` 0.20.2 refuses `(?-u)` (`ChangingUnicodeModeUnsupported`). Its `RegexBuilder::bytes_mode(BytesMode::Ascii)` matches bytes, with `.` as one byte and `\b`, `\w`, `\d` and `\s` as ASCII classes, which is what PCRE does without the `u` flag.
- The three particle patterns, applied in turn on bytes in `BytesMode::Ascii`, and the prefix pattern in Unicode mode, read as `preg_split` with `PREG_SPLIT_DELIM_CAPTURE` reads it, gave the same result as PHP on all four versions for 1,212,480 strings: every string of up to four characters over 14 characters, 60,000 seeded random strings over 33 characters, and every string of up to six characters over 10 characters, of which 47,572 split. A control run with Unicode's `\b` gave 300 differences, so the comparison sees a difference.
- Adding `fancy-regex` 0.20.2 to the tool and to `tests/support/crates` adds three crates to each lock (`fancy-regex`, `bit-set`, `bit-vec`) and keeps `regex-syntax` 0.8.11 and `regex-automata` 0.4.18, so its Unicode tables are those of P2R-320.
- Its search returns a `Result`: it fails when a pattern backtracks more than 1,000,000 steps, where PHP's `pcre.backtrack_limit` defaults to 1,000,000 and `preg_replace` gives `null`. The library's patterns backtrack a few steps per name.

- One pattern for each other form that P2R-550 and P2R-580 convert gave the same result as PHP on all four versions for the 101,370 strings of the first two sets: in `BytesMode::Ascii` with `preg_replace`, a look-behind with two alternatives and a negative look-ahead (`/(?<=an|on)d(?!e)/`, 21 strings changed), a negative look-behind with `i` (`/(?<![a-z])m/i`, 24,677), `\w` and `\s` around a look-ahead (24,833), `.` with `s` (705), a class with `+` after a look-behind of `\d` (9,670), `\b` in a look-behind (15,683) and `$` with `m` (4,844); in Unicode mode with `preg_split` and its captures, `[- ]\P{L}?` (45,018), `\p{L}` on both sides (9,894), two groups of which one takes part (45,078), `.` over a character of several bytes (822), `\p{L}` around a group (3,900) and a negated class over characters (98,318). A control run, with Unicode's classes for the first seven and bytes for the split patterns without `\p`, differed on 67,847 strings.

Not checked: look-around forms beyond these, look-behind of a variable length, which the spec stops, and how the two engines count steps towards their limits.

## Considered Options

- More rewrites for `regex`, as section 33 did: rejected, because each form needs its own proof, and a look-ahead in `preg_replace` needs capture groups that P2R-261 refuses.
- The `pcre2` crate: rejected. It runs PHP's engine, but it builds PCRE2's C sources, so the output needs a C compiler, and its tables follow the PCRE2 it builds, not the one PHP links.
- `fancy-regex` for every pattern: rejected, because it changes the output of every converted pattern without need. A pattern of `preg_replace` without look-around stays on `regex`. `preg_split` is new, so each of its patterns, all with `u`, runs on `fancy-regex` in Unicode mode, one engine for one helper (P2R-580).

## Consequences

- Output with a look-around pattern or a `preg_split` depends on `fancy-regex` at an exact version, beside `regex` (P2R-263); the tests and an app's `Cargo.toml` build the same version, and a test checks that the tool and the tests lock it alike.
- The tool checks a look-around pattern with the same engine and mode that the output runs, so the output's `expect` on its compile holds.
- A search that hits the backtrack limit panics in Rust, where PHP gives `null`, or `false` for `preg_split`; the README lists it (P2R-60). The PHP fallback after `??` or `=== false` stays dropped, as P2R-261 already drops it.

## Spec changes for the implementing work

P2R-260 (look-around groups in a pattern without `u`), P2R-261 (the helper for such a pattern), P2R-60 (the backtrack limit), P2R-263 and P2R-705 (the crate), and the later sections for the `u` pattern in `preg_split`.
