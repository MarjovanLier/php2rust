//! The files of a Laravel app that the tool reads and never converts (P2R-701 to P2R-703):
//! `bootstrap/app.php`, the config files and `public/index.php`. Each is matched by its
//! tokens, without comments and whitespace, against one closed form; the first token
//! outside it is the problem.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use mago_database::file::File;
use mago_syntax::lexer::Lexer;
use mago_syntax::settings::LexerSettings;
use mago_syntax_core::input::Input;

use crate::printer;
use crate::problem::{self, Origin, Problem};

/// The module `database` of an app's crate: one SQLite connection for the process, which
/// each store function borrows in turn (P2R-704, P2R-705).
const DATABASE: &str = r#"//! The SQLite database of the converted app, which `artisan migrate` made (P2R-704).

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

static CONNECTION: OnceLock<Mutex<::rusqlite::Connection>> = OnceLock::new();

/// Opens the database file at `path`, which must exist, for the rest of the process; a
/// second call keeps the first connection.
pub fn open(path: &str) -> ::rusqlite::Result<()> {
    let flags = ::rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE;
    let connection = ::rusqlite::Connection::open_with_flags(path, flags)?;
    let _ = CONNECTION.set(Mutex::new(connection));
    Ok(())
}

/// The connection, for one store function at a time.
pub fn connection() -> MutexGuard<'static, ::rusqlite::Connection> {
    CONNECTION
        .get()
        .expect("the server opens the database before it answers a request")
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The rows of one query of a model's table.
pub struct Rows<T>(Vec<T>);

impl<T> Rows<T> {
    /// Lends the rows to `read`, as the store of a single program lends its list.
    pub fn with_borrow<R>(&self, read: impl FnOnce(&Vec<T>) -> R) -> R {
        read(&self.0)
    }
}

/// The rows that `sql` gives, each made by `row`.
pub fn rows<T>(
    sql: &str,
    row: impl FnMut(&::rusqlite::Row<'_>) -> ::rusqlite::Result<T>,
) -> Rows<T> {
    let connection = connection();
    let mut statement = connection
        .prepare(sql)
        .expect("a query of a table that artisan migrate made");
    let found = statement
        .query_map([], row)
        .and_then(|rows| rows.collect::<::rusqlite::Result<Vec<T>>>())
        .expect("the rows of a table that artisan migrate made");
    Rows(found)
}
"#;

/// The module `php2rust::http` of an app's crate: Laravel's routing over the table of
/// `php2rust::routes`, and the answers the router gives itself (P2R-707).
const HTTP: &str = include_str!("app_http.rs");

/// The converted modules of an app with the module `php2rust` added and declared in
/// `lib.rs`, which holds `database`, `http` and `routes` with `table` (P2R-705 to
/// P2R-707); `None` when a namespace of the app already gives a module `php2rust`. One
/// reserved name keeps the tool's modules apart from those of the app's namespaces, such
/// as `http` for `App\Http`.
pub fn with_modules(
    mut files: Vec<(String, String)>,
    table: &str,
) -> Option<Vec<(String, String)>> {
    if files
        .iter()
        .any(|(path, _)| path == "php2rust.rs" || path.starts_with("php2rust/"))
    {
        return None;
    }
    for (path, text) in &mut files {
        if path == "lib.rs" {
            text.push_str("\npub mod php2rust;\n");
        }
    }
    let header = super::HEADER;
    files.push((
        "php2rust.rs".to_owned(),
        format!("{header}\n\n//! The modules php2rust adds to the crate of an app (P2R-705).\n\npub mod database;\npub mod http;\npub mod routes;\n"),
    ));
    files.push((
        "php2rust/database.rs".to_owned(),
        format!("{header}\n\n{DATABASE}"),
    ));
    files.push(("php2rust/http.rs".to_owned(), format!("{header}\n\n{HTTP}")));
    files.push((
        "php2rust/routes.rs".to_owned(),
        format!("{header}\n\n{table}"),
    ));
    Some(files)
}

/// `routes/api.php` in the form of P2R-706, as the text of the module `routes`; or its
/// problem lines.
pub fn route_table(file: ReadFile) -> Result<String, String> {
    let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
    let tokens = tokens(&parsed);
    let mut cursor = Cursor {
        tokens: &tokens,
        at: 0,
    };
    match routes(&mut cursor) {
        Ok(routes) => {
            let entries: Vec<String> = routes
                .iter()
                .map(|(verb, path, class, method)| {
                    format!(
                        "    ({}, {}, {}, {}),",
                        printer::quote(verb),
                        printer::quote(path),
                        printer::quote(class),
                        printer::quote(method)
                    )
                })
                .collect();
            Ok(format!(
                "//! The routes of routes/api.php under the prefix api, in their order (P2R-706).\n\n/// Each route's method, path, controller class and controller method.\npub const ROUTES: [(&str, &str, &str, &str); {}] = [\n{}\n];\n",
                routes.len(),
                entries.join("\n")
            ))
        }
        Err(at) => {
            let (start, end) = tokens
                .get(at)
                .map_or((parsed.size, parsed.size), |token| (token.start, token.end));
            let problem = Problem {
                file: parsed.id,
                start,
                end,
                origin: Origin::Tool,
                message: "this is outside the form of routes/api.php that the tool reads (P2R-706)"
                    .to_owned(),
            };
            Err(problem::render_files(
                &[(file.shown.as_str(), &parsed)],
                vec![problem],
            ))
        }
    }
}

/// The statements of `routes/api.php`: each route's method in upper case, its path under
/// `api`, its controller class resolved and in lower case, as PHP compares class names, and
/// its method.
fn routes(cursor: &mut Cursor<'_>) -> Result<Vec<(String, String, String, String)>, usize> {
    let uses = cursor.preamble(true)?;
    let mut found: Vec<(String, String, String, String)> = Vec::new();
    while cursor.peek().is_some() {
        let at = cursor.at;
        if cursor.class(&uses)? != "illuminate\\support\\facades\\route" {
            return Err(at);
        }
        cursor.expect("::")?;
        let verb = match cursor.peek().map(str::to_ascii_lowercase).as_deref() {
            Some(verb @ ("get" | "post" | "put" | "patch" | "delete")) => verb.to_ascii_uppercase(),
            _ => return Err(cursor.at),
        };
        cursor.at += 1;
        cursor.expect("(")?;
        let path_at = cursor.at;
        let path = single_quoted(cursor)?;
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        let segment =
            |segment: &str| match segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => {
                    !name.is_empty()
                        && !name.starts_with(|c: char| c.is_ascii_digit())
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                }
                None => {
                    !segment.is_empty()
                        && segment
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                }
            };
        if !segments.iter().all(|part| segment(part)) {
            return Err(path_at);
        }
        let full = format!("api/{}", segments.join("/"));
        if found.iter().any(|(v, p, _, _)| *v == verb && *p == full) {
            return Err(path_at);
        }
        cursor.expect_all(", [")?;
        let class = cursor.class(&uses)?;
        cursor.expect_all(":: class ,")?;
        let method = single_quoted(cursor)?;
        cursor.close("]")?;
        cursor.close(")")?;
        cursor.expect(";")?;
        found.push((verb, full, class, method));
    }
    if found.is_empty() {
        return Err(cursor.at);
    }
    Ok(found)
}

/// The `Cargo.toml` of an app's crate, naming each crate its Rust files use at the
/// version the tests build (P2R-705).
pub fn cargo_toml(files: &[(String, String)]) -> String {
    let names = |crate_name: &str| {
        files
            .iter()
            .any(|(_, text)| text.contains(&format!("{crate_name}::")))
    };
    let mut dependencies =
        vec!["rusqlite = { version = \"=0.43.0\", features = [\"bundled\"] }".to_owned()];
    if names("indexmap") {
        dependencies.push("indexmap = \"=2.14.2\"".to_owned());
    }
    if names("regex") {
        dependencies.push("regex = \"=1.13.1\"".to_owned());
    }
    format!(
        "# Generated by php2rust (P2R-705).\n[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[lib]\npath = \"lib.rs\"\n\n[dependencies]\n{}\n\n[workspace]\n",
        dependencies.join("\n")
    )
}

/// One read file: the path its problems print, its path in the app, and its bytes.
pub struct ReadFile {
    pub shown: String,
    pub name: String,
    pub source: Vec<u8>,
}

/// The problem lines of the read files, in the order given; empty when every file is in
/// its form.
pub fn read(files: Vec<ReadFile>) -> String {
    let mut text = String::new();
    for file in files {
        let reader: fn(&mut Cursor<'_>) -> Result<(), usize> = match file.name.as_str() {
            "bootstrap/app.php" => bootstrap,
            "public/index.php" => index,
            _ => config,
        };
        let message = match file.name.as_str() {
            "bootstrap/app.php" => {
                "this is outside the form of bootstrap/app.php that the tool reads (P2R-701)"
            }
            "public/index.php" => {
                "this is outside the form of public/index.php that the tool reads (P2R-703)"
            }
            _ => "a config file is read only as an array of literals and env() calls (P2R-702)",
        };
        let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
        let tokens = tokens(&parsed);
        let mut cursor = Cursor {
            tokens: &tokens,
            at: 0,
        };
        if let Err(at) = reader(&mut cursor) {
            let (start, end) = tokens
                .get(at)
                .map_or((parsed.size, parsed.size), |token| (token.start, token.end));
            let problem = Problem {
                file: parsed.id,
                start,
                end,
                origin: Origin::Tool,
                message: message.to_owned(),
            };
            text.push_str(&problem::render_files(
                &[(file.shown.as_str(), &parsed)],
                vec![problem],
            ));
        }
    }
    text
}

struct Token {
    text: String,
    start: u32,
    end: u32,
}

/// The tokens of `file` without comments and whitespace; lexing stops at the first error,
/// which leaves the rest of the file outside every form.
fn tokens(file: &File) -> Vec<Token> {
    let mut lexer = Lexer::new(
        Input::new(file.id, &file.contents),
        LexerSettings::default(),
    );
    let mut found = Vec::new();
    while let Some(Ok(token)) = lexer.advance() {
        if token.kind.is_trivia() {
            continue;
        }
        let start = token.start.offset;
        found.push(Token {
            text: String::from_utf8_lossy(token.value).into_owned(),
            start,
            end: start + u32::try_from(token.value.len()).unwrap_or(0),
        });
    }
    found
}

/// A walk through the tokens; an error is the index of the token that is out of form,
/// or the end of the tokens.
struct Cursor<'t> {
    tokens: &'t [Token],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.at).map(|token| token.text.as_str())
    }

    /// The next token is `text`, a keyword or name in any letter case.
    fn eat(&mut self, text: &str) -> bool {
        let found = self
            .peek()
            .is_some_and(|token| token.eq_ignore_ascii_case(text));
        if found {
            self.at += 1;
        }
        found
    }

    fn expect(&mut self, text: &str) -> Result<(), usize> {
        if self.eat(text) { Ok(()) } else { Err(self.at) }
    }

    /// Each token of `texts`, split by spaces, in order.
    fn expect_all(&mut self, texts: &str) -> Result<(), usize> {
        texts.split(' ').try_for_each(|text| self.expect(text))
    }

    /// `)` or `]` after an optional trailing comma.
    fn close(&mut self, close: &str) -> Result<(), usize> {
        self.eat(",");
        self.expect(close)
    }

    fn variable(&mut self) -> Result<String, usize> {
        match self.peek() {
            Some(token) if token.starts_with('$') && token.len() > 1 => {
                let name = token.to_owned();
                self.at += 1;
                Ok(name)
            }
            _ => Err(self.at),
        }
    }

    /// A class name, resolved through the `use` statements: lower case, without a leading
    /// backslash.
    fn class(&mut self, uses: &HashMap<String, String>) -> Result<String, usize> {
        let Some(token) = self.peek() else {
            return Err(self.at);
        };
        let named = token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'\\');
        if !named || token.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(self.at);
        }
        let lower = token.to_ascii_lowercase();
        let resolved = match lower.strip_prefix('\\') {
            Some(full) => full.to_owned(),
            None => uses.get(&lower).cloned().unwrap_or(lower),
        };
        self.at += 1;
        Ok(resolved)
    }

    fn end(&self) -> Result<(), usize> {
        if self.at == self.tokens.len() {
            Ok(())
        } else {
            Err(self.at)
        }
    }

    /// The opening tag, an optional `declare(strict_types=1);`, and, when `uses` is set,
    /// `use` statements of one name each without an alias: the short names they bring in.
    fn preamble(&mut self, uses: bool) -> Result<HashMap<String, String>, usize> {
        self.expect("<?php")?;
        if self.eat("declare") {
            self.expect_all("( strict_types = 1 ) ;")?;
        }
        let mut names = HashMap::new();
        while uses && self.eat("use") {
            let at = self.at;
            let full = self.class(&HashMap::new())?;
            let short = full.rsplit('\\').next().unwrap_or_default().to_owned();
            if names.insert(short, full).is_some() {
                return Err(at);
            }
            self.expect(";")?;
        }
        Ok(names)
    }
}

/// `bootstrap/app.php` in the form of P2R-701.
fn bootstrap(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    let uses = cursor.preamble(true)?;
    let named = |cursor: &mut Cursor<'_>, full: &str| {
        let at = cursor.at;
        if cursor.class(&uses)? == full {
            Ok(())
        } else {
            Err(at)
        }
    };
    cursor.expect("return")?;
    named(cursor, "illuminate\\foundation\\application")?;
    cursor.expect_all(":: configure ( basePath : dirname ( __DIR__ )")?;
    cursor.close(")")?;
    cursor.expect_all("-> withRouting ( api : __DIR__ . '/../routes/api.php'")?;
    cursor.close(")")?;
    cursor.expect("->")?;
    if cursor.eat("withMiddleware") {
        cursor.expect_all("( function (")?;
        named(cursor, "illuminate\\foundation\\configuration\\middleware")?;
        let middleware = cursor.variable()?;
        cursor.expect_all(") : void {")?;
        expect_variable(cursor, &middleware)?;
        cursor.expect_all("-> api ( append : [")?;
        loop {
            cursor.class(&uses)?;
            cursor.expect_all(":: class")?;
            if !cursor.eat(",") || cursor.peek() == Some("]") {
                break;
            }
        }
        cursor.expect("]")?;
        cursor.close(")")?;
        cursor.expect_all("; }")?;
        cursor.close(")")?;
        cursor.expect("->")?;
    }
    cursor.expect_all("withExceptions ( function (")?;
    named(cursor, "illuminate\\foundation\\configuration\\exceptions")?;
    let exceptions = cursor.variable()?;
    cursor.expect_all(") : void {")?;
    expect_variable(cursor, &exceptions)?;
    cursor.expect_all("-> shouldRenderJsonWhen ( static fn ( ) : bool => true")?;
    cursor.close(")")?;
    cursor.expect_all("; }")?;
    cursor.close(")")?;
    cursor.expect_all("-> create ( ) ;")?;
    cursor.end()
}

/// The variable `name` again, which PHP compares by its exact letters.
fn expect_variable(cursor: &mut Cursor<'_>, name: &str) -> Result<(), usize> {
    let at = cursor.at;
    if cursor.variable()? == name {
        Ok(())
    } else {
        Err(at)
    }
}

/// `public/index.php` in the form of P2R-703.
fn index(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    let uses = cursor.preamble(true)?;
    cursor.expect_all("define ( 'LARAVEL_START' , microtime ( true )")?;
    cursor.close(")")?;
    cursor.expect_all("; require __DIR__ . '/../vendor/autoload.php' ;")?;
    let app = cursor.variable()?;
    cursor.expect_all("= require_once __DIR__ . '/../bootstrap/app.php' ;")?;
    expect_variable(cursor, &app)?;
    cursor.expect_all("-> handleRequest (")?;
    let at = cursor.at;
    if cursor.class(&uses)? != "illuminate\\http\\request" {
        return Err(at);
    }
    cursor.expect_all(":: capture ( )")?;
    cursor.close(")")?;
    cursor.expect(";")?;
    cursor.end()
}

/// A config file in the form of P2R-702.
fn config(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    cursor.preamble(false)?;
    cursor.expect_all("return [")?;
    let mut keys = BTreeSet::new();
    while cursor.peek() != Some("]") {
        let at = cursor.at;
        let key = single_quoted(cursor)?;
        if !keys.insert(key) {
            return Err(at);
        }
        cursor.expect("=>")?;
        if cursor.eat("env") {
            cursor.expect("(")?;
            single_quoted(cursor)?;
            if cursor.eat(",") && cursor.peek() != Some(")") {
                literal(cursor)?;
            }
            cursor.close(")")?;
        } else {
            literal(cursor)?;
        }
        if !cursor.eat(",") {
            break;
        }
    }
    cursor.expect_all("] ;")?;
    cursor.end()
}

/// A single-quoted string without a backslash: its text.
fn single_quoted(cursor: &mut Cursor<'_>) -> Result<String, usize> {
    match cursor.peek() {
        Some(token)
            if token.len() >= 2
                && token.starts_with('\'')
                && token.ends_with('\'')
                && !token.contains('\\') =>
        {
            let text = token[1..token.len() - 1].to_owned();
            cursor.at += 1;
            Ok(text)
        }
        _ => Err(cursor.at),
    }
}

/// A string, a decimal integer, `true`, `false` or `null`.
fn literal(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    if single_quoted(cursor).is_ok()
        || cursor.eat("true")
        || cursor.eat("false")
        || cursor.eat("null")
    {
        return Ok(());
    }
    match cursor.peek() {
        Some(token)
            if token.bytes().all(|byte| byte.is_ascii_digit())
                && (token == "0" || !token.starts_with('0')) =>
        {
            cursor.at += 1;
            Ok(())
        }
        _ => Err(cursor.at),
    }
}

/// The `http` module of an app's crate is plain Rust, so its rules run here as well.
#[cfg(test)]
#[path = "app_http.rs"]
mod http;

#[cfg(test)]
mod tests {
    use super::http::{Response, Routed, json_string, preflight, route};

    const ROUTES: [(&str, &str, &str, &str); 5] = [
        ("GET", "api/projects", "", "index"),
        ("POST", "api/projects", "", "store"),
        ("GET", "api/projects/{project}", "", "show"),
        ("POST", "api/projects/{project}/tasks", "", "store"),
        ("PATCH", "api/tasks/{task}", "", "update"),
    ];

    fn found(method: &str, target: &str) -> (usize, Vec<String>) {
        match route(&ROUTES, method, target) {
            Routed::Found { route, parameters } => (route, parameters),
            Routed::Answer(answer) => panic!("{method} {target}: {answer:?}"),
        }
    }

    fn answer(method: &str, target: &str) -> Response {
        match route(&ROUTES, method, target) {
            Routed::Answer(answer) => answer,
            found => panic!("{method} {target}: {found:?}"),
        }
    }

    fn header(answer: &Response, name: &str) -> Option<String> {
        answer
            .headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    }

    /// Each row was measured on the demo app under PHP 8.5.13 on 28 Nov 2026 (P2R-707).
    #[test]
    fn routes_match_as_laravel_matched_them() {
        assert_eq!(found("GET", "/api/projects"), (0, vec![]));
        assert_eq!(found("GET", "/api/projects/"), (0, vec![]));
        assert_eq!(found("HEAD", "/api/projects"), (0, vec![]));
        assert_eq!(found("POST", "/api/projects"), (1, vec![]));
        assert_eq!(found("GET", "/api/projects/1/"), (2, vec!["1".to_owned()]));
        assert_eq!(found("GET", "/api/projects/%31"), (2, vec!["1".to_owned()]));
        assert_eq!(
            found("GET", "/api/projects/1?x=2"),
            (2, vec!["1".to_owned()])
        );
        assert_eq!(found("GET", "/api/projects/%20"), (2, vec![" ".to_owned()]));
        assert_eq!(
            found("GET", "/api/projects/1%3F"),
            (2, vec!["1?".to_owned()])
        );
        assert_eq!(
            found("GET", "/api/projects/%C3%A9"),
            (2, vec!["\u{e9}".to_owned()])
        );
        assert_eq!(found("PATCH", "/api/tasks/7"), (4, vec!["7".to_owned()]));
    }

    /// Each row was measured on a copy of the demo app under PHP 8.3 to 8.6 (P2R-707).
    #[test]
    fn a_target_is_read_as_laravel_read_it() {
        for target in [
            "/api/projects//",
            "/api/projects///",
            "/api/projects/?x=1",
            "/api/projects#frag",
            "/api/projects#frag?x=1",
            "/api/projects?x=1#frag",
            "/api/projects/#",
            "/api%2Fprojects",
            "/api/project%73",
            "/index.php/api/projects",
            "/index.php/api/projects/",
            "/%69ndex.php/api/projects",
            "http://x/api/projects",
            "http://x/api/projects?x=1",
            "http://other.test:99/api/projects",
            "HTTP://x/api/projects",
            "ftp://x/api/projects",
            "http://x/index.php/api/projects",
        ] {
            assert_eq!(found("GET", target), (0, vec![]), "{target}");
        }
        for (target, parameter) in [
            ("/api/projects/a+b", "a+b"),
            ("/api/projects/a:b", "a:b"),
            ("/api/projects/a%0Ab", "a\nb"),
            ("/api/projects/%00", "\0"),
        ] {
            assert_eq!(found("GET", target), (2, vec![parameter.to_owned()]));
        }
    }

    #[test]
    fn a_path_without_a_route_answers_404() {
        for (target, path, cors) in [
            ("/API/projects", "API/projects", false),
            ("/api/Projects", "api/Projects", true),
            ("//api//projects", "api//projects", true),
            ("/", "/", false),
            ("//", "/", false),
            ("/api", "api", false),
            ("/api/", "api", false),
            ("//api/", "api", false),
            ("/apix/y", "apix/y", false),
            ("/x/api/y", "x/api/y", false),
            ("/api/x%20y", "api/x%20y", true),
            ("/api/projects/a%2Fb", "api/projects/a%2Fb", true),
            ("/api/%C3%A9", "api/%C3%A9", true),
            ("//api/projects", "api/projects", true),
            ("///api/projects", "api/projects", true),
            ("//api/projects//", "api/projects", true),
            ("//api/projects?x=1", "api/projects", true),
            ("//api/projects/7", "api/projects/7", true),
            ("/api//projects", "api//projects", true),
            ("/%2Fapi/projects", "%2Fapi/projects", false),
            ("/api/projects%2F", "api/projects%2F", true),
            ("/api/projects/%2F", "api/projects/%2F", true),
            ("/api/projects/%2F7", "api/projects/%2F7", true),
            ("/api/projects/7%2F", "api/projects/7%2F", true),
            ("/api/projects%23frag", "api/projects%23frag", true),
            ("/api/projects;x=1", "api/projects;x=1", true),
            ("/api/projects%20", "api/projects%20", true),
            ("/api/projects%00", "api/projects%00", true),
            ("/%61pi/x", "%61pi/x", true),
            ("/api%2Fx", "api%2Fx", true),
            ("/sanctum/csrf-cookie", "sanctum/csrf-cookie", true),
            ("/./api/projects", "./api/projects", false),
            ("/api/../api/projects", "api/../api/projects", true),
            ("/#/api/projects", "/", false),
            ("/index.php", "/", false),
            ("/index.php/", "/", false),
            ("/index.php?x=1", "/", false),
            ("/index.php/api", "api", false),
            ("/index.php/none", "none", false),
            ("/index.php/api/none", "api/none", true),
            ("/index.php//api/projects", "api/projects", true),
            ("//index.php/api/projects", "index.php/api/projects", false),
            ("/index.phpx/api/projects", "index.phpx/api/projects", false),
            (
                "/index.php/index.php/api/projects",
                "index.php/api/projects",
                false,
            ),
            ("/api/index.php/projects", "api/index.php/projects", true),
            ("http://x", "/", false),
            ("http://x/", "/", false),
            ("http://x//api/projects", "api/projects", true),
            ("http:///api/projects", "http:///api/projects", false),
            ("*", "*", false),
        ] {
            let answer = answer("GET", target);
            assert_eq!(answer.status, 404, "{target}");
            assert_eq!(
                answer.body,
                format!("{{\n    \"message\": \"The route {path} could not be found.\"\n}}"),
                "{target}"
            );
            assert_eq!(
                header(&answer, "Access-Control-Allow-Origin").is_some(),
                cors,
                "{target}"
            );
            assert_eq!(
                header(&answer, "Cache-Control").as_deref(),
                Some("no-cache, private")
            );
            assert_eq!(header(&answer, "Vary"), None, "{target}");
            let options = super::tests::answer("OPTIONS", target);
            assert_eq!(options.status, 404, "{target}");
            assert_eq!(header(&options, "Vary").is_some(), cors, "{target}");
        }
    }

    /// Each row was measured on a copy of the demo app under PHP 8.3 to 8.6 (P2R-707).
    #[test]
    fn a_preflight_answers_204_before_any_route() {
        for target in ["/api/projects", "/api/none", "//api/projects"] {
            let answer = preflight(
                "OPTIONS",
                target,
                Some("patch"),
                Some("X-One, content-type"),
            );
            let answer = answer.expect(target);
            assert_eq!((answer.status, answer.body.as_str()), (204, ""));
            assert_eq!(
                answer.headers,
                [
                    ("Cache-Control", "no-cache, private"),
                    ("Access-Control-Allow-Origin", "*"),
                    (
                        "Vary",
                        "Access-Control-Request-Method, Access-Control-Request-Headers"
                    ),
                    ("Access-Control-Allow-Methods", "PATCH"),
                    ("Access-Control-Allow-Headers", "X-One, content-type"),
                    ("Access-Control-Max-Age", "0"),
                    ("Content-Type", "text/html; charset=UTF-8"),
                ]
                .map(|(name, value)| (name, value.to_owned()))
            );
        }
        let empty = preflight("OPTIONS", "/api/projects", Some(""), None).expect("a preflight");
        assert_eq!(
            header(&empty, "Access-Control-Allow-Methods").as_deref(),
            Some("")
        );
        assert_eq!(
            header(&empty, "Access-Control-Allow-Headers").as_deref(),
            Some("")
        );
        assert_eq!(preflight("OPTIONS", "/api/projects", None, None), None);
        assert_eq!(preflight("GET", "/api/projects", Some("POST"), None), None);
        assert_eq!(preflight("OPTIONS", "/none", Some("POST"), None), None);
        assert_eq!(preflight("OPTIONS", "/api/%ff", Some("POST"), None), None);
    }

    #[test]
    fn another_method_answers_405_or_options() {
        let wrong = answer("DELETE", "/api/projects");
        assert_eq!(wrong.status, 405);
        assert_eq!(header(&wrong, "Allow").as_deref(), Some("GET, HEAD, POST"));
        assert_eq!(
            wrong.body,
            "{\n    \"message\": \"The DELETE method is not supported for route api/projects. Supported methods: GET, HEAD, POST.\"\n}"
        );
        let put = answer("PUT", "/api/tasks/1");
        assert!(put.body.contains("Supported methods: PATCH."), "{put:?}");
        let get = answer("GET", "/api/projects/1/tasks");
        assert!(get.body.contains("Supported methods: POST."), "{get:?}");
        let options = answer("OPTIONS", "/api/projects");
        assert_eq!(options.status, 200);
        assert_eq!(options.body, "");
        assert_eq!(header(&options, "Allow").as_deref(), Some("GET,HEAD,POST"));
        assert_eq!(
            header(&options, "Content-Type").as_deref(),
            Some("text/html; charset=utf-8")
        );
        let options = answer("OPTIONS", "/api/projects/1");
        assert_eq!(header(&options, "Allow").as_deref(), Some("GET,HEAD"));
    }

    #[test]
    fn a_path_that_is_not_utf8_answers_400() {
        for target in ["/api/projects/%FF", "/api/x%FF"] {
            let answer = answer("GET", target);
            assert_eq!(answer.status, 400);
            assert_eq!(answer.body, "{\n    \"message\": \"Malformed URL.\"\n}");
            assert_eq!(header(&answer, "Access-Control-Allow-Origin"), None);
        }
    }

    #[test]
    fn json_strings_are_written_as_php_writes_them() {
        assert_eq!(json_string("a/b"), "\"a/b\"");
        assert_eq!(
            json_string("[App\\Models\\Project] 9"),
            "\"[App\\\\Models\\\\Project] 9\""
        );
        assert_eq!(json_string("\u{e9}"), "\"\\u00e9\"");
        assert_eq!(json_string("\u{1f600}"), "\"\\ud83d\\ude00\"");
        assert_eq!(json_string("\"\n\t\u{1}"), "\"\\\"\\n\\t\\u0001\"");
    }

    /// The answers of the demo app's `JsonResponse` and resources, as measured (P2R-709).
    #[test]
    fn answers_are_encoded_as_json_encode_writes_them() {
        use super::http::{Json, encode, json_object, json_response};
        let text = |text: &str| Json::Text(text.to_owned());
        let task = Json::Object(vec![
            ("id".to_owned(), Json::Int(1)),
            ("title".to_owned(), text("a/b \u{e9} <&>'\" \u{1f600}")),
            ("done".to_owned(), Json::Bool(false)),
        ]);
        assert_eq!(
            encode(&task),
            "{\"id\":1,\"title\":\"a\\/b \\u00e9 <&>'\\\" \\ud83d\\ude00\",\"done\":false}"
        );
        let wrapped = Json::Object(vec![(
            "data".to_owned(),
            Json::List(vec![Json::Null, Json::Int(-3)]),
        )]);
        assert_eq!(encode(&wrapped), "{\"data\":[null,-3]}");
        let answer = json_response(201, &wrapped);
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (201, "{\"data\":[null,-3]}")
        );
        assert_eq!(
            answer.headers,
            [
                ("Cache-Control", "no-cache, private".to_owned()),
                ("Content-Type", "application/json".to_owned()),
            ]
        );
        let entries = [
            ("id", Json::from(7)),
            ("title", Json::from("a".to_owned())),
            ("done", Json::from(true)),
            ("hours", Json::from(None::<i64>)),
        ];
        let answer = json_object(200, entries);
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (
                200,
                "{\"id\":7,\"title\":\"a\",\"done\":true,\"hours\":null}"
            )
        );
    }
}
