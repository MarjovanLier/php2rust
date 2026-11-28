---
paths:
  - "src/**"
  - "tests/differential/**"
---

# ADR 0019: The database of a WordPress site

Rationale: `docs/adr/0019-the-database-of-a-wordpress-site.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Not implemented yet, and the database waits for the owner: these checks apply to the work that models WordPress's queries.

- A converted site opens the SQLite database that WordPress's installer wrote through the SQLite Database Integration plugin, with `rusqlite` at an exact version. Do not add a MySQL driver.
- Issue SQL that gives the rows WordPress's query gives through the plugin, with the plugin's schema: `STRICT` tables, `COLLATE NOCASE` text and dates as text.
- An option without a row gives the default that `register_setting` registered.
- A page request can write rows (the cron and widget options); compare what later pages read, never assume a read-only request.
