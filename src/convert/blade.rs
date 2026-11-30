//! Laravel's own Blade views, compiled by the tool into Rust that writes the bytes Blade 13
//! writes for them (P2R-727). A view is read as Blade reads it: its echoes, its directives
//! and the text between them. The text keeps the line break after an echo and loses the one
//! after any other directive, as the compiled PHP's `?>` eats it, and each view's whole
//! output loses its leading whitespace, as Laravel's `PhpEngine` trims it.

use std::borrow::Cow;

use mago_database::file::File;

use crate::printer;
use crate::problem::{self, Origin, Problem};

/// The message of a view outside the compiled forms (P2R-727).
const OUTSIDE: &str = "this Blade view is outside the forms the tool compiles (P2R-727)";

/// Blade's own directives. A name of this list outside the compiled ones stops; any other
/// `@name` is text, as a CSS at-rule such as `@media` is for Blade.
const DIRECTIVES: &[&str] = &[
    "append",
    "auth",
    "aware",
    "break",
    "can",
    "canany",
    "cannot",
    "case",
    "checked",
    "choice",
    "class",
    "component",
    "componentFirst",
    "context",
    "continue",
    "csrf",
    "default",
    "disabled",
    "dd",
    "dump",
    "each",
    "else",
    "elseauth",
    "elsecan",
    "elsecanany",
    "elsecannot",
    "elseguest",
    "elseif",
    "empty",
    "endauth",
    "endcan",
    "endcanany",
    "endcannot",
    "endcomponent",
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
    "endonce",
    "endphp",
    "endprepend",
    "endproduction",
    "endpush",
    "endsection",
    "endsession",
    "endslot",
    "endswitch",
    "endunless",
    "endverbatim",
    "endwhile",
    "env",
    "error",
    "extends",
    "extendsFirst",
    "for",
    "foreach",
    "forelse",
    "fragment",
    "guest",
    "hasSection",
    "if",
    "include",
    "includeFirst",
    "includeIf",
    "includeIsolated",
    "includeUnless",
    "includeWhen",
    "inject",
    "isset",
    "js",
    "json",
    "lang",
    "livewire",
    "method",
    "once",
    "overwrite",
    "parent",
    "php",
    "prepend",
    "prependOnce",
    "production",
    "props",
    "push",
    "pushIf",
    "pushOnce",
    "readonly",
    "required",
    "section",
    "sectionMissing",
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
    "vite",
    "viteReactRefresh",
    "while",
    "yield",
];

/// A value that a view's expression gives, as PHP gives it to `e()` or a section.
#[derive(Clone, Debug, PartialEq)]
enum Expr {
    /// A string known when the tool runs: a literal, or `__('<text>')`, which gives the text
    /// because a site app has no `lang/` directory.
    Text(String),
    /// `config('app.name', 'Laravel')`.
    AppName,
    /// `round((microtime(true) - LARAVEL_START) * 1000)`, the whole milliseconds since the
    /// request arrived.
    Elapsed,
}

/// A part of a view, in its order.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Text(String),
    Echo(Expr),
    Yield(String),
    Section(String, Expr),
    Extends(String),
    /// `@if (defined('LARAVEL_START'))` to `@endif`, which `public/index.php` always makes
    /// true (P2R-703), so its body is written.
    Defined(Vec<Node>),
}

/// A view to compile: the name Laravel gives it, the path its problems print and its bytes.
pub struct Source {
    pub name: String,
    pub shown: String,
    pub bytes: Option<Vec<u8>>,
}

/// The module `php2rust::views` for `sources`, with `wanted` naming the views it exposes:
/// `error_page` for each `errors::<status>` and `health_up` for `health-up`; or the problem
/// lines of each view outside the forms.
pub fn module(sources: &[Source], template: &Source, css: &Source) -> Result<String, String> {
    let mut problems = String::new();
    let mut compiled = Vec::new();
    for source in sources {
        match parse(source) {
            Ok(nodes) => compiled.push((source.name.as_str(), nodes)),
            Err(line) => problems.push_str(&line),
        }
    }
    let page = symfony_page(template, css);
    if let Err(line) = &page {
        problems.push_str(line);
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let page = page.unwrap_or_default();
    let mut functions = String::new();
    let mut statuses = Vec::new();
    for (name, nodes) in &compiled {
        functions.push_str(&function(name, nodes));
        if let Some(status) = name.strip_prefix("errors::")
            && status.bytes().all(|byte| byte.is_ascii_digit())
        {
            statuses.push(status.to_owned());
        }
    }
    let arms: String = statuses
        .iter()
        .map(|status| {
            format!(
                "        {status} => Some(view_{}(&Data::default(), &mut Vec::new())),\n",
                ident(&format!("errors::{status}"))
            )
        })
        .collect();
    let health = if compiled.iter().any(|(name, _)| *name == "health-up") {
        "\n/// The page of the health route for the app's name and the whole milliseconds since the\n/// request arrived (P2R-726).\npub fn health_up(app_name: &str, elapsed_ms: u128) -> String {\n    let data = Data {\n        app_name: app_name.to_owned(),\n        elapsed_ms,\n    };\n    view_health_up(&data, &mut Vec::new())\n}\n"
    } else {
        ""
    };
    Ok(format!(
        "//! Laravel's own views, compiled by php2rust from the app's vendor/laravel/framework\n//! as Blade 13 compiles them (P2R-727).\n\n/// What a view reads beside its sections.\n#[derive(Default)]\npub struct Data {{\n    pub app_name: String,\n    pub elapsed_ms: u128,\n}}\n\n/// The sections a view defines, by name, in their order.\ntype Sections = Vec<(&'static str, String)>;\n\n/// The page of Laravel's view `errors::<status>`, when it has one (P2R-724).\npub fn error_page(status: u16) -> Option<String> {{\n    match status {{\n{arms}        _ => None,\n    }}\n}}\n{health}\n/// `$value` as `e()` writes it: `htmlspecialchars` with `ENT_QUOTES`.\nfn e(value: &str) -> String {{\n    let mut out = String::with_capacity(value.len());\n    for c in value.chars() {{\n        match c {{\n            '&' => out.push_str(\"&amp;\"),\n            '<' => out.push_str(\"&lt;\"),\n            '>' => out.push_str(\"&gt;\"),\n            '\"' => out.push_str(\"&quot;\"),\n            '\\'' => out.push_str(\"&#039;\"),\n            c => out.push(c),\n        }}\n    }}\n    out\n}}\n\n/// A view's output without its leading whitespace, as Laravel's `PhpEngine` returns it.\nfn ltrim(text: String) -> String {{\n    text.trim_start_matches([' ', '\\t', '\\n', '\\r', '\\0', '\\x0b']).to_owned()\n}}\n\n/// The content of a section, or nothing, as `yieldContent` gives it.\nfn section<'s>(sections: &'s Sections, name: &str) -> &'s str {{\n    sections\n        .iter()\n        .find(|(key, _)| *key == name)\n        .map_or(\"\", |(_, value)| value.as_str())\n}}\n\n/// Defines a section, which keeps a first definition, as a child view's comes first.\nfn define(sections: &mut Sections, name: &'static str, value: String) {{\n    if !sections.iter().any(|(key, _)| *key == name) {{\n        sections.push((name, value));\n    }}\n}}\n{page}{functions}"
    ))
}

/// The function `symfony_page` that writes Symfony's error page without debug for a status
/// and its reason phrase, from the template and its CSS; or the problem line of a template
/// outside its form (P2R-724, P2R-727).
fn symfony_page(template: &Source, css: &Source) -> Result<String, String> {
    let text = |source: &Source| {
        source
            .bytes
            .as_ref()
            .and_then(|bytes| String::from_utf8(bytes.clone()).ok())
            .ok_or_else(|| refused(source, 0))
    };
    let page = text(template)?;
    // `include` returns the file's output trimmed, the page's as the CSS's; no placeholder
    // stands at either end, so trimming the template trims the output.
    let trim = |text: &str| {
        text.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
            .to_owned()
    };
    let style = trim(&text(css)?);
    let lead = page.len()
        - page
            .trim_start_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
            .len();
    let trimmed = trim(&page);
    let mut body = String::new();
    let mut rest = trimmed.as_str();
    while let Some(open) = rest.find("<?") {
        body.push_str(&format!(
            "    out.push_str({});\n",
            printer::quote(&rest[..open])
        ));
        let tag = &rest[open..];
        let value = [
            ("<?= $this->charset; ?>", printer::quote("UTF-8")),
            ("<?= $statusText; ?>", "text".to_owned()),
            ("<?= $statusCode; ?>", "&status.to_string()".to_owned()),
            (
                "<?= $this->include('assets/css/error.css'); ?>",
                printer::quote(&style),
            ),
        ]
        .into_iter()
        .find(|(form, _)| tag.starts_with(form));
        let Some((form, value)) = value else {
            return Err(refused(template, lead + trimmed.len() - rest.len() + open));
        };
        body.push_str(&format!("    out.push_str({value});\n"));
        rest = &tag[form.len()..];
    }
    body.push_str(&format!("    out.push_str({});\n", printer::quote(rest)));
    Ok(format!(
        "\n/// The page that Symfony's `HtmlErrorRenderer` writes without debug for `status` and its\n/// reason phrase `text` (P2R-724).\npub fn symfony_page(status: u16, text: &str) -> String {{\n    let mut out = String::new();\n{body}    out\n}}\n"
    ))
}

/// The problem line of `source` at the byte `at` (P2R-727).
fn refused(source: &Source, at: usize) -> String {
    let bytes = source.bytes.clone().unwrap_or_default();
    let file = File::ephemeral(
        Cow::Owned(source.shown.clone().into_bytes()),
        Cow::Owned(bytes),
    );
    let at = u32::try_from(at).unwrap_or(u32::MAX).min(file.size);
    let problem = Problem {
        file: file.id,
        start: at,
        end: at,
        origin: Origin::Tool,
        message: OUTSIDE.to_owned(),
    };
    problem::render_files(&[(source.shown.as_str(), &file)], vec![problem])
}

/// The Rust name of a view's function: `errors::404` gives `errors_404`.
fn ident(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .replace("__", "_")
}

/// The function of the view `name` with the parts `nodes`.
fn function(name: &str, nodes: &[Node]) -> String {
    let mut written = Written::default();
    statements(nodes, &mut written);
    let Written {
        body,
        footer,
        data,
        sections,
    } = written;
    // rustc warns of a parameter that the view does not read (P2R-50).
    let data = if data { "data" } else { "_data" };
    let sections = if sections { "sections" } else { "_sections" };
    format!(
        "\n/// The view `{name}`.\nfn view_{}({data}: &Data, {sections}: &mut Sections) -> String {{\n    let mut out = String::new();\n{body}{footer}    ltrim(out)\n}}\n",
        ident(name)
    )
}

/// The statements of a view's function, and whether they read its data and its sections.
#[derive(Default)]
struct Written {
    body: String,
    /// The call of an extended view, which Blade adds at the end of the compiled view.
    footer: String,
    data: bool,
    sections: bool,
}

/// The value of `value` as Rust, which reads the view's data when it says so.
fn value(value: &Expr, written: &mut Written) -> String {
    match value {
        Expr::Text(text) => format!("{}.to_owned()", printer::quote(&escaped(text))),
        Expr::AppName => {
            written.data = true;
            "e(&data.app_name)".to_owned()
        }
        Expr::Elapsed => {
            written.data = true;
            // PHP writes the float of `round()` without a fraction.
            "data.elapsed_ms.to_string()".to_owned()
        }
    }
}

/// The statements that write `nodes`.
fn statements(nodes: &[Node], written: &mut Written) {
    for node in nodes {
        match node {
            Node::Text(text) => {
                let line = format!("    out.push_str({});\n", printer::quote(text));
                written.body.push_str(&line);
            }
            Node::Echo(Expr::Text(text)) => {
                let line = format!("    out.push_str({});\n", printer::quote(&escaped(text)));
                written.body.push_str(&line);
            }
            Node::Echo(expr) => {
                let line = format!("    out.push_str(&{});\n", value(expr, written));
                written.body.push_str(&line);
            }
            Node::Yield(name) => {
                written.sections = true;
                let line = format!(
                    "    out.push_str(section(sections, {}));\n",
                    printer::quote(name)
                );
                written.body.push_str(&line);
            }
            Node::Section(name, expr) => {
                written.sections = true;
                let line = format!(
                    "    define(sections, {}, {});\n",
                    printer::quote(name),
                    value(expr, written)
                );
                written.body.push_str(&line);
            }
            Node::Extends(view) => {
                written.data = true;
                written.sections = true;
                let line = format!("    out.push_str(&view_{}(data, sections));\n", ident(view));
                written.footer.push_str(&line);
            }
            Node::Defined(inner) => statements(inner, written),
        }
    }
}

/// `text` as `e()` escapes it.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}

/// The parts of a view, or its problem line.
fn parse(source: &Source) -> Result<Vec<Node>, String> {
    let refuse = |at: usize| refused(source, at);
    let Some(text) = source
        .bytes
        .as_ref()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    else {
        return Err(refuse(0));
    };
    let mut stack: Vec<Vec<Node>> = vec![Vec::new()];
    // Whether the text that follows loses one line break, after a directive's `?>`.
    let mut eats = false;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let next_echo = rest.find("{{");
        let next_directive = directive_start(text, at);
        let next = match (next_echo, next_directive) {
            (Some(echo), Some(directive)) => echo.min(directive - at),
            (Some(echo), None) => echo,
            (None, Some(directive)) => directive - at,
            (None, None) => rest.len(),
        };
        if next > 0 {
            let mut chunk = &rest[..next];
            if eats {
                chunk = chunk
                    .strip_prefix("\r\n")
                    .or_else(|| chunk.strip_prefix('\n'))
                    .unwrap_or(chunk);
            }
            if !chunk.is_empty() {
                push_text(&mut stack, chunk);
            }
            eats = false;
            at += next;
            continue;
        }
        if rest.starts_with("{{") {
            // `{!!`, `{{{` and `{{--` are other kinds of echo, which stop.
            if rest.starts_with("{{{") || rest.starts_with("{{--") {
                return Err(refuse(at));
            }
            let Some(end) = rest.find("}}") else {
                return Err(refuse(at));
            };
            let expr = expression(rest[2..end].trim()).ok_or_else(|| refuse(at))?;
            innermost(&mut stack).push(Node::Echo(expr));
            eats = false;
            at += end + 2;
            continue;
        }
        // A directive: `@name`, the spaces and tabs after it, and its arguments; `@@name`
        // is Blade's escape, which writes `@name`.
        let escaped_at = usize::from(rest.starts_with("@@"));
        let name_end = rest[1 + escaped_at..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(rest.len(), |end| end + 1 + escaped_at);
        let name = &rest[1 + escaped_at..name_end];
        let spaced = rest[name_end..]
            .find(|c: char| c != ' ' && c != '\t')
            .map_or(rest.len(), |end| end + name_end);
        let (arguments, end) = if rest[spaced..].starts_with('(') {
            let close = balanced(&rest[spaced..]).ok_or_else(|| refuse(at))?;
            (Some(&rest[spaced + 1..spaced + close]), spaced + close + 1)
        } else {
            // Blade keeps the spaces after a directive without arguments.
            (None, name_end)
        };
        if escaped_at == 1 {
            // Blade writes `@name` with its arguments, or with the spaces after it.
            let written = match arguments {
                Some(arguments) => format!("@{name}({arguments})"),
                None => rest[1..end].to_owned(),
            };
            push_text(&mut stack, &written);
            eats = false;
            at += end;
            continue;
        }
        let nodes = innermost(&mut stack);
        match (name, arguments) {
            ("yield", Some(arguments)) => {
                nodes.push(Node::Yield(quoted(arguments).ok_or_else(|| refuse(at))?))
            }
            ("extends", Some(arguments)) => {
                nodes.push(Node::Extends(quoted(arguments).ok_or_else(|| refuse(at))?))
            }
            ("section", Some(arguments)) => {
                let (name, value) = arguments.split_once(',').ok_or_else(|| refuse(at))?;
                let name = quoted(name).ok_or_else(|| refuse(at))?;
                let value = expression(value.trim()).ok_or_else(|| refuse(at))?;
                nodes.push(Node::Section(name, value));
            }
            ("if", Some(condition)) if condition.trim() == "defined('LARAVEL_START')" => {
                stack.push(Vec::new());
            }
            ("endif", None) if stack.len() > 1 => {
                let inner = stack.pop().expect("an open @if");
                innermost(&mut stack).push(Node::Defined(inner));
            }
            _ if DIRECTIVES.contains(&name) => return Err(refuse(at)),
            _ => {
                // Not a directive of Blade, so the text stays as it is.
                push_text(&mut stack, &rest[..end]);
                eats = false;
                at += end;
                continue;
            }
        }
        eats = true;
        at += end;
    }
    if stack.len() > 1 {
        return Err(refuse(text.len()));
    }
    Ok(stack.pop().unwrap_or_default())
}

/// The list of the innermost open `@if`, or of the view; the view's own list never leaves.
fn innermost(stack: &mut [Vec<Node>]) -> &mut Vec<Node> {
    stack
        .last_mut()
        .expect("the view's own list stays on the stack")
}

/// Adds `text` to the innermost list, joined to text just before it.
fn push_text(stack: &mut [Vec<Node>], text: &str) {
    let nodes = innermost(stack);
    match nodes.last_mut() {
        Some(Node::Text(before)) => before.push_str(text),
        _ => nodes.push(Node::Text(text.to_owned())),
    }
}

/// The offset of the next `@` that starts a directive for Blade: one not after a letter,
/// digit or `_` (Blade's `\B@`), followed by a letter or `_`; `@@` is not converted.
fn directive_start(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let word = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|next| next.is_ascii_alphabetic() || *next == b'_')
    };
    (from..bytes.len()).find(|&at| {
        bytes[at] == b'@'
            && (at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_'))
            && (word(at + 1) || (bytes.get(at + 1) == Some(&b'@') && word(at + 2)))
    })
}

/// The offset of the `)` that closes the `(` at the start of `text`, skipping quoted text.
fn balanced(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// The text of a single-quoted string without `\` or `'` inside.
fn quoted(text: &str) -> Option<String> {
    let inner = text.trim().strip_prefix('\'')?.strip_suffix('\'')?;
    (!inner.contains(['\\', '\''])).then(|| inner.to_owned())
}

/// One of the expression forms of P2R-727.
fn expression(text: &str) -> Option<Expr> {
    if let Some(literal) = quoted(text) {
        return Some(Expr::Text(literal));
    }
    if let Some(inner) = text
        .strip_prefix("__(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return quoted(inner).map(Expr::Text);
    }
    match text {
        "config('app.name', 'Laravel')" => Some(Expr::AppName),
        "round((microtime(true) - LARAVEL_START) * 1000)" => Some(Expr::Elapsed),
        // The health route renders with `$exception` null (P2R-726).
        _ => {
            let choice = text.strip_prefix("$exception ? ")?;
            let (_, otherwise) = choice.split_once(" : ")?;
            match otherwise {
                "null" => Some(Expr::Text(String::new())),
                otherwise => quoted(otherwise).map(Expr::Text),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(text: &str) -> Vec<Node> {
        parse(&Source {
            name: "v".to_owned(),
            shown: "v.blade.php".to_owned(),
            bytes: Some(text.as_bytes().to_vec()),
        })
        .expect("in form")
    }

    #[test]
    fn a_directive_eats_the_line_break_after_it_and_an_echo_keeps_it() {
        assert_eq!(
            nodes("<h1>\n    @yield('code')\n</h1>{{ 'a' }}\nb"),
            vec![
                Node::Text("<h1>\n    ".to_owned()),
                Node::Yield("code".to_owned()),
                Node::Text("</h1>".to_owned()),
                Node::Echo(Expr::Text("a".to_owned())),
                Node::Text("\nb".to_owned()),
            ]
        );
    }

    #[test]
    fn a_css_at_rule_stays_text_and_a_blade_directive_outside_the_forms_stops() {
        assert_eq!(
            nodes("@media x{}"),
            vec![Node::Text("@media x{}".to_owned())]
        );
        let refused = parse(&Source {
            name: "v".to_owned(),
            shown: "v.blade.php".to_owned(),
            bytes: Some(b"a @foreach ($x as $y)".to_vec()),
        });
        assert_eq!(refused, Err(format!("v.blade.php:1:3: {OUTSIDE}\n")));
    }
}
