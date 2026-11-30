---
paths:
  - "src/**"
  - "tests/differential/**"
---

# ADR 0015: What a converted app leaves out

Rationale: `docs/adr/0015-what-a-converted-app-leaves-out.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Implemented (P2R-700 to P2R-719); the owner chose the whole-app scope on 28 Nov 2026. These checks apply to the work that converts an app.

- Blade, sessions, cookies, auth, queues, events beyond P2R-460, mail, the cache, artisan, scheduling, broadcasting, storage and other service providers stop the conversion with a message that names the part. Never convert one without its own decision. ADR 0018 is that decision for the parts of a server-rendered site it lists; the others still stop.
- A config file of literals and `env()` calls becomes a struct read at start; any other code in it stops.
- `env()` gives what Laravel's `Env::get` gives: the default when unset, the four words `true`, `false`, `empty` and `null` (any case, with or without parentheses), one pair of matching quotes stripped, otherwise the string. Read the process environment only, not `.env`.
- Read `bootstrap/app.php` for the route file, the prefix and the middleware order; do not convert it.
- The app converts only when every file and route converts (the whole-app rule). The files php2rust reads and does not convert (`config/*.php`, `bootstrap/app.php`, migrations, `public/index.php`) count as done when they are read without a stop.
- Request input converts only through the typed reads `string(..)->toString()`, `integer(..)`, `boolean(..)` and `has(..)`. Stop on every flow that hands the request's values on untyped (`validated()`, `all()`, `input(..)`, `Data::from($request->all())`); never model PHP's dynamic values in the output.
