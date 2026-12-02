---
paths:
  - "tests/differential/**"
  - "scripts/*.sh"
---

# ADR 0019: The PHP oracle of a WordPress site

Rationale: `docs/adr/0019-the-oracle-of-a-wordpress-site.md`. The ADR wins on conflict; change this file in the same commit as the ADR.

Implemented in part (the site, `run.sh`, the plugin fetch), and CI's fetch of WordPress and the licence of the site's files wait for the owner: these checks apply to the work on the demo site and its fixtures.

- The demo site lives in `tests/differential/apps/wordpress`. Write its files by hand; never copy a file from WordPress, its default themes or another site.
- Keep every PHP file of the site strict (`declare(strict_types=1)`) with declared types.
- Run the site on the corpus release and the SQLite plugin from `scripts/corpus.sh`, assembled by `run.sh` in a temporary directory. Never commit the release, the plugin, an assembled site or its database.
- Fix what can be fixed (keys and salts, dates, the home URL) so two runs give the same bytes; check two runs before you trust a fixture.
- Read WordPress's debug log after a run: a notice or deprecation from the site's files is a defect of the site.
