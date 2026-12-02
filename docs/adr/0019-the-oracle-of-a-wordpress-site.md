# Run a demo WordPress site written by hand on the corpus release, and fetch the release in CI

Status: proposed on 28 Nov 2026; whether CI fetches WordPress, and the licence of the site's files, are the owner's to decide. It amends ADR 0011, which keeps the corpus out of CI.

php2rust's goal for WordPress is a converted site that answers each page request as the PHP site does, on PHP 8.3 to 8.6 (ADR 0009). The repository gets a small public site, `tests/differential/apps/wordpress`, written by hand for php2rust and never copied from WordPress or another site: one classic theme (`index.php`, `single.php`, `page.php`, `404.php`, `functions.php`, `style.css`) and one plugin (a `demo_book` post type, a tagline setting with a default through `register_setting`, a `[demo_greeting]` shortcode, a `the_title` filter and a `template_redirect` action that sends `X-Demo-Book: yes` on a book's page), every PHP file with `declare(strict_types=1)` and declared types, plus `wp-config.php`, `setup.php` and `run.sh`. No WordPress file enters the repository (ADR 0011).

The PHP oracle runs the site as a visitor sees it. `run.sh` assembles a site in a new temporary directory from the corpus release (`corpus/wordpress-7.1.5`), the SQLite Database Integration plugin from the corpus, and the site's files; `setup.php` writes the plugin's `db.php` drop-in, runs `wp_install()`, deletes the rows `wp_install()` dates now, switches to the theme, activates the plugin and inserts two posts, a page and two books with fixed dates; then `php -S` serves the site where `PHP2RUST_WP_HOME` points (default `http://127.0.0.1:8737`, which `wp-config.php` gives WordPress as `WP_HOME`), and each request's status line, headers and body are saved with WordPress's debug log, PHP's stderr and the database. The keys and salts in `wp-config.php` are fixed strings, which are not secret and keep runs equal. `setup.php` stops `wp_mail()` with a `pre_wp_mail` filter, because `wp_install()` mails the new site's details to the admin address, and an early run of `run.sh` without the filter handed that mail to the machine's sendmail, which bounced it.

`scripts/corpus.sh` fetches the plugin as it fetches the release: `sqlite-database-integration` 3.1.3 from `downloads.wordpress.org`, each of its 41 files checked against the SHA-256 list that wordpress.org publishes at `downloads.wordpress.org/plugin-checksums/sqlite-database-integration/3.1.3.json`, with its own manifest. The recommendation is that CI fetches the release and the plugin with `scripts/corpus.sh`, checksums checked, into a named volume on the owner's runners (ADR 0016), so a site fixture runs in CI as the Laravel fixtures do after `composer install` (P2R-608), and the files stay uncommitted.

Facts this rests on, checked on 28 Nov 2026 on macOS:

- `scripts/corpus.sh` fetched WordPress 7.1.5 (SHA-1 `f79cd80a8f8152edd88ef9be859ae765f2ec6c36`, as wordpress.org publishes) and `wordpress-develop` at the tag `7.1.5` (commit `984163c92ef66b6186538ecf01bacb97fc097541`) in 13 s, and the plugin's 41 files matched the published list (zip SHA-256 `f6ce35e8419d0b9326221a907627d905e25c2a5ba2afc86492811f14c851efe0`). The plugin declares `Requires at least: 6.4`, `Requires PHP: 7.2` and `Tested up to: 7.1.5`.
- Six requests (the home page, two posts, the page, a book, a missing post `/?p=9999`) under PHP 8.3.37, 8.4.28, 8.5.13 and 8.6.0 (Homebrew) answered 200 five times and 404 once. Two runs from a new database gave the same status line, headers and body for every request under each version, with `Date`, `Host` and `X-Powered-By` left out; the bodies were the same under all four versions. No run wrote a notice, warning or deprecation to WordPress's debug log, to the setup's stderr or to the server's log; a deliberate `E_USER_DEPRECATED` in the theme's `functions.php`, as a control, appeared in the debug log.
- A page body is 18.8 to 19.7 KB, and 15 to 16 KB of it is `wp_head()`'s output and 3.4 KB is `wp_footer()`'s: inline CSS from `wp-includes/css`, the emoji loader script, oEmbed and REST links, `<meta name="generator" content="WordPress 7.1.5">`, the canonical and short links. The theme's own markup is under 1 KB of each page.
- A book's page carries the plugin's header and WordPress's `Link` headers: `Link: <http://127.0.0.1:8737/index.php?rest_route=/>; rel="https://api.w.org/"` and the `rel=shortlink` one.
- wordpress.org's licence page says: "we feel strongly that plugins and themes are derivative work and thus inherit the GPL license", and calls it "some legal grey area". The site's theme and plugin are committed under the repository's licence (P2R-80). This record states that position and draws no legal conclusion.

Not checked: the site under nginx with PHP-FPM, the `wordpress-develop` clone's size in a CI volume, the time a CI run spends on the fetch beyond the 13 s measured here, and the refusal of `scripts/corpus.sh` on a checksum that differs, which no run has reached.

This ADR is implemented only in part: the site, `run.sh` and the plugin part of `scripts/corpus.sh` (P2R-620) exist, and no site fixture or runner in the harness exists, and CI does not fetch the corpus.

## Considered Options

- Keep the site's oracle local, as ADR 0011 keeps the corpus: the site fixtures then run only on a machine with the corpus, and CI shows nothing of the site. Simpler, but a site fixture would be evidence in a pull request, not a check.
- Fetch WordPress through Composer (`johnpbloch/wordpress`, `roots/wordpress`) in CI: rejected for the reason ADR 0011 gives, one more dependency manager for one download, and those packages are not wordpress.org's own checksummed release.
- Commit the release or the plugin: rejected, GPL code next to MIT or Apache code (ADR 0011).
- MySQL in a CI service as the site's database: see ADR 0021.
- License the site's theme and plugin GPL-2.0-or-later, apart from the rest of the repository, to follow wordpress.org's position: the owner's decision; it would make the repository hold two licences.

## Consequences

- With the recommendation, CI downloads 35 MB and clones `wordpress-develop` once into a volume, and each site fixture assembles and installs a site, which `run.sh` does in a few seconds per PHP version.
- A move to a newer WordPress or plugin release changes the site's output and is its own change (ADR 0011).
- The site's tests depend on two outside downloads in CI; when wordpress.org is unreachable, the site fixtures fail, and the rest of the suite still runs.

## Spec changes for the implementing work

P2R-620 holds the plugin part of the corpus script, made with this record. Still to come: a requirement for the site's location and its files, CI's fetch (P2R-608 or a new one beside it), P2R-80 for the site's licence once the owner decides, and P2R-82 for the README.
