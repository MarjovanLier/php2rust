# php2rust

php2rust converts typed PHP into normal, readable Rust. It uses no AI. It reads the PHP
with the [Mago](https://github.com/carthage-software/mago) crates, takes the type of
every value from Mago's analyser, and writes Rust only when every part of the file
converts. Code it cannot convert yet stops the conversion and is listed, so each refusal
shows what to add to the tool next.

The behavioural contract is [docs/spec.md](docs/spec.md). Requirement IDs such as
P2R-46 in messages and tests point into it.

## Install

Clone the repository, then:

```sh
cargo install --locked --path .
```

`--locked` keeps every Mago crate on the pinned version.

php2rust needs `rustfmt` on `PATH`: it lays out its output with
`rustfmt --edition 2024` and an empty configuration, so a `rustfmt.toml` near the output
or in your own rustfmt configuration does not change it. rustup's default profile installs rustfmt; with the minimal profile,
run `rustup component add rustfmt`.

## Use

```sh
php2rust input.php            # Rust on stdout
php2rust input.php -o out.rs  # Rust in out.rs
php2rust src -o crate         # every .php file under src as one library crate in crate/
php2rust app -o crate --include vendor  # also read vendor/ for its types, not converted
php2rust app -o crate --include vendor --migrations database/migrations  # Eloquent models
php2rust input.php --php 8.4 --php 8.5  # only for PHP 8.4 and 8.5
php2rust my-laravel-app -o crate        # a whole Laravel app, see below
```

A directory that holds `artisan` and `bootstrap/app.php` is a Laravel app, which converts
whole or not at all (ADR 0015, P2R-700 to P2R-703). php2rust reads its `vendor/` and
`database/migrations/` on its own, reads `bootstrap/app.php`, `config/*.php` and
`public/index.php` in the closed forms the spec gives without converting them, and converts
`app/` and `routes/api.php`. Any other PHP file outside `vendor/`, `storage/`,
`bootstrap/cache/`, `database/` and `tests/` stops the conversion. The crate builds the
server `app`, which serves the app with hyper 1.13.0, hyper-util 0.1.21, http-body-util
0.1.5 and tokio 1.54.1 as `php -S` would: `DB_DATABASE=<sqlite file> app <address>`,
on the database that `php artisan migrate` made (P2R-712).

An app whose `bootstrap/app.php` routes `web:` is a site app (ADR 0018, P2R-720 to
P2R-727). php2rust reads its `routes/web.php` (redirects and `410` closures so far) and
`routes/console.php`, and compiles the Blade views of Laravel and Symfony that its error
pages and its `/up` health page come from, out of the app's `vendor/`. The server runs each
route through Laravel's `web` group: it encrypts and decrypts the cookies as Laravel's
`Encrypter` does, with aes 0.8.4, cbc 0.1.2, hmac 0.12.1, sha1 0.10.7, sha2 0.10.9,
base64 0.22.1 and getrandom 0.3.4, keeps the session in the `sessions` table, and answers
a forged write with 419. Start it from the app's directory with `APP_KEY` set:
`DB_DATABASE=<sqlite file> APP_KEY=<key> app <address>`. A site's `bootstrap/app.php` may
trust its proxies (`trustProxies(at: '*')`), which makes the server read the
`X-Forwarded-*` headers as Symfony does, and prepend or append its own middleware, which
convert as ordinary classes whose `handle()` takes the rest of the pipeline as `$next`
(P2R-730 to P2R-734).

A site with a Filament admin panel keeps the panel in PHP (ADR 0018 decision 2, P2R-919):
when the panel's provider names its path as `->path('<prefix>')`, php2rust leaves out the
files under `app/Filament/` and `app/Providers/Filament/` and the user model that implements
`FilamentUser`, and converts the rest. Deploy both apps on one database and one `storage/`,
and send `/<prefix>`, the paths under it and Livewire's paths under `/livewire/` to the PHP
app, every other path to the converted server. As for a PHP site, the web server in front
serves the files under `public/` (such as `robots.txt` and Vite's `build/`); the converted
server answers only the app's routes.

`--php <version>`, which may be given more than once, names a PHP version the Rust must
behave on as the PHP does: `8.4`, `8.5` or `8.6`. Without it, the versions are all
three. php2rust analyses the input once per version and writes Rust only when every version
converts to the same Rust. A stop that only some versions give starts with them, as in
`input.php:9:33: PHP 8.4: ...`. So a form that only a newer PHP accepts, such as `final`
on a promoted parameter (PHP 8.5), converts only when `--php` leaves the older versions out, and `trim($s)` with one argument, which PHP
8.6 changed, converts only without 8.6.

`--include <path>`, which may be given more than once, reads every `.php` file under the
path (such as Composer's `vendor/`) for its classes, functions and constants only, so the
input's types that name them resolve. Included files are never converted or reported, a
file that cannot be read, is not UTF-8, does not parse or has a path that is not UTF-8
is skipped, and a class or function of PHP or of the input keeps its meaning over one
of the same name in an included file (a polyfill changes nothing).
A type or call that names an included class still stops the conversion until php2rust
learns that class.

`--migrations <dir>` reads a Laravel migrations folder for the columns of each table, so
an Eloquent model (a class that extends `Illuminate\Database\Eloquent\Model`, read from
`vendor/` with `--include`) becomes a struct of its columns and `$model->column` a field
read. Only columns of a known Rust type become fields (ints, strings, and casts to
`integer`, `string` or `boolean`); dates, decimals, uncast booleans and other casts are
left out. A model with an accessor, a `casts()` method that is not a literal map, another
attribute or another member that may change what a read gives gets no struct. A docblock
type on `$table`, `$fillable`, `$guarded`, `$hidden`, `$casts` or `$timestamps` that
differs from Laravel's, such as `@var list<string>`, does not stop, because PHP never checks
it and the tool reads the value itself; a docblock type that the value does not fit still
stops. A model with
Laravel's `#[ObservedBy(X::class)]` or `#[ObservedBy([X::class, ..])]` keeps its struct:
its reads convert unless an observer has a `retrieved` method, and `create` on it stops,
because Laravel runs the observers there and the store does not. `ObservedBy` must come from
`--include`, and each observer must be a class that the input or `--include` declares, with
its parents, interfaces and traits, none of them built into PHP.
A relation method such as `public function posts(): HasMany { return
$this->hasMany(Post::class); }` leaves the output, as `casts()` does, when it is `public`
with no other modifier, no parameter and no attribute, its name equals no column and does
not start with `__`, its return type is one of nine Laravel relation classes from
`--include`, and its body is that one `return` of the matching helper with string or
`X::class` arguments, optionally followed by one or more of `withTimestamps()`,
`withPivot('..')` and `wherePivotNull('..')` (after `belongsToMany`), `limit(n)` and
`with('..')`. Any other relation method, and every use of a relation, still stops. `public
function getRouteKeyName(): string { return '<text>'; }` also leaves the output, because
Laravel calls it only for route binding, `getRouteKey()` and API resources; it may carry
`#[\Override]` (or `#[Override]` after `use Override;`) when `Model` declares the method, and a
call of it still stops.
`M::create([..])`, `M::find($id)` and `M::query()->where('c', $v)->first()` convert against a
store the output keeps in memory, one list of rows per model and thread that starts empty:
a table that a migration seeds stops, and the store holds no row that a seeder or another
process inserts, enforces no constraint and compares strings byte for byte. The same chains
ended by `sole()` or `firstOrFail()`, and `M::findOrFail($id)` and
`M::query()->findOrFail($id)`, throw Laravel's
`ModelNotFoundException` or `MultipleRecordsFoundException` with Laravel's messages, which a
`catch` of those classes catches. `M::query()->get()`, with or without `where` calls before
it, and `M::all()` give the rows in creation order as a Laravel collection, which becomes a
`Vec` of its elements; so does any `Collection<K, T>` type of Laravel (Eloquent's or the
base class) whose elements have a Rust type and are neither nullable nor objects of a class
that changes them. A collection converts only where it is read in
order: a `foreach` without a key, `count()`, and the methods `count()`, `isEmpty()`,
`isNotEmpty()` and `first()` without arguments; any other use stops, because a collection
is an object that a caller and a callee share. In these chains,
`->when($value, function (Builder $query, $value): void { $query->where('c', $value); })`
(or the same as an arrow function) converts to a condition that skips the filter when
`$value` is falsy by PHP's rules, as Laravel does; php2rust tells the analyser that
`when()` returns the builder for such a callback. Other queries and saving models still
stop the conversion. Migrations are never converted.

With a directory, php2rust analyses all its `.php` files together, so a class of one file
is known in the others, and writes one Rust module for each PHP namespace below the
namespace the files share: `Acme\Shop\Model` in a package whose files all sit under
`Acme\Shop` becomes `model.rs`, and the shared namespace becomes `lib.rs`. A module names
the items of other modules with `use crate::...;` lines. The output directory must not
exist yet; `rustc --edition 2024 --crate-type lib crate/lib.rs` builds the crate (with
the `indexmap` crate for map output, see below).

Output that holds a map uses the `indexmap` crate (`use indexmap::IndexMap;`). The
`Cargo.toml` that builds it needs `indexmap = "2"` under `[dependencies]`; php2rust writes
no `Cargo.toml`. With plain `rustc`, pass the built crate:
`--extern indexmap=<path to libindexmap.rlib> -L dependency=<its deps directory>`.
Output that calls `preg_replace()`, `preg_match()` or `preg_replace_callback()` uses the
`regex` crate through `::regex::` paths, and needs `regex = "1.13"` with its default
features in the same way (`--extern regex=<path to libregex.rlib>` with plain `rustc`);
its patterns keep escapes that older versions reject, and the `u` form below needs the
Unicode tables of the default features. `preg_replace_callback()` also needs `indexmap`, because
its callback takes the matches as an `IndexMap`. A `preg_replace()` pattern with look-ahead
or look-behind runs on the `fancy-regex` crate through `::fancy_regex::` paths, and needs
`fancy-regex = "0.20"` in the same way (`--extern fancy_regex=<path to
libfancy_regex.rlib>`); a search past its backtrack limit of 1,000,000 steps panics where
PHP gives `null` (ADR 0017).

| Exit code | Meaning |
|---|---|
| 0 | Converted. |
| 1 | The file holds PHP that php2rust does not convert yet. Each problem is printed as `path:line:column: message`. Nothing is written. |
| 2 | The arguments are wrong, the file cannot be read, is not UTF-8 or is not valid PHP, rustfmt cannot be run, fails on the output or changes its own layout when run again, or the output cannot be written. For a directory: no `-o`, an `-o` directory that exists or sits inside the input, or no `.php` file. An `--include` path that does not exist, is neither a file nor a directory, or holds a directory that cannot be listed. A `--migrations` path that does not exist, is not a directory or cannot be listed, or a second `--migrations`. Nothing is written. |

The output compiles with no warnings under `rustc --edition 2024 -D warnings` (given the
`indexmap` crate for map output and the `regex` crate for pattern output), and
`rustfmt --edition 2024 --check` with the default configuration leaves it unchanged. Its
layout is that of the rustfmt on `PATH`, so another rustfmt version may lay out the same
code differently; the tests use the rustfmt of the pinned toolchain. Its first line is a
comment that points to the known differences below.

## Supported PHP

php2rust reads PHP 8.4, 8.5 and 8.6, the three newest branches that php.net lists as
supported (see `--php` above). Mago, which php2rust
reads PHP with, knows the built-in functions of PHP 8.5, so a function that only PHP 8.6
has stops. The file must start with `declare(strict_types=1);`. Version 1 converts:

- the types `int` (`i64`), `float` (`f64`), `bool`, `string` (`String`) and `list<T>`
  (`Vec<T>`), and `void` as a return type. Narrower types such as literal values,
  integer ranges, `non-empty-string` and `non-empty-list<int>` widen to these. A
  docblock may refine `array` to `list<T>` or to an array shape.
- array shapes with string keys (`array{year: string, month: string, day: string}`):
  a `#[derive(Clone, Debug)]` struct named from its keys in byte order
  (`DayMonthYearShape`, fields `day`, `month`, `year`). A literal
  `['year' => $y, ...]` becomes a struct literal with its fields in the order written,
  and `$s['year']` becomes `s.year`; `$s['note'] ?? ''` works on a nullable field.
  A shape is passed as `&S` and copied on assignment, as an object is.
- nullable types: `?T` and `T|null` become `Option<T>`, also as list elements
  (`list<?int>`); a nullable `string` or list parameter becomes `Option<&str>` or
  `Option<&[T]>`. `null` becomes `None` and a value goes into an `Option` as `Some(..)`.
  `=== null` and `!== null` become `is_none()` and `is_some()`, and `$a ?? $b` becomes
  `unwrap_or` (or `unwrap_or_else` when `$b` could have an effect). Inside
  `if ($v !== null)`, after an `if ($v === null)` whose body always leaves, and in the
  matching arm of `$v !== null ? .. : ..`, `$v` is a plain value (`if let` and
  `let ... else`). After such an `if ($v === null)` at the top level of a function or
  method body, or of the file, whose body ends with `return` or `throw`, later statements
  may assign `$v` again when it holds a string, list, map, int, float, bool or enum: a
  copy line (`let mut v = v.to_string();`) makes the plain value the body's own.
  A nullable object or shape (`?Point`) becomes `Option<Point>`, and
  `Option<&Point>` as a parameter.
- one `namespace Acme\Shop;` right after the `declare`, and `use` imports of classes,
  functions and constants, with or without `as`, grouped or not. They give no Rust: names
  resolve as PHP resolves them, and calls such as `\strlen()` and `namespace\helper()`
  find their function.
- enums declared at the top level, pure or backed by `int` or `string`: a Copy Rust enum
  with UpperCamelCase names (`IN_REVIEW` becomes `InReview`). Cases (also `self::Case`
  inside the enum), `===` and `==` comparisons, `?Suit`, lists of enums, `->name`,
  `->value`, `Suit::from()`, `Suit::tryFrom()` (an `Option`) and `Suit::cases()`
  convert. The Rust enum holds only the helper methods the file uses. An enum may hold
  methods (`pub fn name(self, ...)`, with `match ($this)` as `match self`) and static
  methods.
- static methods in classes and enums (`pub fn` without `self`), called as `C::m()`,
  `self::m()` or `static::m()`; the types `self` and `static`, and `new self` and
  `new static`.
- class and enum constants whose value is a literal or an enum case
  (`private const string TAG = 'x';` becomes `pub const TAG: &str = "x";`), read as
  `C::NAME`, `self::NAME` or `static::NAME`. Constant names become SCREAMING_SNAKE_CASE.
  A list of string literals (`const array YEARS = ['19', '20'];`) becomes
  `pub const YEARS: [&str; 2]`, which only a `foreach` reads, as owned strings.
- readonly classes declared at the top level whose constructor only promotes typed
  properties (`public function __construct(public int $x) {}`): a `#[derive(Clone,
  Debug)]` struct with a `new` function and `&self` methods. `new C(...)`, property reads
  (`$p->x`), method calls (`$p->m()`, also as a statement), `$this`, objects as
  parameters (`&C`) and return values, and lists of objects convert. An object is copied
  on assignment, as a string is, so no PHP code can tell that Rust holds two copies.
  A readonly class may also declare typed properties without a default that its
  constructor's body sets once each (`$this->isLegacy = $race?->isLegacy() === true;`):
  `new` computes each value with a `let`, then builds the struct.
- classes that are not readonly, which may also declare properties in their body with a
  type and a literal default (`public int $count = 0;`). Their properties can change:
  `$o->p = v`, `+=`, `-=`, `*=`, `.=`, `++`, `--` and `$o->p[] = v`, also through a
  chain (`$this->items[0]->qty++`). The struct of such a class, and of a class that
  holds one, derives only `Debug`, because its objects are never copied: each moves, or
  the conversion stops. A method that changes its object takes `&mut self`, and an object
  parameter becomes `&C`, `&mut C` or `C` (when the function keeps it), decided for the
  whole file. A `foreach` over a list of such objects borrows the list
  (`for x in &mut xs`).
- functions declared at the top level, as `pub fn` that can be called before their
  declaration. Every parameter and return type must be declared. A `string` parameter
  becomes `&str` and a `list<T>` parameter `&[T]`. A call may use any letter case, as
  in PHP. Statements outside functions become `fn main()`; a file of only functions
  becomes a library. A function or method may change its own `string` or list
  parameter: its body then starts with a copy (`let mut p = p.to_string();`), as PHP
  passes one.
- parameter defaults that are literals, `null` (for `?T` or `T|null`), `[]`, enum
  cases or class constants whose value is a string literal (`self::TRIM`, passed as
  that literal), in functions, methods and constructors. A call that leaves a parameter out
  passes its default in Rust. Named arguments (`f(1, wide: true)`) convert when they
  follow the order of the parameters, and of a built-in function when each one names
  the parameter at its own position (`str_replace('a', replace: 'b', subject: $s)`).
- variables with PHP's function-wide scope. Names become snake_case, and a Rust keyword
  becomes a raw identifier (`r#type`). Strings and lists are copied on assignment, as
  in PHP.
- `if`, `elseif`, `else`, `while`, `for`, `foreach` (value only and `key => value`),
  `break`, `continue` and `return`. `while (true)` and `for (;;)` become `loop`.
- `match` as the whole value of a `return`, of `$v = match (...) {...}`, or of
  `$v .= match (...) {...}` on a string variable (as `v += &match .. {..}`): a Rust
  `match` on an int, bool, string or enum, whose conditions are literals or enum cases.
  Several conditions in one arm become `a | b`, and `default` becomes `_`, or is left
  out when the other arms already cover every enum case or both `true` and `false`.
- `$c ? $a : $b` with a bool condition: `if c { a } else { b }`, of int, float, bool,
  string, enum, object or shape arms, or of `?int`, `?float`, `?bool`, a nullable enum,
  object or shape where the place it stands in has such a type. String arms are lent,
  and the result is copied once where a `String` is needed:
  `(if c { "a" } else { "b" }).to_string()`.
- `+`, `-`, `*`, unary minus, `+=`, `-=`, `*=`, `++` and `--` on two ints or two floats,
  `%` on ints, `===` and `!==` on two ints, floats, bools or strings, `==` and `!=` on
  two ints, floats or bools, `<`, `>`, `<=` and `>=` on two ints, two floats or two
  strings (numeric strings as numbers, as PHP 8 compares them, through `php_compare`), and `&&`,
  `||` and `!` on bools. `<<`, `>>`, `<<=` and `>>=` on ints, by a literal count from 0
  to 63. `$a === []` and `$a !== []` on a list or a map become `a.is_empty()` and
  `!a.is_empty()`.
- the casts `(int)` of a string, which reads the number at its start as PHP does, and
  `(string)` of an int or a string.
- strings built with `.`, `.=` and interpolation of simple variables (`"Hi $name"`,
  `"Hi {$name}"`) from string and int values, and `echo` of string and int values.
- lists: the literal `[a, b]`, the empty list `[]`, append (`$a[] = x`) and read
  (`$a[$i]`). A read of a string offset (`$s[$i]`) gives that byte as a string.
- the built-in functions `count()`, `strlen()`, `intdiv()`, `fdiv()`, `min()` and
  `max()` of two or more ints, `ctype_digit()`,
  `str_starts_with()`, `str_ends_with()`, `str_contains()`, `substr()`,
  `in_array($v, [...], true)` on a list literal, `trim()`, `ltrim()` and `rtrim()` with
  one argument or with a character list (`'a..z'` ranges as PHP reads them),
  `ucfirst()`, `lcfirst()`, `ucwords()` with one argument, `strrev()`, `strtolower()`,
  `strtoupper()`, `str_repeat()`, `str_replace()` on strings and on lists, maps, list
  literals and string-or-array unions of strings (replaced in PHP's order by
  `php_str_replace`), `implode()` of a
  list of strings, `explode()` without a limit, `checkdate()`, and `sprintf()` with a
  literal format of text, `%s`, `%d` and `%%`. Where PHP's rules differ from Rust's
  standard library, the output holds a small private helper function that copies them
  (`php_int`, `php_offset`, `php_substr`, `php_trim`, `php_ltrim`, `php_rtrim`,
  `php_ucfirst`, `php_lcfirst`, `php_replace`, `php_explode`, `php_charmask`,
  `php_trim_chars`, `php_ltrim_chars`, `php_rtrim_chars`, `php_checkdate`,
  `php_ucwords`, `php_preg_replace_callback`, `php_str_replace`, `ctype_digit`), only
  when it calls one.
- arrow functions as the callback of `array_map` or `preg_replace_callback`, which run
  it at once: `array_map(fn(int $x): int => $x * $by, $xs)` becomes
  `xs.iter().copied().map(|x: i64| x * by).collect::<Vec<_>>()`, and a string list goes
  through `.map(String::as_str)` first. The callback takes one typed parameter and may
  read int, float, bool and enum variables of the enclosing body, and nullable ones
  of these types. `array_map` also
  takes a first-class callable of a function of the input or of `trim`, `ltrim`,
  `rtrim`, `strtolower`, `strtoupper`, `ucfirst`, `lcfirst` or `ucwords`, as
  `array_map(ucwords(...), $words)`. `preg_replace_callback(P, fn(array $m): string =>
  .., S) ?? 'literal'` gives the callback the matches as an `IndexMap` with the keys
  `"0"`, `"1"` and on, as PHP passes them, for a pattern of the kind that
  `preg_replace()` takes (see below) that cannot match the empty string or a byte above
  `7F`.
- integer literals in every PHP form, float literals, and single-quoted and
  double-quoted strings.
- exceptions of PHP's built-in classes (`Exception`, `RuntimeException`,
  `InvalidArgumentException` and the other SPL exceptions): `throw new
  RuntimeException('msg', 3)` becomes `Err(PhpException::new(..))`, a function that
  throws returns `Result<T, PhpException>`, and a call of one ends in `?`.
  `try`/`catch` (also `catch (A | B $e)`, `Exception` and `Throwable`) becomes labelled
  blocks that test the class with PHP's class tree; `$e->getMessage()`,
  `$e->getCode()` and `throw $e` convert, and so do `default => throw ..` in a `match`
  and `$x ?? throw ..`. An uncaught exception in `fn main()` exits with code 255.
- classes that implement `ArrayAccess` with a docblock `@implements ArrayAccess<K, V>`:
  `offsetGet()` and the other three methods become plain methods whose `mixed`
  parameters and return take K and V, and `#[Override]` on them is left out.
  `gettype($v)` gives its answer from `$v`'s type, and so does `is_scalar($v)` for a
  scalar `$v`; for any other `$v`, Mago reports the check as impossible and the
  conversion stops.
- the input's own interfaces, as traits: a get-only property (`public string $value
  { get; }`) becomes a getter that a class gives from its property and a backed enum
  from its `value` or `name`. An interface may extend `ArrayAccess` with
  `@extends ArrayAccess<K, V>`, whose methods stay plain methods of the class, and
  `#[Override]` on a method of an interface is left out. A type that names such an interface
  (`?GenderInterface $gender`) takes the Rust type of the one class or enum that
  implements it (`Option<Gender>`); a Rust caller can pass only that type.
- a `mixed` parameter of a static method, typed by the join of the arguments that the
  input's own calls pass (an offset or value of an `ArrayAccess` method passes its K or
  V); `return (string) $v;` as the first statement under `if (is_scalar($v))` converts
  as the first arm of `is_scalar($v) ? (string) $v : ..` does.
- declared union types (`int|string $id`, `bool|array{...}|string|null`): each becomes
  a generated enum with one variant per member (`IntOrString { Int(i64), String(String)
  }`), values go into it as `IntOrString::Int(5)`, and `is_scalar()`, `gettype()` and
  `(string)` on a union value become a `match` over its variants. `is_int()`,
  `is_float()`, `is_bool()` and `is_string()` on a union value become `matches!`, and
  `if (!is_string($v)) { continue; }` or `if (is_string($v)) { .. }` binds the string
  (`let IntOrString::String(v) = &v else { continue; };` then `let v = v.as_str();`), as
  a check against null does.
  Other uses of a union value (echo, maths, comparisons) stop.
- `$o?->p` and `$o?->m($x)` on a nullable object become `o.as_ref().map(|o| ..)`,
  and `??` works on the result. On a call or an earlier `?->` (`C::find($id)?->a()?->b()`)
  each link gets its own `map` or `and_then` over the value, whose argument may be any
  expression that does not throw, and `?->` calls an enum's methods too.
- maps (`array<string, V>`, `array<int, V>`, `array<array-key, V>`): each becomes an
  `IndexMap`, which keeps PHP's key order. A string or `array-key` key becomes text, so an
  int key `5` and the key `'5'` are one key, as in PHP. A literal with a key on every
  element or none (keys 0, 1, 2), `$m = []`, `$m[k]`, `$m[k] = v`, `unset($m[k])`,
  `isset($m[k])`, `array_key_exists()`, `$m[k] ?? $d`, `count()` and `foreach` convert.
  A field of a declared shape may hold a union (`array{key: string, value: string|bool|int}`
  gives the field a `BoolOrIntOrString`), also in a declared list or map of such shapes.
  A declared map may hold a union (`array<int|string, scalar>`), and a declared union
  may hold one map (`array<string, int>|string` gives `MapOrString { Map(..), String(..)
  }`). An array shape value goes where a map with text keys is needed as
  `IndexMap::from(shape)`: the output then holds a `From` impl that puts the PHP keys
  in the order of the array literals that build the shape, which must all list them in
  one order.
- `preg_replace(P, R, S) ?? 'literal'` and `preg_match(P, S)` read as a bool (a
  condition, `!`, `&&`, `||`, or `=== 1`, `!== 0`, `=== 0` and `!== 1`), where `P` is a
  string literal, or a class or enum constant of the input with a literal value,
  without the `u` flag, such as `'#\D#'` or `'# {2,}#'`. The pattern becomes a
  `regex::bytes` pattern in `(?-u)` mode, which matches bytes with ASCII classes as
  PCRE does without `u`, and the output holds the helper `php_preg_replace` or
  `php_preg_match`. The pattern may use literals and escaped punctuation, `.`,
  `\d \w \s \b` and their capitals, `\t \n \r \f \xhh`, `\x{..}` up to `7F`, classes
  with ranges and POSIX names, `( )`, `(?: )`, `|`, the quantifiers and their lazy
  forms (a count `{n}` not after a group), `^`, `\A`, `\z`, and `$` with the `m` flag;
  the flags `i`, `m` and `s`. One form with `u` converts in `preg_match()` read as a
  bool: `'#(?<!\p{L})mc(?! )#u'`, with another delimiter that does not end the
  pattern early (such as `/`, `~` or `{ }`), `u` once or more, and any word of ASCII
  letters and digits in place of `mc`, becomes
  `r"(?:^|\P{L})mc(?:[^ ]|$)"`, which matches when the look-around does.
  In `preg_replace()` the pattern may also hold look-ahead `(?= )`, `(?! )` and
  look-behind `(?<= )`, `(?<! )` of one fixed length, not nested; it runs on
  `fancy-regex` through the helper `php_preg_replace_around`. Two list literals of the
  same length (`preg_replace(['#a#', '#b#'], ['b', 'c'], $s) ?? ''`) apply each pattern
  in turn, as PHP does. A private static method whose whole body is
  `return preg_replace($p, $r, $s) ?? $s;` is left out of the output, and each call
  converts as that `preg_replace` with the call's own patterns and replacements.
  `preg_split(P, $s)` and `preg_split(P, $s, flags: PREG_SPLIT_DELIM_CAPTURE)` (or with
  the limit `-1`) convert for a pattern with `u` and no other flag, without `\d \w \s \b`,
  their capitals and POSIX classes, and with `\p{L}`, `\P{L}` and look-around, to the
  helper `php_preg_split` on `fancy-regex`, which gives a `Vec<String>`; a check of its
  result against `false` is always false.
- traits that hold only constants: `use T;` in a class or enum copies the trait's
  constants into it, and the trait itself writes nothing. A constant whose value is an
  array of string keys and string values becomes a slice of pairs
  (`pub const MAP: &[(&str, &str)] = &[("a", "b")];`) that `strtr($s, self::MAP)` reads
  as `php_strtr(s, Name::MAP)`, a helper with PHP's rule: the longest key that matches
  at each position wins, and replaced text is not read again. `strtr($s, [$k => $v])`
  with an array literal of string keys and values becomes
  `php_strtr(s, &[(k, v)])`.
- `DateTime` as the `Copy` struct `PhpDateTime` (year, month, day, hour, minute,
  second), and `DateTime|false` as `Option<PhpDateTime>`.
  `DateTime::createFromFormat($format, $text)` becomes
  `php_date_create_from_format(format, text)`, a helper that reads the format at run
  time with PHP's rules for `d j m n Y y H G h g i s A a`, `!`, `|`, a space, `#`, `?`
  and `\`:
  the widths of the numbers, a field out of range that carries into the next one
  (`19800230` is 1 March 1980), and a field the format does not set that takes the
  current UTC date or time. `$d->format($f)` becomes `php_date_format(d, f)` with the
  same letters. `$v instanceof DateTime`, `$v === false` and their negations become
  `is_some()` and `is_none()`, or bind the date as a null check does, also as the
  first operand of `if (!$v instanceof DateTime || ..) { return ..; }`, which becomes a
  let-else and an `if` with the rest of the condition. `date_parse($d->format('Y-m-d
  H:i:s'))` becomes the struct of the shape `array{year: int, month: int, day: int,
  hour: int, minute: int, second: int}`, read from the date's fields.
  `date_create_immutable_from_format($format, $text)` converts the same way, and a
  `DateTimeImmutable` takes the type of a `DateTime`; `instanceof` names the class Mago
  gives the value. The format letter `e` reads the time zone `UTC` in any letter case.

## What stops the conversion

Anything not listed above stops the conversion. php2rust then prints every problem with
its line and column, and writes nothing. Its own messages end with the requirement ID;
the others are findings of the Mago analyser. In short:

- PHP that version 1 does not convert, for example closures other than the callbacks
  above, interfaces, casts other
  than the two above, `print`, `printf`, `exit`, heredoc, global constants other than
  `true` and `false`, and built-in functions other than those above. `in_array()`
  without `true` as its third argument, because PHP then compares loosely.
- An empty attribute group `#[]`, which PHP fails to parse and Mago accepts, and a comment
  with `@mago-expect` or `@mago-ignore`, which would hide a Mago finding.
- A parameter default that is not a literal, `null`, `[]`, an enum case or a string
  class constant, a `null`
  default for a type that is not nullable, and a default before a parameter without
  one. Named arguments in another order than the parameters, a positional argument
  after a named one, a spread argument, a named argument of a built-in function at
  another position than its parameter's, and a named argument of a built-in method.
- A function, variable or parameter named like a helper (`php_int`, `php_substr` and the
  others above), which would hide it. A shift by a count that is not a literal from 0 to
  63, and a write to a string offset.
- For the string functions: a `trim()`, `ltrim()` or `rtrim()` character list, written
  as a literal or a class constant, with a `..` that starts no range or a byte above
  `7F`, a `str_repeat()` count that may be negative, a `str_replace()` with a string
  search and an array replacement (PHP throws a `TypeError`), a subject that is not a
  string, a list of other elements or with a spread, an array literal with keys, or a
  union with other members or of another form than a literal, constant, variable,
  parameter or property read on one of them or on `$this`,
  `implode()` with one argument or
  with a glue other than a literal, constant, variable, parameter or property read on
  one of them, `explode()` with a limit or an empty separator, and any
  `sprintf()` format other than text, `%s`, `%d` and `%%`, or with an argument count
  that does not match.
- For patterns: a pattern that is not a literal or a constant of the input, the `u`
  flag outside the one `preg_match()` form above (also that form with another flag, or
  in `preg_replace()` and `preg_replace_callback()`), every flag other than `i`, `m`
  and `s`, a byte that is not printable ASCII (a
  real tab), `$` without `m`, `^` with `m`, `\p` and look-around outside the `u` form
  above, backreferences, `\v`, `\Z`, a
  quantifier after a quantifier or an assertion, a count after a group, a repeat of a
  part that can match the empty string, and every form not listed above.
  `preg_replace()` without `??`, with a default that is not a string literal, with a
  limit, with a pattern that can match the empty string, with a replacement that is not
  a literal or a constant or that holds `$` or `\`, or with a subject that is not a
  string. `preg_match()` with matches, or with its result used any other way
  (`=== false`, `== 1`, stored).
- For `DateTime`: `new DateTime()`, every method but `createFromFormat()` and
  `format()`, `DateTimeImmutable` other than from `date_create_immutable_from_format()`,
  and `DateTimeInterface`, a union of `DateTime` with a
  type other than `false`, a comparison of two dates, `=== null`, `??` and `?->` on a
  `DateTime|false` value (it holds `false`, not `null`), a literal format with a letter
  the helpers do not read, or with `*` or `+` for `createFromFormat()`, `format()` on a
  value that may be `false`, `instanceof` with another class, a read of the date in
  the rest of a `||` condition where the let-else does not apply (the body reads the
  date or does not end with `return`, `throw`, `break` or `continue`, the `if` has an
  `else`, or a `for` with a step holds a `continue` or `break` of the body), and
  `date_parse()` of any other text or into a variable whose docblock gives another
  type.
- For traits and `strtr`: a trait with a method, a property or a `use` of another
  trait, a `use` with a block of conflict rules, a trait the input does not declare, a
  trait constant whose name the class or another trait it uses declares too, a trait
  named twice in one class, a trait named like another class-like or with a name PHP
  reserves, a trait that no class or enum of the input uses, and a trait inside a
  function. A
  string map constant with an empty or repeated key, a key or value that is not a string
  literal, no pairs, or a use other than the second argument of `strtr`. `strtr` with
  three arguments, with an array other than such a constant or a literal of string
  pairs, or with an empty or int key in the literal.
- For callbacks: an arrow function anywhere else, without a parameter type or with
  more than one parameter, `fn&`, a read of a string, list, object or map of the
  enclosing body, a write, a call that throws or `?? throw` in the body, `$this`, a
  `match` body, a nested arrow function, and a long `function () { .. }` closure.
  `array_map` over a map, a list of other elements or several lists, or with a
  callback given as a string or a variable. A `preg_replace_callback` pattern that can
  match the empty string or a byte above `7F`, and a callback without `array $m` and
  the return type `string`. `ucwords()` with delimiters.
- A `?:` without its middle part (`$a ?: $b`), inside another `?:`, of lists, of a
  nullable string or list, or with a string arm that is a call, a joined string, or a
  property read or list element on a call or `new`.
- For array shapes: an optional key (`key?:`), an int key, a key with no Rust name (a
  shape open to other keys, `...<string, int>`, is a map), a shape that holds an object or an enum without
  cases, two shapes that give one struct name, a struct name that an enum or class
  already has, comparing, printing or changing a shape, `isset` or `empty` of an
  element, `??` on an element of a list element, a key that is not a string literal,
  a read on an array
  literal, a literal with a repeated key, a spread or an element without a key, an int
  for a `float` field (PHP keeps the int), a list of nullable objects (`list<?Point>`),
  and a class that holds itself through `?C` (`?Node $next` in `Node`). A shape where a
  map is needed when two literals build it in different key orders, when no literal
  builds it, when a field has another type than the map's values, or when the map has
  int keys. An array literal where a union is needed, and a union's map value used in a
  condition, `count()`, `is_array()` or `(string)`.
- For exceptions: the input's own exception classes (they need `extends`), `Error` and
  `TypeError`, an unimported `RuntimeException` inside a namespace, a constructor
  argument other than the message and the code, an exception object kept or passed
  on, `finally`, a `try` inside a `try` or its catch, `break` or `continue` that leaves
  a `try` body, a `try` body that throws nothing, catches with different variable
  names, a catch after `Exception` or `Throwable`, a catch variable the function
  already uses, a `match` whose every arm throws, a `throw` in a `?:` arm, and a call
  that throws in the default of `??`.
- For `ArrayAccess`: a class without `@implements ArrayAccess<K, V>`, or with a K or V
  that has no Rust type or is a float, another interface beside it, and `$o['k']` on
  such an object (call `offsetGet()`). Any attribute other than one `#[Override]` on
  those four methods.
- A namespace with braces, a second namespace, or one after other code. Imports that PHP
  rejects (two imports with one name, an import named like a class or function of the
  file, `as self`) or warns about (`use Foo;` outside a namespace).
- A class that is abstract, extends a class, implements an interface other than
  `ArrayAccess`, uses a trait other than one of constants, implements `ArrayAccess` or
  uses a trait and comes after code outside functions (PHP declares it only when
  execution reaches it), or
  holds a static property, a constructor with a body other than one that sets the
  readonly class's own declared properties, or a method whose name starts with `__`. A declared property without a type or a literal default, or that is static,
  readonly or hooked. A nullable type that holds objects whose class changes them
  (`?Cell`, `?list<Cell>`), the type `parent` and `parent::`,
  a class that holds itself, a method named `clone` or `new`, a `final private` method,
  two methods whose names differ only in letter case, and a function that assigns to
  its own object parameter.
- A static method called through an object, a method that is not static called with
  `::`, `$this` in a static method, and `self::` outside a class or enum.
- A constant whose value is not a literal or an enum case, two constants in one
  `const`, a constant named like a case or another constant of its type, `C::class`, and
  a constant as a `match` condition. An enum method named `name`, `value`, `from`,
  `tryFrom` or `cases`.
- Comparing, printing, cloning or testing an object (`==`, `===`, `echo`, `clone`,
  `instanceof`, `if ($object)`), and `??` on a property or a method call. `?->` on a
  value that cannot be null, before `->` in a chain (`$a?->b->c`), on a class that
  changes its objects, on a void method or one that throws, and, on a variable or
  property, with an argument that is more than a literal, a constant, a variable or a
  property read.
- A union inside a list, a union field of a shape no declared type names, a union whose
  PHP type and docblock type
  disagree on int and float, `(string)` of a union that may hold a float, a list, a map,
  a shape or an object (outside `is_scalar($v) ? (string) $v : ..`), and a union value passed
  where another union type is needed. `is_string()` and its kin on a value that is not a
  union, a use of the member value after a test in any other form
  (`if (!is_string($v) || $b) { return; } strlen($v)`), which narrows nothing, and a write
  to a narrowed variable while its binding holds.
- For maps: a value type that is `mixed` or a class that changes its objects, a union
  value type outside a declared type, a second map inside a union, a key type other than
  int, string or `array-key`, a list, or a shape outside the rules above, where a map is
  needed, a map where a list or shape is needed, a map where a map of other key or value
  types is needed (`array<string, int>` for `array<string, ?int>`), a float, bool, null or union key, a
  string key of an int-keyed map, an int for a `float` value, `$m[] = v`, a key with
  `foreach` over a map with text keys, `+=`, `++` or `??=` on an element, a write or
  `unset` of an element of a map property, comparing or printing a map, `isset` or
  `array_key_exists()` on anything but a map, and a `foreach` that changes its map.
- A copy of an object whose class changes its objects: `$b = $a;` followed by a read of
  `$a`, `return $this;`, or a property or list element of such an object used as a value.
  A change through a call result, `??=` on a property, a write to a list element of a
  property, an assignment to a `foreach` value of such a class, and a `foreach` over a
  list of such objects that a call or a list literal gives. A property write
  (`$g->n = 1;`) that nothing reads afterwards, which rustc rejects as unused. An int
  appended to a `list<float>` property, or a list of ints assigned to one, because PHP
  keeps the ints. For a parameter that changes its object, an argument that is not a
  variable, a parameter, `$this`, a `foreach` value, a chain of property and list reads
  on one of them, or `new`.
- A statement that changes an object and names it again, such as `$a->add($a->next())`
  or `$this->text .= $this->text`, other than the three forms rustc accepts (see P2R-147
  in `docs/spec.md`). Inside a `foreach` over a list of such objects, a use of the object
  that holds the list other than through its other properties.
- A `match` anywhere other than a `return` or an assignment, on a value that may be
  null, with a condition that is not a literal or an enum case, with two `default`
  arms or two conditions of the same value, or without `default` where its arms leave a
  value out (every int or string `match` needs `default`).
- An enum with an interface, a trait other than one of constants, an attribute or a
  backing value that is not a
  plain literal, an enum declared inside a function or a block, and an enum declared
  after other code outside functions: PHP declares an enum only when execution reaches
  it.
- A type with no single Rust type: `mixed`, `null` on its own, `array` without a list
  element type, a key and value type or a shape, or a union of different types other than
  `T|null`. A missing
  parameter or return type.
- A value that may be null where PHP gives null a meaning Rust does not copy, or where a
  plain value is needed: in `echo`, string building, arithmetic, a shift, a cast, a
  condition, `foreach`, a list read, a string offset, a built-in function, or for a
  parameter or return type that is not nullable. Also `==` with `null`, `??` on a list
  element, `??=`, and a write to a variable while a check against null binds it.
- PHP behaviour that Rust would not copy exactly: `/` (use `intdiv()` or `fdiv()`), `**`,
  `<=>`, `==` on strings, arithmetic or comparison that mixes int and float,
  a float or bool in `echo` or in a string, a condition that is not a bool, an
  assignment or `++` used as a value, a write to a list index, and a `foreach` by
  reference or one that changes the list it iterates.
- A read that a path reaches with no assignment before it, a variable whose type
  changes, a value that is assigned and never read, and two PHP names that give the same
  Rust name.
- A name whose snake_case form is not a plain ASCII Rust name: `$_2` (it would become
  `2`), and any name with a letter outside ASCII, such as `$größe` or `$naïve`.
- Code that rustc would reject: a statement that no path reaches, int arithmetic that
  always overflows, `%` or `intdiv()` by a zero the tool can prove, and a function that
  calls itself on every path.

## Known limitations

php2rust refuses some valid PHP that version 1 converts in other forms:

- An empty list that is read while it is still empty (`$a = []; echo count($a);`) stops
  when its variable name also holds a list of another element type in the same body,
  for example as a `foreach` value, because php2rust takes the element type from every
  read and write of the name.
- `$s = "$s"` stops as an assignment of a variable to itself.
- Every int overflow and every zero divisor that the tool can prove stops (P2R-50), also
  where rustc would accept the code, for example `%` by a variable that is 0 on every
  path through an `if`.
- A variable that may be null stays an `Option` after an assignment that PHP knows makes
  it not null, except after `if ($c === null) { $c = 0; }` as a top-level statement of a
  function or method for an `int`, `float`, `bool` or enum (P2R-293). Such a check
  inside another block, or for a string, list or object, still leaves `$c` an `Option`,
  so a plain use such as `$c + 1` or `echo $c` stops. A new variable from `??` works:
  `$n = $c ?? 0;`.
- A list holds `Option` elements only when its first write holds `null`:
  `$xs = [1, 2]; $xs[] = null;` stops.
- A `for` step that reads a variable that a let-else in the loop body checks stops, also
  where Rust would accept the code.
- A write to a variable after an `if ($v === null)` that returns stops when the check is
  not at the top level of the function body, when the body leaves in another way than
  by ending with `return` or `throw` (an `if` and `else` that both return), and when a
  `foreach` after it takes the name `$v`.
- `Nothing::from($v)` on an enum without cases stops: the call never returns, and rustc
  rejects the code after it.
- Visibility is not copied: private methods and constants become `pub` in Rust.
- A single input file still converts alone, so a class from another file of a library is
  unknown there (Mago reports it); convert the library's directory instead. A directory
  converts to a library only: code outside functions stops, and an item of a package
  outside the directory is unknown.
- In a directory, every enum, class and function needs a Rust name of its own across the
  whole crate, and two spellings of one namespace in other letter case stop.
- A `match` on a value that Mago narrows stops where PHP never fails. After
  `if ($s === Suit::Hearts) { return 0; }`, a `match` with arms for every other case
  stops: without `default` because Rust needs every case, and with `default` because
  Mago finds that arm unreachable and gives it no type. `match ($n % 2)` with arms `0`,
  `1` and `-1` stops for the same two reasons. Handle the narrowed case inside the
  `match` instead of before it.
- A nullable property read after a check against null is still an `Option`, so
  `if ($this->name !== null) { return $this->name . '!'; }` stops. Read the property into
  a variable first.
- A `match` that starts a new variable stops when its arms are all `[]` or all `null`,
  or when its list arms differ in whether their elements may be null (`[null, 1]` and
  `[5]`), because no arm gives the variable its type. Assign the variable first.
- When php2rust cannot work out the class of an object a method is called on, it treats
  the call as a change when any class of the file has a method of that name that changes
  its object. The caller's object parameter then becomes `&mut`, which can stop code
  that would otherwise convert.
- A `foreach` over a list of objects whose class changes them stops when a call or a
  list literal gives the list, also where only reading would compile. Put the list in a
  variable first.
- The rule of one changed object per statement is stricter than rustc: for example
  `$a->log .= "{$a->hits}"` stops, and so does a call that changes a list element
  when its arguments read the same object, even another property of it
  (`$this->items[0]->add($this->qty)`). Read the value into a variable first.
- A docblock type that uses a cycle of `@psalm-type` or `@phpstan-type` aliases
  (`X = Y` and `Y = X`), in the input or in an included class whose method (its
  constructor too) the input calls, makes Mago 1.61 recurse without end: php2rust aborts
  with a stack overflow (exit 134) and prints no reason.

## Known differences from PHP

- An `int` that overflows in `+`, `-`, `*`, `+=`, `-=`, `*=`, `++`, `--` or unary
  minus: PHP turns it into a `float`. Rust panics in a debug build, and in a release
  build the value wraps silently unless the crate sets `overflow-checks = true` in
  `[profile.release]`.
- `%` of `PHP_INT_MIN` by `-1`: PHP gives `0`, Rust panics in every build.
- `intdiv(PHP_INT_MIN, -1)`, and division by zero in `intdiv()` or `%`: PHP throws an
  error (exit code 255 when uncaught), Rust panics (exit code 101) with a different
  message.
- Reading a list at a negative index or past its end: PHP warns and gives `null`. Rust
  panics.
- Reading a map at a key it does not have (`$m['k']` without `??` or `isset`): PHP warns
  and gives `null`. Rust panics.
- Reading a string offset past either end of the string: PHP warns and gives `""`. Rust
  panics.
- `substr()` or a string offset that cuts a character of more than one byte, and
  `strrev()` of such a character: PHP gives the raw bytes, Rust gives U+FFFD (three bytes) in their place, so later lengths,
  comparisons and joins of that value differ too. The same holds for a
  `preg_replace()` that removes part of such a character, and for `trim()` with a
  character list that is not a literal or a constant and holds a byte above `7F`.
- `trim()` with such a character list that holds a `..` that starts no range: PHP
  warns and Rust does not; both remove the same bytes.
- A pattern that runs past PCRE's backtrack, recursion or JIT stack limit: PHP's
  `preg_replace()` and `preg_replace_callback()` give `null`, so `??` gives the
  default, and `preg_match()` gives `false`. Rust's `regex` has no such limit and gives
  the full result. A `preg_replace()` pattern with look-around and a `preg_split()`
  pattern run on `fancy-regex`, which panics past its own backtrack limit of 1,000,000
  steps.
- The `u` form of `preg_match()`, and a `preg_split()` pattern with `\p{L}` or `\P{L}`,
  where a letter that only one Unicode version has stands where the pattern reads it:
  Rust's `\p{L}` follows Unicode 16.0 (`regex-syntax`
  0.8.11, which the tests build), PHP's follows the PCRE2 it links (17.0 for PCRE2
  10.48, 14.0 for 10.42), so that occurrence can count in one and not in the other.
- The `u` form of `preg_match()` on a subject that is not valid UTF-8 in PHP (after a
  cut character, above): PHP gives `false`, so a condition, `=== 1` and `=== 0` are
  false and `!== 0`, `!== 1` and `!` are true; the Rust subject holds U+FFFD there and
  matches as any other.
- An array shape that becomes a map, where a PHP caller outside the converted code
  built the array in another key order: the Rust map has the order of the converted
  code's literals, because a struct has no order.
- `Suit::from()` with a value that no case has: PHP throws a `ValueError` (exit code 255
  when uncaught), Rust panics (exit code 101).
- An `int` property that overflows in `+=`, `-=`, `*=`, `++` or `--`: PHP throws a
  `TypeError` (exit code 255 when uncaught), because a typed property cannot hold the
  float; Rust panics in a debug build, as for a variable.
- `str_repeat()` with a count that is negative at run time, and `explode()` with a
  separator that is empty at run time: PHP throws a `ValueError` (exit code 255 when
  uncaught), Rust panics (exit code 101), or `str_repeat()` of an empty string gives an
  empty string.
- `str_replace()` where the search is a string at run time and the replacement an
  array (a union hides it from the tool): PHP throws a `TypeError`, Rust panics.
- `strtr()` with an array literal whose key is empty at run time, on a text that is
  not empty: PHP warns and skips the key, Rust skips it without the warning.
- `DateTime::createFromFormat()` where the format leaves a field unset: PHP fills it
  from the current date and time of its default time zone (`date.timezone`, UTC when
  not set), Rust from the current UTC date and time. Under a zone other than UTC, PHP
  also moves a local time that falls in a gap of the zone forward, and Rust does not.
- A date format read at run time with a letter the helpers do not read (or `*` or `+`
  for `createFromFormat()`), and a text with a NUL byte: PHP reads the letter or throws
  a `ValueError`, Rust panics (exit code 101).
- The format letter `e` on a time zone other than `UTC`, or on an offset such as
  `+02:00`: PHP reads the zone or gives `false`, Rust panics (exit code 101).
- `date_parse()` of a date whose year is above 9999, which the carries can give: PHP
  misreads the text (the year less 8000, hour 10), Rust gives the date's fields.
- An unqualified function call inside a namespace, where that namespace has a function
  of the same short name in code php2rust does not read (code given neither as input
  nor by `--include`, a symbolic link below an include path, or an included file that
  is skipped): PHP calls that function, Rust calls the built-in or the input's global
  function of that name. Give a link's target as its own `--include`.
- A request to a converted Laravel app with a form or query value that is not UTF-8
  after decoding: Laravel reads its bytes, the Rust reads no input there.
- A config value of a converted Laravel app from an environment variable that is not
  UTF-8: the Rust reads U+FFFD in place of each byte that does not decode.
- A header value of a converted Laravel app's answer with a control byte other than a
  tab: PHP answers 500 for CR or LF and sends any other such byte, the Rust leaves the
  header out.
- A request to a converted Laravel app with a file part of a multipart body under a key
  that a form request validates: Laravel validates the upload, the Rust a missing key.
- A request to a converted Laravel app whose `Content-Type` is not UTF-8: the Rust reads
  U+FFFD in place of each byte that does not decode, so a multipart boundary with such a
  byte does not match.
- A request with a body over 8 MiB to a converted Laravel app, on PHP 8.6: `php -S`
  answers 413 with its own HTML page, the Rust with Laravel's 413 of PHP 8.4 and 8.5.
- A request to a converted Laravel site while `storage/framework/maintenance.php` exists:
  PHP serves the maintenance page, the converted server ends with exit code 1.
- A request with `Expect: 100-continue` to a converted Laravel app: hyper sends the interim
  answer `100 Continue` before it reads the body, `php -S` sends none.
- A request that `php -S` and hyper parse apart: hyper answers 400 for `<`, a backtick,
  DEL, a tab or a raw byte above `7F` in the path, `"` or such a byte in the query, a
  target without a leading `/` and `http:///x`, some of which `php -S` passes to
  Laravel; hyper passes raw UTF-8 in the path, an absolute target without a path, a
  target with a user and a method in lower case, where `php -S` closes the connection;
  and `php -S` answers an unknown method with a 501 page, the Rust with the router's
  answer.
- The errors above that Rust turns into panics are not exceptions, so a
  `catch (Throwable $e)` does not catch them.
- An uncaught exception writes a shorter message than PHP's (no file, line or stack
  trace); the exit code is 255, as in PHP.
- A site's component slot or view output that starts or ends with a form feed under
  PHP 8.6: Laravel trims it there, the converted site keeps it as 8.4 and 8.5 do.
- An answer from a site's response cache: PHP replays the stored headers in lower case,
  the first answer's `date` among them; the converted site sends its own.
- A `route()` that throws while a site's own error view renders: Laravel answers its
  fallback page with the view's status, the converted site its 500.
- `json_encode()` of a string that is not valid UTF-8 in PHP: PHP gives `false`, the
  Rust encodes the string with U+FFFD in place of each byte that does not decode.
- A model's date stored as text other than `Y-m-d H:i:s` or `Y-m-d`: Laravel reads a
  number as a Unix time and other text with `Carbon::parse`, the Rust panics and the site
  answers 500.
- `Str::markdown()` on a text with a link reference definition followed by a line or holding
  more than a destination and one title, or with an HTML line of CommonMark's seventh kind
  right after a paragraph or a table inside a list or a quote: league writes its HTML, the
  Rust panics and the site answers 500.
- `paginate(<n>)` on a page whose offset `(page - 1) * <n>` leaves the int range: PHP 8.4
  casts the float offset to 0 and shows the first rows, PHP 8.5 and 8.6 throw; the Rust
  panics and the site answers 500, as on PHP 8.5 and 8.6.
- A site form's `email` rule under a PHP whose PCRE2 or ICU has other Unicode tables than
  PCRE2 10.49 and ICU 79.1, or without the intl extension: a character that those tables
  class otherwise, or a domain label above ASCII whose ASCII form is near 63 bytes or the
  whole form near 255, can pass on one side and fail on the other.
- An exception that Laravel reports in a converted site (its 500): Laravel writes its record
  with the stack trace into `storage/logs/laravel.log`, the converted site writes none.
- A view's `old('<key>')` when the old input of that key is an array, other than in
  `{{ old('<key>') }}` (500 on both sides) or a strict comparison with a string: PHP gives
  the array, the Rust null.
- A converted site's HTTP client (`Http::asForm()->post(..)`): the text after `cURL error
  <n>:` follows curl 8.23 and differs under another libcurl, such as the older one of the
  `php` Docker image, which writes `<host> port <port>`; a failure other than an unknown
  host, a connection that cannot be made, a timeout or an empty answer gives `cURL error 56`
  with the client's own text; the URL after `for` keeps its path as written, where PSR-7
  percent-encodes a space or `é`; https checks the server against the Mozilla roots of `webpki-roots`,
  not the system's store; no proxy from the environment is used; the connect time also
  bounds the host lookup; a relative `Location` with `.` or `..`, one Guzzle refuses and
  one of another scheme join the request's URL as text; the site's one thread waits for each
  exchange.
- A converted site's mail (`Mail::to(..)->send(..)`): under symfony/mime 8.1.10 a display
  name `0` is left out, where 7.4.24 and the Rust write it; a domain above ASCII that ICU's
  `idn_to_ascii` refuses for a reason other than its length gives the `idna` crate's
  verdict; the `smtp` mailer checks a TLS server against the Mozilla roots of
  `webpki-roots` and the file `SSL_CERT_FILE` names, not the system's store, php.ini's
  `openssl.cafile` or `SSL_CERT_DIR`, gives rustls's text for a refused TLS server, offers no `CRAM-MD5` or `XOAUTH2`, and names a
  host that does not resolve as `Name or service not known`.
- A site's admin panel path and Livewire's paths (P2R-919): the converted server answers
  them as its own routes do, where PHP serves the panel; the split deployment sends them to
  PHP, so a visitor never sees the difference.
- A file under a site's `public/`: the converted server answers only the app's routes; the
  web server in front serves these files, as it does for the PHP site.
- Comments and docblocks are not copied (version 1).

## Development

The tests need PHP 8.4, 8.5 or 8.6 and the Rust toolchain pinned in
`rust-toolchain.toml` (`rustup toolchain install` installs it). The case folders run
their PHP side with `php` on `PATH`, or with the binary that `PHP2RUST_PHP` names; CI
runs them once per version. A folder with `php.txt` (one version per line) converts for
those versions only and runs its PHP side only under them:

```sh
PHP2RUST_PHP=/opt/homebrew/opt/php@8.4/bin/php cargo test --test folders cases
```
 Each folder under
`tests/cases`, `tests/stops` and `tests/errors` is one test, and `cargo test` also checks
that each requirement from P2R-07 to P2R-49, from P2R-100 to P2R-599 and from P2R-800 to
P2R-899 starts the name of a case or stop folder.
The crate has no library target, so `cargo test --bins` runs only the unit tests. A plain
`cargo test` leaves out the tests that build and serve converted crates, which take
minutes; `cargo test --features apps` runs them too. CI runs only the unit and folder
tests (P2R-77): the app tests and the differential harness are for finding forms those
tests miss, and each form they find gets a case, stop or unit test (P2R-608).
To run one kind of folder, or only the folders whose name holds some text:

```sh
cargo test --test folders stops
PHP2RUST_FOLDER=p2r-290 cargo test --test folders
```

To rewrite every
`expected.rs` and `expected.txt` from the current output:

```sh
PHP2RUST_BLESS=1 cargo test --test folders
```

Review the diff before you commit it.

### Differential harness

`tests/differential` runs a fixture once on PHP and once on the Rust that php2rust
writes, and PHP is the oracle (ADR 0010, P2R-600 to P2R-609). A fixture is one JSON file
in `unit/`, `feature/`, `golden/` or `e2e/`, named after the requirement it exercises,
and its subject is a hand-written PHP file or directory in `subjects/`. The harness
writes a PHP driver with typed print helpers, runs it on PHP, converts the subject and
the driver as one crate, and runs that crate through a one-line `main`.

A fixture with `"laravel": true` runs its PHP side on the real Laravel and laravel-data
that `tests/differential/laravel/composer.lock` pins. Install them once; without them the
harness skips those fixtures and says so:

An `e2e` fixture with `app` in place of `subject` sends HTTP requests to a whole app in
`tests/differential/apps/` (P2R-610, P2R-611): `demo` is a JSON API, `site` a
server-rendered site, and `site-cache` a site behind a response cache, which needs PHP 8.4
(P2R-770). Each has its own `composer.lock`; install it once in each app's directory, as
for the Laravel fixtures.

```sh
composer install --working-dir tests/differential/laravel
composer install --working-dir tests/differential/apps/demo
composer install --working-dir tests/differential/apps/site
composer install --ignore-platform-req=php --working-dir tests/differential/apps/site-cache
cargo test --features apps --test differential                          # every tier
PHP2RUST_FIXTURE=p2r-410 cargo test --features apps --test differential  # the fixtures whose name holds p2r-410
```

A golden fixture lists inputs only. Record what PHP gives, read every recorded file in
the diff, then commit it; the command refuses to run in CI, and `PHP2RUST_BLESS` never
writes these files. With Xdebug installed, recording also prints each subject line that
no input reached:

```sh
PHP2RUST_RECORD=1 cargo test --features apps --test differential golden
```

### WordPress corpus

php2rust measures its progress on a WordPress release that is never committed (ADR 0011,
P2R-620 to P2R-624). `scripts/corpus.sh` downloads the release, checks it against the
SHA-1 that wordpress.org publishes, clones `wordpress-develop` at the same tag and writes a
manifest. `scripts/corpus-report.sh` runs php2rust on each core file once per target and
writes a dated report of the stops to `corpus/reports/`. With PHP binaries as arguments,
the report also lists the harness fixtures that pass under each one:

```sh
scripts/corpus.sh
scripts/corpus-report.sh /opt/homebrew/opt/php@8.4/bin/php /opt/homebrew/opt/php@8.5/bin/php
```

Both read the corpus from `corpus/`, or from the directory that `PHP2RUST_CORPUS` names,
and WordPress 7.1.5, or the version that `PHP2RUST_WORDPRESS` names. A pull request
quotes the report's counts; the report stays in the corpus.

`scripts/corpus.sh` also fetches the SQLite Database Integration plugin (3.1.3, or the
version that `PHP2RUST_SQLITE` names) and checks each file against the SHA-256 list that
wordpress.org publishes. `tests/differential/apps/wordpress` is a small site written by
hand, a classic theme and a plugin (ADR 0019). `run.sh` assembles it on the corpus
release in a temporary directory, installs it on SQLite, serves it with `php -S` and saves
each page with WordPress's debug log:

```sh
tests/differential/apps/wordpress/run.sh /opt/homebrew/opt/php@8.5/bin/php /tmp/site
```

### Proofs

Kani and Verus prove two checks that decide what converts, the 12-hour clock of the
date helpers, and the digit test of `php_compare`. CI runs neither tool, so run the proofs by hand after you change one of
these:

| Proof | Tool | What it shows | Bound |
|---|---|---|---|
| `a_shift_converts_exactly_when_rust_accepts_its_count` (`src/convert/numbers.rs`) | Kani | A shift converts exactly when Rust accepts its count for every value (P2R-167) | none |
| `octal_overflow_is_true_only_for_an_escape_above_377` (`src/printer.rs`) | Kani | No input panics, and a true answer points at an escape from `\400` to `\777` (P2R-49) | 6 bytes |
| `octal_overflow_finds_an_escape_above_377_at_the_start` (`src/printer.rs`) | Kani | Such an escape at the start is always found (P2R-49) | 6 bytes |
| `octal_overflow` (`verus/octal.rs`) | Verus | The scan follows the three-digit rule for every input, indexes in range and does not overflow (P2R-49) | none |
| `a_twelve_hour_time_reads_back_as_the_hour_it_wrote` (`src/convert/helpers.rs`) | Kani | `h` with `A` writes each hour of the day as 1 to 12 and reads it back to the same hour (P2R-592) | hours 0 to 23 |
| `a_meridian_puts_the_hour_in_its_half_of_the_day` (`src/convert/helpers.rs`) | Kani | `am` gives the hours 0 to 11 and `pm` 12 to 23 for each hour `h` reads (P2R-592) | hours 0 to 12 |
| `a_byte_is_between_zero_and_nine_exactly_when_it_is_a_digit` (`src/convert/helpers.rs`) | Kani | `$byte >= '0' && $byte <= '9'` through `php_compare` holds exactly for the ten ASCII digits (P2R-810) | one ASCII byte |

Kani checks the real functions, and for the date helpers, which the output holds as text,
Rust copies whose expressions `the_copies_match_the_helpers` finds in that text.
`php_compare` lives in `src/convert/helper_code/php_compare.rs`, which the helper text
reads with `include_str!` and Kani compiles with `include!`, so the proof checks the
output's text itself. Verus cannot build php2rust with its Mago dependencies,
so `verus/octal.rs` holds a copy of `octal_overflow`. Change the copy when you change
the function.

Run every proof through `scripts/prove.sh`, which caps memory and time:

```sh
scripts/prove.sh kani --harness octal_overflow_is_true_only_for_an_escape_above_377
PROVE_MAX_MB=12288 scripts/prove.sh kani      # every Kani proof, one at a time
scripts/prove.sh verus
```

The proof over `php_compare` peaked at 10.1 GB in 337 s on 30 Nov 2026, because Kani
models the float parse that no one-byte input reaches, so it and a run of every Kani
proof need `PROVE_MAX_MB=12288`.

Kani 0.68.0 and its solvers have no memory limit, and macOS refuses `ulimit -v`. The
script runs the proof in its own process group and adds up the resident memory of every
process in that group. If the total passes `PROVE_MAX_MB` (default 4096) or the run
passes `PROVE_MAX_SECONDS` (default 900), the script stops the whole group. It refuses
`-j`, because parallel proofs add their memory together. Verus also passes
`PROVE_SOLVER_MB` (default 1024) to Z3, which enforces that limit itself. Measured
peaks on 25 Nov 2026: 2.5 GB for a run of every Kani proof (the build included) and
0.3 GB for Verus.

Kani 0.68.0 compiles with its own `nightly-2026-08-21`. That nightly does not have
`str::trim_prefix` as a stable function, and Mago 1.61 uses it. So the script turns on
the feature `trim_prefix_suffix` for Kani builds only. Normal builds and CI do not use
the flag.

## Licence

MIT OR Apache-2.0, at your option.
