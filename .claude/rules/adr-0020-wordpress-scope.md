---
paths:
  - "src/**"
  - "tests/differential/**"
---

# ADR 0020: What of a WordPress site converts

Rationale: `docs/adr/0020-what-of-a-wordpress-site-converts.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Not implemented yet, and the scope of ADR 0001 for WordPress waits for the owner: these checks apply to the work that converts a site.

- Convert a site's own files only, against a Rust model of the WordPress functions and classes they call. Do not convert WordPress core.
- Add a WordPress function to the model only with its requirement in the spec and fixtures that compare it with real WordPress from the corpus.
- A call of a WordPress function outside the model stops the conversion with a message that names it (P2R-48).
- Never put WordPress's code, CSS or JavaScript into php2rust or its output, also not to match `wp_head()` or `wp_footer()`; a theme that calls them stops until the owner decides.
- Keep P2R-12 and P2R-23: a file without `strict_types` or a type given only in a docblock stops.
