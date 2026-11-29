---
paths:
  - "src/**"
  - "tests/differential/**"
---

# ADR 0014: The database of a converted app

Rationale: `docs/adr/0014-the-database-of-a-converted-app.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Implemented for the spec's closed forms (P2R-704, P2R-714, P2R-718, P2R-719); the owner chose rusqlite and the schema from `php artisan migrate` on 28 Nov 2026. These checks apply to the work that changes the store of an app.

- A converted app reads and writes SQLite through `rusqlite` with its bundled SQLite, at an exact version. Do not add sqlx or a MySQL driver.
- The app opens a database that `php artisan migrate` created; php2rust writes no `create table`.
- Issue the SQL that Eloquent issues for each converted form, so ids, row order, `NULL` and stored booleans are SQLite's on both sides.
- A single program keeps the in-memory store of P2R-410; only an app gets the database.
- Transactions, locks and model events stop until a slice converts them.
