---
paths:
  - "src/**"
  - "tests/differential/**"
---

# ADR 0023: What a converted WordPress site leaves out

Rationale: `docs/adr/0023-what-a-converted-wordpress-site-leaves-out.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Not implemented yet, and the answer to a request outside a site's scope waits for the owner: these checks apply to the work that converts a site.

- Convert a visitor's pages of a classic theme only: `index.php`, `single.php`, `page.php` and `404.php`, plain links, the site's own plugin, English.
- wp-admin, login and users, the REST API, XML-RPC, oEmbed, feeds, cron, multisite, comments, search, archives, pagination, pretty permalinks, block themes, widgets, menus, the customiser, media, other plugins and translations stop the conversion with a message that names the part. Never convert one without its own decision.
- Read `wp-config.php` for its `define()`s of literals and `getenv()` calls and `$table_prefix`; any other code there stops.
