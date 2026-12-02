# Test a WordPress site through ADR 0012's http case, with the home URL fixed and masks for per-run values

Status: proposed on 28 Nov 2026.

A site fixture is an `http` case of ADR 0012 sent to two servers: the PHP site that `tests/differential/apps/wordpress/run.sh` assembles and serves (ADR 0019), and the Rust server of the converted site (ADR 0013 for the server, ADR 0020 for what it converts). The case gives a method, a path, headers and a body, and the harness compares the status code, the headers the case names and the HTML body, PHP first (P2R-604), with the cases of one fixture sent in order to one server from a new database. Three things differ from a Laravel case:

- Both sides get the same home URL, `WP_HOME`, through `PHP2RUST_WP_HOME` (default `http://127.0.0.1:8737`), because WordPress writes absolute links with the host and port into every page and into its `Link` headers; a Rust server on another port gives the same body only when it writes the same home URL.
- A case may give `masks`, as a golden fixture does (P2R-605): a regular expression and its replacement, applied to both bodies before the compare, for a value that changes per run and that the site cannot fix, such as a nonce in a logged-in page or a form, or a time. The demo site needs none today; a mask is the exception, and a value that can be fixed (the salts in `wp-config.php`, the posts' dates in `setup.php`) is fixed instead (ADR 0010).
- The status line is not compared, only its code, as in ADR 0012, and the headers `Date`, `Host`, `X-Powered-By` and `Connection` are never named.

Facts this rests on, checked on 28 Nov 2026 under PHP 8.3.37, 8.4.28, 8.5.13 and 8.6.0 with `php -S`:

- The six requests of `run.sh` (`/`, `/?p=4`, `/?p=5`, `/?page_id=6`, `/?post_type=demo_book&p=7`, `/?p=9999`) gave the same status line, headers and body on two runs from a new database under each version, with `Date`, `Host` and `X-Powered-By` left out, and the same bodies under all four versions. No mask was needed.
- `/?p=9999` answers `HTTP/1.1 404 Not Found` with the theme's `404.php`, and every other request `HTTP/1.1 200 OK`.
- The headers of a book's page are `Content-Type: text/html; charset=UTF-8`, the plugin's `X-Demo-Book: yes` and two `Link` headers with the home URL; a grep of the six saved header files found `X-Demo-Book` in the book's only.
- A grep of the six PHP 8.5 pages and their headers for `nonce`, for the date of the run and for 10-digit numbers (a Unix time) found none. The demo theme has no comment or search form. A value that changes more slowly than two runs a few minutes apart, such as a nonce's 12-hour tick, would not show in that check, so the grep is the evidence, not the two runs.
- With `PHP2RUST_WP_HOME=http://127.0.0.1:8799`, `run.sh` served the site on that port, and the pages' links named it.
- The first request writes rows (ADR 0021), and the six requests run in the same order on both sides, so a later page reads what the earlier ones wrote on each side.

Not checked: a logged-in request, a POST (a comment or a search), pretty permalinks (which need `php -S` to route through a router script), and nginx with PHP-FPM.

This ADR is not implemented yet: `run.sh` is the PHP side alone, and no case, runner or Rust server exists.

## Considered Options

- A golden fixture per page, recorded from PHP: rejected as the main form, because a page is the answer to a request with a state before it, which the `http` case already models, and golden files of 19 KB pages would hide the site's own markup under core's head and footer; a golden file of one page can still pin a slice.
- Compare the `<main>` element only: rejected, because the converted site must send the whole page, and the head and the footer are where core's output differs first (ADR 0020).
- Run the PHP side on a new port per run: rejected, because the port is in every link of every page.

## Consequences

- A site fixture needs the corpus release, the SQLite plugin, PHP and a free local port, and in CI the fetch of ADR 0019.
- A Rust site must write the home URL it is given into its links, which makes the home URL part of the converted site's configuration (ADR 0023).

## Spec changes for the implementing work

P2R-607's `http` case (from ADR 0012) gains a site form: the assembled site as its PHP side, `PHP2RUST_WP_HOME`, and `masks`; a requirement for `run.sh` or its successor in the harness; P2R-82.
