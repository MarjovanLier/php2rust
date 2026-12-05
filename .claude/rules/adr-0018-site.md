---
paths:
  - "src/**"
  - "tests/differential/**"
  - "tests/apps.rs"
---

# ADR 0018: A server-rendered site

Rationale: `docs/adr/0018-a-server-rendered-site.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Accepted on 30 Nov 2026 without the owner present; the final report lists each decision for the owner to confirm.

- The measure is `tests/differential/apps/site`, written by hand with neutral names. Its read files (`bootstrap/app.php`, `public/index.php`, `routes/console.php`, config files) take Laravel 13's stock forms, because those are the forms the tool reads; its code, views and migrations are written by hand. Never copy the owner's site, its name, domain, addresses or content into the repository, a commit or a PR; search for them before each commit and push.
- An admin panel on Filament (files under `app/Filament` and `app/Providers/Filament`) stays in PHP behind a split deployment (P2R-919): with each provider's `->path('<prefix>')` a string literal, its files and the `FilamentUser` model are left out, never stubbed or converted; without one, each file stops by name (P2R-728). Never serve a panel path from the converted server.
- Cookies use Laravel's `Encrypter` format under `APP_KEY`; the `http` case compares random bytes (cookie values, tokens, `Message-ID`, time stamps) by shape only, and carries cookies and captured values per side.
- Blade compiles to Rust when the tool runs; no Blade engine at request time. Any directive outside the measured list stops. A site's own view lowers to a PHP function (`src/convert/blade_lower.rs`) that the converter converts; never add a second expression converter for views, and keep the offset map so stops print the view's line and column. A controller method that a web route names and that returns a view lowers the same way in its own file (P2R-781); its data keys become the page view's parameters.
- Mail goes to a local SMTP sink and outgoing HTTP to a local stub in tests; never a real server.
- `$request->validate([..])` converts only when its rules fix each key's type (`string`, `nullable` with `string`, `in:..`, `email`); every other untyped flow still stops (ADR 0015).
- Mail follows `src/convert/helper_code/mail.rs` and `mail_header.rs` (P2R-917, P2R-918), for symfony/mime v7.4.24 and v8.1.10 only, through the `log` mailer or the `smtp` one of `src/convert/helper_code/smtp.rs` (P2R-921), tested against the harness's SMTP sink. Its TLS trusts `webpki-roots` plus the file of `SSL_CERT_FILE`, as PHP's OpenSSL does without `openssl.cafile`; never add a switch that skips the certificate or name check, and never commit a key: the sink makes its CA per run. A mailable lowers in its file (`src/convert/mail_lower.rs`). Run `a_mail_is_written_as_symfony_writes_it` after any change to the header writing; it caught two PCRE details (`$` before a final line feed, an empty first piece of `preg_split`).
- Outgoing HTTP follows `src/convert/helper_code/client.rs` (P2R-913, P2R-914) on ureq `=3.5.2` without default features, with `rustls`. Keep Guzzle's redirects and libcurl's messages in php2rust's own code; never turn on ureq's redirects or gzip. A new failure class or form is measured against PHP with the harness's check service stub first.
- `email` follows `src/convert/helper_code/email.rs` (P2R-906): PCRE2 10.49's measured class table and ICU 79.1's UTS 46 steps, through `icu_normalizer` and `icu_properties` 2.4.0 and `idna` 1.1.0. When PHP's PCRE2 or ICU moves, change the build `email_is_laravels` checks, let it measure the table again and fuzz, before you change a version; a new difference is fixed or listed under P2R-60.
- Each new part is measured against every target PHP version (ADR 0009) on the site demo app before its requirement is written.
- `Str::markdown` goes through comrak `=1.2.0` and php2rust's fixes in `src/convert/helper_code/markdown.rs`, for league/commonmark 2.10.7 and 2.10.10 only (P2R-900, P2R-901). Before another comrak or league release enters, run the date-style fuzz in `tests/apps.rs` against it; a new difference is fixed or listed under P2R-60.
- An array built only for `json_encode()` is a document of two static kinds, a list or a map of literal string keys (P2R-890); never add a general PHP-array value to the output, and stop every use outside the closed list.
