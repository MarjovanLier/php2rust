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
- An admin panel (Filament's `PanelProvider`, `Resource`, resource pages, `app/Filament`) stops with a message that names Filament. Never stub it or skip it.
- Cookies use Laravel's `Encrypter` format under `APP_KEY`; the `http` case compares random bytes (cookie values, tokens, `Message-ID`, time stamps) by shape only, and carries cookies and captured values per side.
- Blade compiles to Rust when the tool runs; no Blade engine at request time. Any directive outside the measured list stops.
- Mail goes to a local SMTP sink and outgoing HTTP to a local stub in tests; never a real server.
- `$request->validate([..])` converts only when its rules fix each key's type (`string`, `nullable` with `string`, `in:..`); every other untyped flow still stops (ADR 0015).
- Each new part is measured against PHP 8.3 to 8.6 on the site demo app before its requirement is written.
