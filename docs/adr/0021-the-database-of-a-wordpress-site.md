# Give a converted WordPress site the SQLite database its oracle installs, through rusqlite

Status: proposed on 28 Nov 2026; the database and its runtime dependency are the owner's to decide, as ADR 0014's are for Laravel.

The PHP oracle of the demo site (ADR 0019) runs WordPress on SQLite through the SQLite Database Integration plugin: WordPress writes MySQL's dialect, and the plugin's driver translates each query for SQLite. The recommendation is that a converted site opens the SQLite database that the oracle's install created, through `rusqlite` at an exact version as ADR 0014 recommends for Laravel, so the schema has one source (WordPress's install on the plugin), and the Rust model of ADR 0020 issues SQLite's SQL that gives the rows that WordPress's queries give through the plugin. MySQL, WordPress's own database, would follow as its own decision with a MySQL oracle in CI.

What the Rust must match, for the spec to fix with each modelled function:

- The schema the plugin creates: `STRICT` tables, `TEXT COLLATE NOCASE` for WordPress's string and date columns, `INTEGER PRIMARY KEY AUTOINCREMENT` ids, and dates as text such as `2026-01-05 10:00:00`, so an order by title or name is case-insensitive as MySQL's default collation is for these values.
- The options a page reads: `get_option` reads the row of `wp_options`, `autoload` decides which rows WordPress loads at start, and an option without a row gives the default that `register_setting` registered (the demo's tagline has no row).
- The posts a query gives: `wp_posts` filtered by `post_type` and `post_status` and ordered as `WP_Query` orders (the main query by `post_date DESC`, the demo's books by `post_title ASC`).

Facts this rests on, checked on 28 Nov 2026 with PHP 8.5.13 on the demo site after `setup.php`:

- The database holds WordPress's 12 tables (`wp_options`, `wp_posts`, `wp_postmeta`, `wp_users`, `wp_usermeta`, `wp_terms`, `wp_term_taxonomy`, `wp_term_relationships`, `wp_termmeta`, `wp_comments`, `wp_commentmeta`, `wp_links`) and the plugin's 9 tables of its own (`_wp_sqlite_global_variables` and 8 `_wp_sqlite_mysql_information_schema_*` tables, the plugin's emulation of MySQL's `information_schema`). `wp_options` holds 128 rows and `wp_posts` the 5 rows `setup.php` inserted, with ids 4 to 8, because `wp_install()`'s own three rows were deleted.
- With `SAVEQUERIES`, the first request of the home page issued 60 queries, writes among them: `SHOW FULL COLUMNS FROM wp_options`, an `UPDATE` of the `cron` option whose value holds a timestamp of the run, and an `INSERT .. ON DUPLICATE KEY UPDATE` for each widget option that had no row. The request of a post after it issued 6 reads: the language option, theme file transients, the post by id and type ordered by `post_date DESC`, its terms and its meta. A page request can therefore write rows, and the rows it writes depend on the time.
- ADR 0014's measurement of `rusqlite` 0.43.0 (23 crates, 3.18 s clean debug build) holds for a site too; nothing else was measured for WordPress.

Not checked: WordPress on MySQL or MariaDB at all, the plugin's translation of every query the model needs, rusqlite's bundled SQLite against the SQLite that PHP 8.3 to 8.6 link, and whether the cron and widget writes of a first request change any later page.

This ADR is not implemented yet.

## Considered Options

- MySQL or MariaDB, as WordPress runs in production: rejected for now. The oracle would need a MySQL service in CI and the Rust a MySQL driver, a second new dependency, and a converted site's rows would then differ from the SQLite oracle of ADR 0019; it can follow as its own decision.
- Keep the in-memory store of P2R-410 and load the rows at start: rejected, because a page request writes rows (the cron and widget options above), and WordPress's state lives in the database between requests.
- Have the Rust create the schema itself from WordPress's `dbDelta` statements: rejected, because those statements are MySQL's dialect, and the plugin's translation of them, which the oracle runs, is code php2rust would have to copy.

## Consequences

- A converted site depends on `rusqlite` and on a database file that WordPress's installer wrote through the plugin, so deploying one needs PHP once, as ADR 0014's first schema option does.
- The PHP oracle and the Rust read one engine, so a difference in a site fixture is a modelling error, not an engine difference.
- A site that needs MySQL-only behaviour stops.

## Spec changes for the implementing work

A requirement for the database file a converted site opens, one per modelled query in the WordPress section of ADR 0020, and P2R-243's list of output crates.
