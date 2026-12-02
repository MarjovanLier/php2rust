---
paths:
  - "tests/**"
---

# ADR 0022: The http case of a WordPress site

Rationale: `docs/adr/0022-the-http-case-of-a-wordpress-site.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Not implemented yet: these checks apply to the work that adds site fixtures.

- A site fixture is an `http` case of ADR 0012: compare the status code, the headers the case names and the whole HTML body, PHP first. Never compare `Date`, `Host`, `X-Powered-By` or `Connection`.
- Give both sides the same home URL through `PHP2RUST_WP_HOME`; never run the PHP side on a port of its own per run.
- Mask a per-run value (a nonce, a time) only when the site cannot fix it, as a golden fixture masks (P2R-605).
- Send a fixture's cases in order to one server from a new database on each side.
