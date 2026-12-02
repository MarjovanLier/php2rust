//! A site's own Blade views, lowered to PHP functions that the converter converts as any
//! PHP (ADR 0018, decision 5): each view becomes `function <name>(Request $request, ..):
//! string` that writes its text and echoes in order, as Laravel 13's compiled view does.
//! The offsets of each expression copied from the view are kept, so a stop inside one
//! prints the view's own line and column.

/// The directives Laravel 13's `BladeCompiler` compiles, in lower case; any other `@word`
/// stays text, as it does in Blade.
const DIRECTIVES: [&str; 121] = [
    "append",
    "auth",
    "aware",
    "bool",
    "break",
    "can",
    "canany",
    "cannot",
    "case",
    "checked",
    "choice",
    "class",
    "component",
    "componentfirst",
    "context",
    "continue",
    "csrf",
    "dd",
    "default",
    "disabled",
    "dump",
    "each",
    "else",
    "elseauth",
    "elsecan",
    "elsecanany",
    "elsecannot",
    "elseguest",
    "elseif",
    "elsepush",
    "elsepushif",
    "empty",
    "endauth",
    "endcan",
    "endcanany",
    "endcannot",
    "endcomponent",
    "endcomponentfirst",
    "endcontext",
    "endempty",
    "endenv",
    "enderror",
    "endfor",
    "endforeach",
    "endforelse",
    "endfragment",
    "endguest",
    "endif",
    "endisset",
    "endlang",
    "endprepend",
    "endprependonce",
    "endproduction",
    "endpush",
    "endpushif",
    "endpushonce",
    "endsection",
    "endsession",
    "endslot",
    "endswitch",
    "endunless",
    "endwhile",
    "env",
    "error",
    "extends",
    "extendsfirst",
    "fonts",
    "for",
    "foreach",
    "forelse",
    "fragment",
    "guest",
    "hassection",
    "hasstack",
    "if",
    "include",
    "includefirst",
    "includeif",
    "includeisolated",
    "includeunless",
    "includewhen",
    "inject",
    "isset",
    "js",
    "json",
    "lang",
    "method",
    "once",
    "overwrite",
    "parent",
    "php",
    "endphp",
    "prepend",
    "prependonce",
    "production",
    "props",
    "push",
    "pushif",
    "pushonce",
    "readonly",
    "required",
    "section",
    "sectionmissing",
    "selected",
    "session",
    "show",
    "slot",
    "stack",
    "stop",
    "style",
    "switch",
    "unless",
    "unset",
    "use",
    "verbatim",
    "endverbatim",
    "vite",
    "vitereactrefresh",
    "while",
    "yield",
    "endonce",
];

pub const FORM: &str = "this Blade form is outside the forms the tool lowers (P2R-760)";

/// The functions a lowered view calls for the session, read for their types only (P2R-340):
/// inside the namespace `BladeViews` they take the place of Laravel's untyped helpers of
/// the same names (P2R-763).
pub const HELPERS: &str = "<?php

namespace BladeViews;

function csrf_token(): string {}

function old(string $key): ?string {}

function session(string $key): ?string {}

function config(string $key): ?string {}
/** @param array<string, mixed> $replace */
function __(string $key, array $replace = []): string {}

/** `->with($key, $value)` on a redirect to `$to`, which a controller's lowering writes (P2R-903). */
function flash_with(string $to, string $key, string $value): string {}

/**
 * `Validator::make($data, $rules)->fails()`, which a controller's lowering writes (P2R-908).
 *
 * @param array<array-key, mixed> $data
 * @param array<array-key, mixed> $rules
 */
function validator_fails(array $data, array $rules): bool {}

/**
 * A lowered mailable's message to `$to` (P2R-918).
 *
 * @param list<string> $replyTo
 */
function mail_send(string $to, string $subject, array $replyTo, string $html): void {}

/** `->withInput()` on a redirect to `$to` (P2R-907). */
function flash_input(string $to): string {}

/** One pair of `->withErrors([..])` on a redirect to `$to`; `$first` starts the bag (P2R-907). */
function flash_error(string $to, string $key, string $message, bool $first): string {}

/** The paginator that a site's pagination view reads (P2R-798). */
interface PageLinks
{
    public function hasPages(): bool;

    public function onFirstPage(): bool;

    public function hasMorePages(): bool;

    public function currentPage(): int;

    public function previousPageUrl(): ?string;

    public function nextPageUrl(): ?string;
}

function error_has(string $key): bool {}

function error_first(string $key): string {}

/** @param list<string>|string $entrypoints */
function vite(array|string $entrypoints): string {}
";

/// A view lowered to PHP: the function's text and, for each expression copied from the
/// view, its offset in the PHP text, its offset in the view and its length.
pub struct Lowered {
    pub php: String,
    pub map: Vec<(usize, usize, usize)>,
    /// Each `use` statement of the view's `@php` blocks, for the lowered file's head, with
    /// its offset in the view.
    pub uses: Vec<(String, usize)>,
}

/// A prop of `@props([..])`: its name and its default, a PHP literal copied from the view.
#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub name: String,
    pub default: Option<String>,
}

/// The function name a view of `name` (`components.layouts.site`) lowers to.
pub fn function_name(name: &str) -> String {
    let mut out = String::from("view_");
    for c in name.chars() {
        out.push(if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '_'
        });
    }
    out
}

/// The writer of one lowered view.
struct Writer<'s> {
    source: &'s str,
    php: String,
    map: Vec<(usize, usize, usize)>,
    /// The name of the variable the current text goes to: `$__out`, or a component's slot.
    target: Vec<String>,
    /// Each open component: its view name and its attributes by name.
    open: Vec<(String, Vec<(String, Arg)>)>,
    slots: usize,
    /// The variables the view only reads as `$name ?? ..` and never sets (P2R-764).
    unset: Vec<String>,
    /// Each `use` statement of an `@php` block, with its offset in the view.
    uses: Vec<(String, usize)>,
}

/// The variables of `source` that every use reads as `$<name> ??`, other than the view's
/// parameters and the lowering's own: nothing sets them, so PHP reads null (P2R-764).
fn unset_variables(source: &str, own: &[Prop], data: &[String]) -> Vec<String> {
    let mut seen: Vec<(String, bool)> = Vec::new();
    for (at, _) in source.match_indices('$') {
        let name: String = source[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if name.is_empty() {
            continue;
        }
        let after = at + 1 + name.len();
        let rest = source[after..].trim_start_matches([' ', '\t']);
        let coalesced = rest.starts_with("??") && !rest.starts_with("??=");
        match seen.iter_mut().find(|(other, _)| *other == name) {
            Some((_, only)) => *only &= coalesced,
            None => seen.push((name, coalesced)),
        }
    }
    seen.into_iter()
        .filter(|(name, only)| {
            *only
                && !name.starts_with("__")
                && !matches!(name.as_str(), "request" | "slot" | "this")
                && own.iter().all(|prop| prop.name != *name)
                && !data.contains(name)
        })
        .map(|(name, _)| name)
        .collect()
}

/// `text` with each `$<name> ??` of an unset variable blanked to spaces of its length, so
/// the `??` gives its right side, as PHP does, and every offset stays (P2R-764).
fn blanked(text: &str, unset: &[String]) -> String {
    let mut out = text.to_owned();
    for name in unset {
        let needle = format!("${name}");
        let mut from = 0;
        while let Some(found) = out[from..].find(&needle).map(|offset| from + offset) {
            let after = found + needle.len();
            let follows_word = out[after..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            let spaces = out[after..].len() - out[after..].trim_start_matches([' ', '\t']).len();
            let operator = after + spaces;
            if !follows_word && out[operator..].starts_with("??") {
                out.replace_range(found..operator + 2, &" ".repeat(operator + 2 - found));
            }
            from = after;
        }
    }
    out
}

impl Writer<'_> {
    /// The view's code from `start` to `end`, as the lowering copies it.
    fn copied(&self, start: usize, end: usize) -> String {
        blanked(&self.source[start..end], &self.unset)
    }
    fn out(&self) -> &str {
        self.target.last().map_or("$__out", String::as_str)
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let quoted = text.replace('\\', "\\\\").replace('\'', "\\'");
        let line = format!("    {} .= '{quoted}';\n", self.out());
        self.php.push_str(&line);
    }

    /// Writes `<prefix><expression from the view><suffix>;`, keeping the expression's map.
    fn expression(&mut self, prefix: &str, start: usize, end: usize, suffix: &str) {
        let line_start = format!("    {} .= {prefix}", self.out());
        self.php.push_str(&line_start);
        self.map.push((self.php.len(), start, end - start));
        let copied = self.copied(start, end);
        self.php.push_str(&copied);
        self.php.push_str(suffix);
        self.php.push_str(";\n");
    }

    /// Writes the statement `<prefix><code from the view><suffix>`, keeping the code's map.
    fn code(&mut self, prefix: &str, start: usize, end: usize, suffix: &str) {
        self.php.push_str("    ");
        self.php.push_str(prefix);
        self.map.push((self.php.len(), start, end - start));
        let copied = self.copied(start, end);
        self.php.push_str(&copied);
        self.php.push_str(suffix);
        self.php.push('\n');
    }

    /// Writes a statement of the lowering's own.
    fn line(&mut self, statement: &str) {
        self.php.push_str("    ");
        self.php.push_str(statement);
        self.php.push('\n');
    }
}

/// Lowers the directive `word` at `at`, with its argument between `arguments` (inside the
/// parentheses) when it has one; `forelse` holds the number of each open `@forelse`. The
/// error is `at` for a directive outside the lowering (P2R-760).
fn directive(
    writer: &mut Writer<'_>,
    at: usize,
    word: &str,
    arguments: Option<(usize, usize)>,
    blocks: &mut Vec<(&'static str, usize)>,
) -> Result<(), usize> {
    let (start, end) = arguments.unwrap_or((at, at));
    // Each block's directive opens its kind, and only its own end closes it.
    let opens = match word {
        "if" | "unless" | "isset" | "foreach" | "forelse" if arguments.is_some() => Some(word),
        "production" if arguments.is_none() => Some(word),
        "error" if arguments.is_some() => Some(word),
        _ => None,
    };
    let closes = match word {
        "endproduction" => Some(&["production"][..]),
        "enderror" => Some(&["error"][..]),
        "endif" => Some(&["if"][..]),
        "endunless" => Some(&["unless"][..]),
        "endisset" => Some(&["isset"][..]),
        "endforeach" => Some(&["foreach"][..]),
        "endforelse" => Some(&["forelse"][..]),
        "elseif" | "else" => Some(&["if", "unless", "isset"][..]),
        "empty" if arguments.is_none() => Some(&["forelse"][..]),
        _ => None,
    };
    if let Some(kinds) = closes
        && !blocks.last().is_some_and(|(kind, _)| kinds.contains(kind))
    {
        return Err(at);
    }
    let forelse = blocks
        .iter()
        .rev()
        .find(|(kind, _)| *kind == "forelse")
        .map(|(_, number)| *number);
    match (word, arguments.is_some()) {
        ("if", true) => writer.code("if (", start, end, ") {"),
        ("elseif", true) => writer.code("} elseif (", start, end, ") {"),
        ("else", false) => writer.line("} else {"),
        ("unless", true) => writer.code("if (! (", start, end, ")) {"),
        ("isset", true) => writer.code("if (isset(", start, end, ")) {"),
        ("foreach", true) => writer.code("foreach (", start, end, ") {"),
        ("forelse", true) => {
            writer.slots += 1;
            writer.line(&format!("$__empty{} = true;", writer.slots));
            writer.code("foreach (", start, end, ") {");
            writer.line(&format!("$__empty{} = false;", writer.slots));
        }
        ("empty", false) => {
            let number = forelse.ok_or(at)?;
            writer.line(&format!("}} if ($__empty{number}) {{"));
        }
        (
            "endif" | "endunless" | "endisset" | "endforeach" | "endforelse" | "endproduction",
            false,
        ) => {
            writer.line("}");
        }
        // `csrf_field()`, the session's token in a hidden input; `e()` changes no letter or
        // digit of the token.
        ("csrf", false) => {
            writer.text("<input type=\"hidden\" name=\"_token\" value=\"");
            let out = writer.out().to_owned();
            writer.line(&format!("{out} .= e(csrf_token());"));
            writer.text("\" autocomplete=\"off\">");
        }
        // `app()->environment('production')`, which is `isProduction()`.
        ("production", false) => writer.line("if (app()->isProduction()) {"),
        // The error bag's first message of the key, as `$message` (P2R-763).
        ("error", true) => {
            writer.code("if (error_has(", start, end, ")) {");
            writer.code("$message = error_first(", start, end, ");");
        }
        ("enderror", false) => writer.line("}"),
        // Laravel's tags for the build's entry points (P2R-765).
        ("vite", true) => writer.expression("vite(", start, end, ")"),
        _ => return Err(at),
    }
    if let Some(kind) = opens {
        let kind: &'static str = match kind {
            "if" => "if",
            "unless" => "unless",
            "isset" => "isset",
            "foreach" => "foreach",
            "production" => "production",
            "error" => "error",
            _ => "forelse",
        };
        blocks.push((kind, writer.slots));
    }
    if word.starts_with("end") {
        blocks.pop();
    }
    Ok(())
}

/// Lowers `@php .. @endphp` at `at`, copying the PHP between them as statements, and gives
/// the offset after `@endphp` and the newline its `?>` eats; `@php(<expression>)` is the
/// statement `<expression>;` (P2R-760).
fn php_block(writer: &mut Writer<'_>, at: usize) -> Result<usize, usize> {
    let source = writer.source;
    let name_end = at + "@php".len();
    if source[name_end..].starts_with('(') {
        let close = closing(source, name_end).ok_or(at)?;
        writer.code("(", name_end + 1, close - 1, ");");
        return Ok(eat_newline(source, close));
    }
    let end = find(source, name_end, "@endphp").ok_or(at)?;
    // A `use` statement at the block's start imports for the whole compiled view, which PHP
    // includes as a file, so it moves to the lowered file's head (P2R-760).
    let mut start = name_end;
    loop {
        let rest = &source[start..end];
        let skipped = rest.len() - rest.trim_start().len();
        let statement = &rest[skipped..];
        let is_use = statement.starts_with("use ") || statement.starts_with("use\t");
        let Some(close) = statement.find(';').filter(|_| is_use) else {
            break;
        };
        writer
            .uses
            .push((statement[..=close].to_owned(), start + skipped));
        start += skipped + close + 1;
    }
    writer.code("", start, end, "");
    Ok(eat_newline(source, end + "@endphp".len()))
}

/// The byte offset of `needle` in `source` from `at`.
fn find(source: &str, at: usize, needle: &str) -> Option<usize> {
    source[at..].find(needle).map(|found| at + found)
}

/// The offset just past the `)` that closes the `(` at `open`, skipping quoted strings.
fn closing(source: &str, open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let (mut depth, mut at, mut quote) = (0usize, open, None);
    while at < bytes.len() {
        let byte = bytes[at];
        match quote {
            Some(_) if byte == b'\\' => at += 1,
            Some(q) if byte == q => quote = None,
            Some(_) => {}
            None => match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'(' | b'[' => depth += 1,
                b')' | b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at + 1);
                    }
                }
                _ => {}
            },
        }
        at += 1;
    }
    None
}

/// The one newline after a PHP tag that PHP's `?>` eats.
fn eat_newline(source: &str, at: usize) -> usize {
    if source[at..].starts_with("\r\n") {
        at + 2
    } else if source[at..].starts_with('\n') {
        at + 1
    } else {
        at
    }
}

/// The props of a component view, from its `@props([..])` at the start; the error is the
/// offset of the first form the lowering does not read.
pub fn props(source: &str) -> Result<Vec<Prop>, usize> {
    let trimmed = source.trim_start();
    let at = source.len() - trimmed.len();
    if !trimmed.starts_with("@props(") {
        return Ok(Vec::new());
    }
    let open = at + "@props".len();
    let end = closing(source, open).ok_or(at)?;
    let inner = source[open + 1..end - 1].trim();
    let list = inner
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .ok_or(open)?;
    let mut found = Vec::new();
    for item in list
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let (name, default) = match item.split_once("=>") {
            Some((name, default)) => (name.trim(), Some(default.trim().to_owned())),
            None => (item, None),
        };
        let name = name
            .strip_prefix('\'')
            .and_then(|name| name.strip_suffix('\''))
            .filter(|name| name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            .ok_or(open)?;
        // A default is a single-quoted string without an escape or a quote, `[]`, `null`,
        // `true`, `false` or a decimal integer.
        if let Some(default) = &default {
            let quoted = default.len() >= 2
                && default.starts_with('\'')
                && default.ends_with('\'')
                && !default[1..default.len() - 1].contains(['\'', '\\']);
            let literal = matches!(default.as_str(), "[]" | "null" | "true" | "false")
                || (!default.is_empty() && default.bytes().all(|b| b.is_ascii_digit()));
            if !quoted && !literal {
                return Err(open);
            }
        }
        found.push(Prop {
            name: name.to_owned(),
            default,
        });
    }
    Ok(found)
}

/// Lowers the view `name` with its source; `components` gives each component's props by
/// view name. The error is the offset of the first form outside the lowering.
pub fn lower(
    name: &str,
    source: &str,
    own: &[Prop],
    data: &[String],
    components: &dyn Fn(&str) -> Option<Vec<Prop>>,
    typed: &dyn Fn(&str) -> Option<(String, String)>,
) -> Result<Lowered, usize> {
    let mut writer = Writer {
        source,
        php: String::new(),
        map: Vec::new(),
        target: Vec::new(),
        open: Vec::new(),
        slots: 0,
        unset: unset_variables(source, own, data),
        uses: Vec::new(),
    };
    let mut parameters = vec!["\\Illuminate\\Http\\Request $request".to_owned()];
    if name.starts_with("components.") {
        parameters.push("string $slot".to_owned());
    }
    // A prop's type is the one its calls give it (P2R-762), else a string default's.
    let mut docs = Vec::new();
    for prop in own {
        let default = prop
            .default
            .as_deref()
            .map(|default| format!(" = {default}"))
            .unwrap_or_default();
        let quoted = prop.default.as_deref().is_some_and(|d| d.starts_with('\''));
        match typed(&prop.name) {
            Some((hint, doc)) => {
                docs.push(format!(" * @param {doc} ${}\n", prop.name));
                parameters.push(format!("{hint} ${}{default}", prop.name));
            }
            None if quoted => parameters.push(format!("string ${}{default}", prop.name)),
            None => parameters.push(format!("${}{default}", prop.name)),
        }
    }
    // A page's data, which its controller passes by name (P2R-782).
    for key in data {
        match typed(key) {
            Some((hint, doc)) => {
                docs.push(format!(" * @param {doc} ${key}\n"));
                parameters.push(format!("{hint} ${key}"));
            }
            None => parameters.push(format!("${key}")),
        }
    }
    let mut at = 0;
    // `@props` is a statement whose `?>` eats the newline after it.
    if !own.is_empty() || source.trim_start().starts_with("@props(") {
        let open = source.find("@props(").ok_or(0usize)? + "@props".len();
        at = eat_newline(source, closing(source, open).ok_or(open)?);
    }
    let mut text_start = at;
    let mut blocks = Vec::new();
    while at < source.len() {
        let rest = &source[at..];
        if rest.starts_with("{{--") {
            writer.text(&source[text_start..at]);
            let end = find(source, at, "--}}").ok_or(at)? + 4;
            at = end;
            text_start = at;
        } else if rest.starts_with("{{") || rest.starts_with("{!!") {
            writer.text(&source[text_start..at]);
            let raw = rest.starts_with("{!!");
            let (open, close) = if raw { (3, "!!}") } else { (2, "}}") };
            let end = find(source, at + open, close).ok_or(at)?;
            let inner_start = at + open;
            let trimmed = source[inner_start..end].trim();
            let start = inner_start + source[inner_start..end].find(trimmed).unwrap_or(0);
            let finish = start + trimmed.len();
            // `$slot` is HTML, which `e()` writes as it is.
            if raw || trimmed == "$slot" {
                writer.expression("(", start, finish, ")");
            } else {
                writer.expression("e(", start, finish, ")");
            }
            at = end + close.len();
            text_start = at;
        } else if let Some(after) = rest.strip_prefix('@') {
            // Blade reads `@` as a directive only after a character that is not a word's
            // (`\B@`), and `@@<word>` as the text `@<word>`.
            let word_byte = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let boundary = source[..at]
                .chars()
                .next_back()
                .is_none_or(|c| !word_byte(c));
            let escaped = after.starts_with('@');
            let word: String = after
                .trim_start_matches('@')
                .chars()
                .take_while(|&c| word_byte(c))
                .collect();
            let lower_word = word.to_ascii_lowercase();
            if !boundary || word.is_empty() {
                at += 1;
            } else if escaped {
                writer.text(&source[text_start..at]);
                at += 1;
                text_start = at;
                at += 1 + word.len();
            } else if lower_word == "php" {
                writer.text(&source[text_start..at]);
                at = php_block(&mut writer, at)?;
                text_start = at;
            } else if DIRECTIVES.contains(&lower_word.as_str()) {
                writer.text(&source[text_start..at]);
                let name_end = at + 1 + word.len();
                let spaces = source[name_end..]
                    .bytes()
                    .take_while(|b| matches!(b, b' ' | b'\t'))
                    .count();
                let open = name_end + spaces;
                let arguments = if source[open..].starts_with('(') {
                    let close = closing(source, open).ok_or(at)?;
                    Some((open + 1, close - 1))
                } else {
                    None
                };
                directive(&mut writer, at, &lower_word, arguments, &mut blocks)?;
                // The compiled `?>` eats the newline after it; without an argument, Blade
                // keeps the spaces after the name, which then stand before that newline.
                at = match arguments {
                    Some((_, close)) => eat_newline(source, close + 1),
                    None if spaces == 0 => eat_newline(source, name_end),
                    None => name_end,
                };
                text_start = at;
            } else {
                at += 1 + word.len();
            }
        } else if rest.starts_with("<x-") || rest.starts_with("</x-") {
            writer.text(&source[text_start..at]);
            at = tag(&mut writer, at, components)?;
            text_start = at;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    writer.text(&source[text_start..]);
    // A block or a component left open is a view PHP cannot parse.
    if let Some(&(_, _)) = blocks.last() {
        return Err(source.len());
    }
    if !writer.open.is_empty() {
        return Err(source.len());
    }
    let body = std::mem::take(&mut writer.php);
    let docblock = if docs.is_empty() {
        String::new()
    } else {
        format!("/**\n{} */\n", docs.concat())
    };
    let header = format!(
        "{docblock}function {}({}): string\n{{\n    $__out = '';\n",
        function_name(name),
        parameters.join(", ")
    );
    let shift = header.len();
    // Laravel's `PhpEngine` returns a view's output without its leading whitespace, with
    // `ltrim()`, which 8.6 also gives a form feed (P2R-60).
    let php = format!("{header}{body}    return ltrim($__out, \" \\n\\r\\t\\v\\0\");\n}}\n");
    let map = writer
        .map
        .into_iter()
        .map(|(lowered, view, length)| (lowered + shift, view, length))
        .collect();
    Ok(Lowered {
        php,
        map,
        uses: writer.uses,
    })
}

/// The value of a component tag's attribute: `name="text"`, or `:name="<PHP>"` by its
/// offsets in the view.
#[derive(Clone, Debug, PartialEq)]
enum Arg {
    Text(String),
    Code(usize, usize),
}

/// A component tag: the offset of its `>`, whether it closes a component (and which),
/// its component's name, its attributes and whether it closes itself.
struct Tag {
    end: usize,
    closes: Option<String>,
    name: String,
    attributes: Vec<(String, Arg)>,
    closes_itself: bool,
}

/// Reads the component tag at `at`: `<x-name ..>`, `<x-name .. />` or `</x-name>`.
fn parse_tag(source: &str, at: usize) -> Result<Tag, usize> {
    // The `>` that ends the tag, outside the quotes of an attribute.
    let mut quoted = false;
    let end = source[at..]
        .char_indices()
        .find(|&(_, c)| {
            if c == '"' {
                quoted = !quoted;
            }
            c == '>' && !quoted
        })
        .map(|(offset, _)| at + offset)
        .ok_or(at)?;
    let inner = &source[at + 1..end];
    if let Some(closed) = inner.strip_prefix("/x-") {
        return Ok(Tag {
            end,
            closes: Some(closed.trim().to_owned()),
            name: String::new(),
            attributes: Vec::new(),
            closes_itself: false,
        });
    }
    let closes_itself = inner.ends_with('/');
    let stop = if closes_itself { end - 1 } else { end };
    let body_start = at + "<x-".len();
    let name_end = source[body_start..stop]
        .find(char::is_whitespace)
        .map_or(stop, |offset| body_start + offset);
    let name = &source[body_start..name_end];
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._".contains(&b))
    {
        return Err(at);
    }
    // Attributes: `name="text"` without `{{`, or `:name="<PHP>"`.
    let mut attributes = Vec::new();
    let mut position = name_end;
    loop {
        position += source[position..stop]
            .bytes()
            .take_while(u8::is_ascii_whitespace)
            .count();
        if position >= stop {
            break;
        }
        let eq = find(source, position, "=\"")
            .filter(|eq| *eq < stop)
            .ok_or(at)?;
        let key = source[position..eq].trim();
        let value_start = eq + 2;
        let value_end = find(source, value_start, "\"").ok_or(at)?;
        let value = &source[value_start..value_end];
        let (key, arg) = match key.strip_prefix(':') {
            Some(key) if !value.trim().is_empty() => (key, Arg::Code(value_start, value_end)),
            Some(_) => return Err(at),
            None if !value.contains(['\\', '\'', '{', '@']) => (key, Arg::Text(value.to_owned())),
            None => return Err(at),
        };
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(at);
        }
        attributes.push((key.to_owned(), arg));
        position = value_end + 1;
    }
    Ok(Tag {
        end,
        closes: None,
        name: name.to_owned(),
        attributes,
        closes_itself,
    })
}

/// Lowers the component tag at `at`, and gives the offset after it and the newline its
/// `?>` eats.
fn tag(
    writer: &mut Writer<'_>,
    at: usize,
    components: &dyn Fn(&str) -> Option<Vec<Prop>>,
) -> Result<usize, usize> {
    let source = writer.source;
    let tag = parse_tag(source, at)?;
    if let Some(closed) = tag.closes {
        let (name, attributes) = writer.open.pop().ok_or(at)?;
        if closed != name {
            return Err(at);
        }
        let slot = writer.target.pop().ok_or(at)?;
        // Laravel's compiler puts a space before the closing tag, inside the slot.
        writer.php.push_str(&format!("    {slot} .= ' ';\n"));
        // Laravel trims a slot with `trim()`; 8.6 also trims a form feed (P2R-60).
        let trimmed = format!("trim({slot}, \" \\n\\r\\t\\v\\0\")");
        call(writer, &name, &attributes, &trimmed, components, at)?;
        return Ok(eat_newline(source, tag.end + 1));
    }
    if tag.closes_itself {
        call(writer, &tag.name, &tag.attributes, "''", components, at)?;
    } else {
        writer.slots += 1;
        let slot = format!("$__slot{}", writer.slots);
        writer.php.push_str(&format!("    {slot} = '';\n"));
        writer.target.push(slot);
        writer.open.push((tag.name, tag.attributes));
    }
    Ok(eat_newline(source, tag.end + 1))
}

/// Writes the call of the component `name` with its slot and its attributes, each given to
/// the prop of its name. Laravel puts an attribute that is no prop in `$attributes` and
/// unsets its variable, so the call leaves it out; a component that reads `$attributes`
/// stops in the converter (P2R-762).
fn call(
    writer: &mut Writer<'_>,
    name: &str,
    attributes: &[(String, Arg)],
    slot: &str,
    components: &dyn Fn(&str) -> Option<Vec<Prop>>,
    at: usize,
) -> Result<(), usize> {
    let view = format!("components.{name}");
    let props = components(&view).ok_or(at)?;
    let out = writer.out().to_owned();
    writer.php.push_str(&format!(
        "    {out} .= {}($request, {slot}",
        function_name(&view)
    ));
    for prop in &props {
        match attributes.iter().find(|(key, _)| *key == prop.name) {
            Some((key, Arg::Text(text))) => writer.php.push_str(&format!(", {key}: '{text}'")),
            Some((key, Arg::Code(start, end))) => {
                let (start, end) = (*start, *end);
                writer.php.push_str(&format!(", {key}: "));
                writer.map.push((writer.php.len(), start, end - start));
                let copied = writer.copied(start, end);
                writer.php.push_str(&copied);
            }
            None if prop.default.is_some() => {}
            None => return Err(at),
        }
    }
    writer.php.push_str(");\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_in_a_layout_lowers_to_two_functions() {
        let layout = "@props(['title' => 'Example'])\n<title>{{ $title }}</title>\n{{-- note --}}\n<main>\n    {{ $slot }}\n</main>\n";
        let props_of_layout = props(layout).expect("props");
        assert_eq!(
            props_of_layout,
            vec![Prop {
                name: "title".to_owned(),
                default: Some("'Example'".to_owned())
            }]
        );
        let lowered = lower(
            "components.layouts.site",
            layout,
            &props_of_layout,
            &[],
            &|_| None,
            &|_| None,
        )
        .expect("lowered");
        assert!(lowered.php.starts_with("function view_components_layouts_site(\\Illuminate\\Http\\Request $request, string $slot, string $title = 'Example'): string\n"), "{}", lowered.php);
        assert!(
            lowered.php.contains("    $__out .= e($title);\n"),
            "{}",
            lowered.php
        );
        assert!(
            lowered.php.contains("    $__out .= ($slot);\n"),
            "{}",
            lowered.php
        );
        let (php, view, length) = lowered.map[0];
        assert_eq!(
            &lowered.php[php..php + length],
            &layout[view..view + length]
        );
        let page = "<x-layouts.site title=\"About <us>\">\n    <h1>{{ route('home') }}</h1>\n</x-layouts.site>\n";
        let lowered = lower(
            "pages.about",
            page,
            &[],
            &[],
            &|name| (name == "components.layouts.site").then(|| props_of_layout.clone()),
            &|_| None,
        )
        .expect("lowered");
        assert!(lowered.php.contains("view_components_layouts_site($request, trim($__slot1, \" \\n\\r\\t\\v\\0\"), title: 'About <us>')"), "{}", lowered.php);
    }

    #[test]
    fn a_known_directive_stops_and_an_unknown_word_is_text() {
        assert_eq!(
            lower("pages.a", "a @media b", &[], &[], &|_| None, &|_| None)
                .map(|l| l.php.contains("a @media b")),
            Ok(true)
        );
        assert_eq!(
            lower("pages.a", "a\n@switch(true)", &[], &[], &|_| None, &|_| {
                None
            })
            .err(),
            Some(2)
        );
        assert_eq!(
            lower("pages.a", "a\n@if(true)", &[], &[], &|_| None, &|_| None).err(),
            Some(11)
        );
        assert_eq!(
            lower("pages.a", "a\n@endif", &[], &[], &|_| None, &|_| None).err(),
            Some(2)
        );
        assert_eq!(
            lower("pages.a", "a@if b @@if(x) @@", &[], &[], &|_| None, &|_| {
                None
            })
            .map(|l| l.php.contains("'a@if b '") && l.php.contains("'@if(x) @@'")),
            Ok(true)
        );
    }

    #[test]
    fn blocks_and_php_lower_to_statements() {
        let view = "@php $n = 2; @endphp\n@if ($n > 1)\nmany\n@elseif($n === 1)\none\n@else\nnone\n@endif\n@forelse([1, 2] as $i)\n{{ $i }}\n@empty\nnothing\n@endforelse\n";
        let lowered = lower("pages.a", view, &[], &[], &|_| None, &|_| None).expect("lowered");
        for line in [
            "     $n = 2; \n",
            "    if ($n > 1) {\n",
            "    } elseif ($n === 1) {\n",
            "    } else {\n",
            "    $__empty1 = true;\n",
            "    foreach ([1, 2] as $i) {\n",
            "    } if ($__empty1) {\n",
        ] {
            assert!(lowered.php.contains(line), "{line:?} in {}", lowered.php);
        }
        assert!(
            lowered.php.contains("$__out .= 'many\n';"),
            "{}",
            lowered.php
        );
    }

    #[test]
    fn a_use_statement_of_a_php_block_moves_to_the_file_head() {
        let view = "@php\n    use App\\Models\\Page;\n    $a = 'x';\n@endphp\n{{ $a }}\n";
        let lowered = lower("pages.a", view, &[], &[], &|_| None, &|_| None).expect("lowered");
        let at = view.find("use ").expect("use");
        assert_eq!(lowered.uses, [("use App\\Models\\Page;".to_owned(), at)]);
        assert!(!lowered.php.contains("use App"), "{}", lowered.php);
        assert!(lowered.php.contains("$a = 'x';"), "{}", lowered.php);
    }

    #[test]
    fn an_unset_variable_read_with_coalesce_is_blanked_in_place() {
        let view = "{{ $label ?? 'Note' }} {{ $seen ?? 'x' }} {{ $seen }} {{ $note ?? 'y' }}";
        let own = [Prop {
            name: "note".to_owned(),
            default: None,
        }];
        assert_eq!(unset_variables(view, &own, &[]), vec!["label".to_owned()]);
        // A page's data key is set by its controller (P2R-782).
        assert!(unset_variables(view, &own, &["label".to_owned()]).is_empty());
        assert_eq!(
            blanked("$label ?? 'Note' . $labels", &["label".to_owned()]),
            "          'Note' . $labels"
        );
    }

    #[test]
    fn session_directives_and_code_attributes_lower() {
        let component = [Prop {
            name: "note".to_owned(),
            default: None,
        }];
        let view = "<x-note :note=\"strtoupper($a)\" label=\"x\" />@csrf\n@error('name')\n{{ $message }}\n@enderror\n@production\nlive\n@endproduction\n";
        let lowered = lower(
            "pages.a",
            view,
            &[],
            &[],
            &|name| (name == "components.note").then(|| component.to_vec()),
            &|_| None,
        )
        .expect("lowered");
        for line in [
            "view_components_note($request, '', note: strtoupper($a));\n",
            "    $__out .= e(csrf_token());\n",
            "    if (error_has('name')) {\n",
            "    $message = error_first('name');\n",
            "    if (app()->isProduction()) {\n",
        ] {
            assert!(lowered.php.contains(line), "{line:?} in {}", lowered.php);
        }
        // The attribute that is no prop does not reach the call.
        assert!(!lowered.php.contains("label"), "{}", lowered.php);
        let (php, at, length) = lowered.map[0];
        assert_eq!(&lowered.php[php..php + length], &view[at..at + length]);
    }
}
