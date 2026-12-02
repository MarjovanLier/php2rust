# Leave out everything but a visitor's pages of a classic theme, and decide how the rest answers

Status: proposed on 28 Nov 2026; how a converted site answers a request outside its scope changes ADR 0001 and is the owner's to decide.

A converted WordPress site serves what a visitor who is not logged in reads: the home page, a post, a page and a post of a custom type, through a classic theme's `index.php`, `single.php`, `page.php` and `404.php`, with plain links (`/?p=4`) and the shortcodes, filters, actions and options of the site's own plugin, in English. php2rust converts nothing else of WordPress, and a site file that uses one of these parts stops the conversion with a message that names the part:

- wp-admin and every request under `/wp-admin/`, `wp-login.php` and `wp-signup.php`, so users, login, sessions, cookies, roles and capabilities;
- the REST API (`/wp-json/`, `?rest_route=`), XML-RPC, oEmbed and feeds (`?feed=`);
- WP-Cron and scheduled events, which the demo site turns off with `DISABLE_WP_CRON`;
- multisite;
- comments, search, archives by date, author, category or tag, and pagination;
- pretty permalinks and the rewrite rules;
- block themes, `theme.json`, block templates and blocks in content beyond what `the_content` gives the demo's posts;
- widgets, menus, the customiser, media and uploads;
- plugins other than the site's own, must-use plugins and drop-ins other than the SQLite plugin's `db.php`;
- translations other than English.

The site's configuration reaches the Rust as config does for Laravel (ADR 0015): `wp-config.php`'s `define()`s of literals and `getenv()` calls, read once at start, and `$table_prefix`; any other code there stops. The home URL is part of it (ADR 0022).

A WordPress site answers any URL, so a converted site meets requests it does not serve. Open decision for the owner, which this record does not take:

- Answer a request outside the scope with 404 and document it as a known difference (P2R-60): the Rust serves a visitor's pages, and anything else differs from PHP, by a rule the user can read. Recommended, because it keeps the output a server that needs no PHP, and every page it serves matches PHP's.
- Pass a request outside the scope to the PHP site: the Rust and PHP serve one site together on one database, so a site moves over page by page. This changes ADR 0001 as ADR 0015's second option does, and needs a proxy and a shared database.
- Stop the conversion of any site, because no site's request space is closed: no WordPress site would ever convert.

Facts this rests on, checked on 28 Nov 2026 with PHP 8.5.13:

- The demo site's six requests use only the parts in the first paragraph (ADR 0022).
- On the demo site, `/wp-admin/` answers 302 to `wp-login.php?redirect_to=..&reauth=1` and `wp-login.php` answers 200, both from a server on a port other than the home URL's; a search (`/?s=notes`) on the home URL's port answers 200 with the theme's `index.php` (its `<h1>Latest posts</h1>`).
- The first request of the home page wrote the `cron` option although `DISABLE_WP_CRON` is set, because that setting stops WordPress from running events, not from scheduling them (ADR 0021).
- Each page's `wp_head()` prints links to the REST API, oEmbed and the comments feed, which a converted page must print although their targets stay out.

Not checked: which of the excluded parts the owner's own WordPress sites use most, what PHP's WordPress answers for the other excluded paths, and which events the first request schedules.

This ADR is not implemented yet.

## Considered Options

- Convert login and wp-admin early: rejected, because they keep state that both sides would share byte for byte (cookies signed with the keys of `wp-config.php`, sessions in `wp_usermeta`) and the demo site needs none of them to serve its pages.
- Convert block themes first, as WordPress's default themes are: rejected, because a block theme is a second language (block markup and `theme.json`) that core renders, which is core code ADR 0020 leaves out.

## Consequences

- The first WordPress sites php2rust converts are small sites of posts and pages on a classic theme; a site with a block theme, comments or search stops, and says why.
- Each excluded part that a later slice adds gets its own decision.
- Links that a page prints, such as the REST API's, point at parts the converted site does not serve; under the recommended option they answer 404 there.

## Spec changes for the implementing work

A requirement per excluded part and its stop message, requirements for `wp-config.php`, the scope of a site, and the answer to a request outside it (P2R-60) once the owner decides.
