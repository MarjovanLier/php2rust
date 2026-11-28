# Convert a site's own files against a Rust model of the WordPress functions they call, and leave WordPress core to the stop report

Status: proposed on 28 Nov 2026; the scope of ADR 0001 for WordPress, and with it how php2rust treats a file without `strict_types` and a type that only a docblock gives, is the owner's to decide.

A WordPress site is two kinds of code: the site's own theme and plugins, and WordPress core, which loads them, routes the request, runs the hooks, queries the database and prints most of each page. The recommendation is to convert the site's own files, which the site's author can keep strict and typed, against a Rust model of the closed list of WordPress functions and classes they call, written by php2rust's authors one slice at a time and each checked against real WordPress through the harness (ADR 0010, ADR 0017), and to keep ADR 0001 and P2R-12 and P2R-23 as they are, so WordPress core stays a measure in the stop report (ADR 0011) and is not converted.

The model holds no code, CSS or JavaScript of WordPress, which is GPL, so `wp_head()` and `wp_footer()`, whose output is mostly core's assets, stop the conversion until the owner decides whether a converted site may read those assets from a WordPress install when it runs. A classic theme calls both, the demo's included, so under this record no such theme converts end to end before that decision.

What the model would hold first, for the spec to fix one slice at a time:

- The hooks: `add_action`, `add_filter`, `do_action` and `apply_filters`, with WordPress's order by priority, then by the order of adding, and the accepted-arguments count.
- Options: `get_option` with the default that `register_setting` gives while no row holds the option, read from the database of ADR 0019.
- Escaping: `esc_html`, `esc_attr` and `esc_url`, with WordPress's bytes for each input, which differ from PHP's `htmlspecialchars` (`esc_html` does not encode an entity that is already valid, for example).
- The loop and queries: `have_posts`, `the_post`, `get_the_title` (with its `the_title` filter), `get_the_date`, `get_permalink`, `the_content` (with `wpautop`, `wptexturize` and shortcodes) and `new WP_Query(..)` for the arguments a site's code gives.
- Shortcodes: `add_shortcode` and `shortcode_atts`.
- Templates: which theme file answers a request, by WordPress's template hierarchy for the closed list `index`, `single`, `page` and `404`, and the code at the top of a template file, which ADR 0013's controller form does not cover.

Facts this rests on, checked on 28 Nov 2026 with a release build of php2rust as ADR 0011's change left it, all four targets by default:

- The demo site's stop report: each of its 8 PHP files, with `--include` naming the release and the site's `wp-content/`, stops, and no stop line names a version. The counts are a lower bound, because P2R-03 prints only the outer problem of nested spans.

| File | Converts | Stopped by |
|---|---|---|
| `setup.php` | no | P2R-48 (12 lines), P2R-43 (5), P2R-07 (2) |
| `wp-config.php` | no | P2R-48 (27), P2R-35 (1), P2R-43 (1) |
| `wp-content/plugins/php2rust-demo/php2rust-demo.php` | no | P2R-48 (13), P2R-07 (2), P2R-21 (1) |
| `wp-content/themes/php2rust-demo/404.php` | no | P2R-48 (3) |
| `wp-content/themes/php2rust-demo/functions.php` | no | P2R-48 (12), P2R-133 (1) |
| `wp-content/themes/php2rust-demo/index.php` | no | P2R-48 (11) |
| `wp-content/themes/php2rust-demo/page.php` | no | P2R-48 (4) |
| `wp-content/themes/php2rust-demo/single.php` | no | P2R-48 (5) |

- Ranked by the files they block: P2R-48 (8 files, 87 lines: a call of a function the input does not declare, which `--include` does not lift), P2R-07 (2 files: the plugin's two namespaced `const`s, and `__DIR__` and a `foreach` that destructures its value in `setup.php`), P2R-43 (2: the `require`, `require_once` and `exit` statements of `setup.php` and `wp-config.php`), P2R-35 (`$table_prefix`, which WordPress reads as a global and the file itself never reads), P2R-21 (the `[]` of `is_array($attributes) ? $attributes : []`) and P2R-133 (`new \WP_Query(..)`, a class outside the input), 1 each. The calls that P2R-48 stops name 27 WordPress functions and 8 of PHP's (`define`, `defined`, `getenv`, `header`, `is_array`, `fwrite`, `file_get_contents`, `file_put_contents`); `esc_html` is the most frequent, with 8 calls.
- Converted as one directory crate (P2R-170) of the site's `wp-content/`, the run stops on P2R-175 (30 lines: a directory converts to a library, so the hook registrations at the top of the plugin and of `functions.php`, and every template's body, stop), P2R-48 (19), P2R-21 and P2R-133; one run took about 1 s.
- WordPress core, from the first stop report (ADR 0011): 4 of 1,315 files convert under every target. P2R-12 stops 1,044 files and P2R-23 455 files with 13,363 lines; 91 core files declare `strict_types`.
- 18.4 to 19.3 KB of each 18.8 to 19.7 KB demo page, about 97 %, is the output of `wp_head()` and `wp_footer()`: core's inline CSS, the emoji loader script and links (ADR 0017). A model that reproduces those bytes would hold WordPress's CSS and JavaScript, which are GPL, in php2rust's MIT or Apache output, or read them from a WordPress install when it runs.

Not checked: how many of the 27 functions the model needs before the demo theme converts, the size of `the_content`'s filters (`wpautop`, `wptexturize`, `convert_smilies`, `do_blocks`, `wp_filter_content_tags`) as Rust, and a theme other than the demo's.

This ADR is not implemented yet.

## Considered Options

- Convert WordPress core too, under a changed ADR 0001: a file without `strict_types` converts with PHP's coercive conversion of scalar arguments written out at each call, and a type that only a docblock gives counts as declared. Rejected as the recommendation, because PHP does not check a docblock, so a wrong one would make the Rust behave differently with no stop, which ADR 0001 exists to rule out, and P2R-12 and P2R-23 are only the first of the stops the report counts in core (P2R-48, P2R-07 on `global`, P2R-130 on inheritance and Mago's `mixed` findings follow). It is the owner's to decide; a narrower form, a docblock type used only where Mago's analysis gives the same type, was not measured.
- Convert the site's files with core's functions as calls into a PHP process beside the Rust: rejected, because the output would not run without PHP, and every call crosses a process.
- Model `wp_head()` and `wp_footer()` by reading core's assets from a WordPress install when the converted site runs: not taken by this record, because the converted site would then need WordPress's files beside it, and whether that is acceptable is the owner's to decide with the scope of ADR 0001.
- Model them with core's assets copied into php2rust's output: rejected, GPL code in MIT or Apache output (ADR 0011).

## Consequences

- A converted WordPress site needs the model for each WordPress function its files call, and a call outside the model stops with a message that names the function (P2R-48 today), so the stop report of the demo site shows the next function to add.
- php2rust owns the bytes of each modelled function and each needs fixtures against real WordPress, as Laravel's answers need them (ADR 0013).
- WordPress core does not convert under this record; the stop report keeps counting why.
- The demo theme, and any classic theme that calls `wp_head()` and `wp_footer()`, does not convert end to end under this record until the owner decides how those two are modelled; until then, slices can convert the plugin and the parts of the templates that do not reach them.

## Spec changes for the implementing work

A section for the WordPress model: one requirement per function or class, the hooks' order, the template hierarchy for the closed list, the stop message for a call outside the model (P2R-48), and a `wordpress: true` fixture key beside `laravel: true` (P2R-601, P2R-606) that runs a subject on the corpus release; and, once the owner decides, P2R-12 and P2R-23 or their scope.
