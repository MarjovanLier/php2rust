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

/// The time now in UTC as `Y-m-d H:i:s`, as Laravel writes a timestamp and a log record
/// under `app.timezone` `UTC` (P2R-411, P2R-910).
pub fn now_text() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let days = i64::try_from(seconds / 86_400).unwrap_or_default();
    let rest = seconds % 86_400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The `count(*)` that `sql` gives with `parameters` (P2R-719).
pub fn count(sql: &str, parameters: impl ::rusqlite::Params) -> i64 {
    connection()
        .query_row(sql, parameters, |row| row.get(0))
        .expect("a count of a table that artisan migrate made")
}

/// The first row that `sql` gives with `key` bound as text, as Laravel binds a route's
/// parameter (P2R-714).
pub fn bound<T>(
    sql: &str,
    key: &str,
    row: impl FnOnce(&::rusqlite::Row<'_>) -> ::rusqlite::Result<T>,
) -> Option<T> {
    use ::rusqlite::OptionalExtension;
    connection()
        .query_row(sql, [key], row)
        .optional()
        .expect("a query of a table that artisan migrate made")
}

/// The rows of one query of a model's table.
pub struct Rows<T>(Vec<T>);

impl<T> Rows<T> {
    /// Lends the rows to `read`, as the store of a single program lends its list.
    pub fn with_borrow<R>(&self, read: impl FnOnce(&Vec<T>) -> R) -> R {
        read(&self.0)
    }
}

/// The rows that `sql` gives with `parameters` bound, each made by `row` (P2R-786).
pub fn rows_with<T>(
    sql: &str,
    parameters: impl ::rusqlite::Params,
    row: impl FnMut(&::rusqlite::Row<'_>) -> ::rusqlite::Result<T>,
) -> Vec<T> {
    let connection = connection();
    let mut statement = connection
        .prepare(sql)
        .expect("a query of a table that artisan migrate made");
    statement
        .query_map(parameters, row)
        .and_then(|rows| rows.collect::<::rusqlite::Result<Vec<T>>>())
        .expect("the rows of a table that artisan migrate made")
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

/// The binary `app` of an app's crate, the server of P2R-712.
const SERVER: &str = include_str!("app_main.rs");

/// The module `web` of a site app's crate (P2R-722 to P2R-726).
const WEB: &str = include_str!("app_web.rs");

/// The binary `app` of a site app's crate (P2R-712, P2R-723).
const SITE_SERVER: &str = include_str!("app_site_main.rs");

/// PHP 8's comparison of two strings, which `ksort` uses on a query's keys (P2R-723).
const COMPARE: &str = include_str!("helper_code/php_compare.rs");

/// The module `php2rust/email.rs` of a site crate whose form has the `email` rule (P2R-906).
const EMAIL: &str = include_str!("helper_code/email.rs");

/// The check a converted `email` rule names, which also tells the crate to hold the module.
pub const EMAIL_CHECK: &str = "crate::php2rust::email::valid";

/// The module `php2rust/client.rs` of a site crate that posts a form (P2R-913, P2R-914).
const CLIENT: &str = include_str!("helper_code/client.rs");

/// The JSON check of an answer (P2R-914); the file is also the code the tests run.
const ANSWER_JSON: &str = include_str!("helper_code/answer_json.rs");

/// The path a converted `Http` call names, which also tells the crate to hold the module.
pub const CLIENT_MODULE: &str = "crate::php2rust::client::";

/// The module `php2rust/mail.rs` of a site crate that sends mail (P2R-918).
const MAIL: &str = include_str!("helper_code/mail.rs");

/// The header and body writing of the mail module; the file is also the code the tests run.
const MAIL_HEADER: &str = include_str!("helper_code/mail_header.rs");

/// The SMTP transport of the mail module (P2R-921).
const SMTP: &str = include_str!("helper_code/smtp.rs");

/// The path a converted `Mail` call names, which also tells the crate to hold the module.
pub const MAIL_MODULE: &str = "crate::php2rust::mail::";

/// The crate of a site app: its converted modules (or a `lib.rs` of its own when `app/`
/// holds no code), the module `php2rust` with `config`, `database`, `http`, `routes`, `views`
/// and `web`, and the server; `None` when a namespace of the app gives `php2rust`.
pub fn site_crate(
    files: Vec<(String, String)>,
    routes: &str,
    config: &str,
    views: &str,
) -> Option<Vec<(String, String)>> {
    let header = super::HEADER;
    let mut files = if files.is_empty() {
        vec![("lib.rs".to_owned(), format!("{header}\n"))]
    } else {
        files
    };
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
    // The Markdown module only where a converted file calls it (P2R-900).
    let markdown = files
        .iter()
        .chain([(String::new(), views.to_owned())].iter())
        .any(|(_, text)| text.contains(super::markdown::FUNCTION));
    // The mail module where a converted file sends mail (P2R-918); it checks addresses
    // with the `email` rule's parsers.
    let mail = files.iter().any(|(_, text)| text.contains(MAIL_MODULE));
    // The `email` rule's module only where a converted form names it (P2R-906).
    let email = mail || files.iter().any(|(_, text)| text.contains(EMAIL_CHECK));
    // The HTTP client's module only where a converted file posts a form (P2R-913).
    let client = files.iter().any(|(_, text)| text.contains(CLIENT_MODULE));
    files.push((
        "php2rust.rs".to_owned(),
        format!(
            "{header}\n\n//! The modules php2rust adds to the crate of an app (P2R-705).\n\n{}pub mod config;\npub mod database;\n{}pub mod http;\n{}{}pub mod routes;\npub mod views;\npub mod web;\n",
            if client { "pub mod client;\n" } else { "" },
            if email { "pub mod email;\n" } else { "" },
            if mail { "pub mod mail;\n" } else { "" },
            if markdown { "pub mod markdown;\n" } else { "" }
        ),
    ));
    if mail {
        files.push((
            "php2rust/mail.rs".to_owned(),
            format!("{header}\n\n{MAIL}\n{MAIL_HEADER}\n{SMTP}"),
        ));
    }
    if client {
        files.push((
            "php2rust/client.rs".to_owned(),
            format!("{header}\n\n{CLIENT}\n{ANSWER_JSON}"),
        ));
    }
    if email {
        files.push(("php2rust/email.rs".to_owned(), EMAIL.to_owned()));
    }
    if markdown {
        files.push((
            "php2rust/markdown.rs".to_owned(),
            super::markdown::MODULE.to_owned(),
        ));
    }
    let web = format!("{WEB}\n{COMPARE}");
    for (name, text) in [
        ("config", config),
        ("database", DATABASE),
        ("http", HTTP),
        ("routes", routes),
        ("views", views),
        ("web", web.as_str()),
    ] {
        files.push((format!("php2rust/{name}.rs"), format!("{header}\n\n{text}")));
    }
    files.push((
        "php2rust/main.rs".to_owned(),
        format!("{header}\n\n{SITE_SERVER}"),
    ));
    Some(files)
}

/// The file `php2rust/main.rs` of an app's crate, which no module of the app can take,
/// because `with_modules` refuses an app whose namespaces give `php2rust` (P2R-712).
pub fn server() -> (String, String) {
    let header = super::HEADER;
    (
        "php2rust/main.rs".to_owned(),
        format!("{header}\n\n{SERVER}"),
    )
}

/// The converted modules of an app with the module `php2rust` added and declared in
/// `lib.rs`, which holds `database`, `http`, `routes` with `table` and `config` with
/// `config` (P2R-705 to P2R-707, P2R-716); `None` when a namespace of the app already gives
/// a module `php2rust`. One reserved name keeps the tool's modules apart from those of the
/// app's namespaces, such as `http` for `App\Http`.
pub fn with_modules(
    mut files: Vec<(String, String)>,
    table: &str,
    config: &str,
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
        format!("{header}\n\n//! The modules php2rust adds to the crate of an app (P2R-705).\n\npub mod config;\npub mod database;\npub mod http;\npub mod routes;\n"),
    ));
    files.push((
        "php2rust/config.rs".to_owned(),
        format!("{header}\n\n{config}"),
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

/// The controller method a route names: its class resolved and in lower case, the method as
/// written, and the names of its path's parameters in order (P2R-711, P2R-714).
#[derive(Clone)]
pub struct Route {
    pub class: String,
    pub method: String,
    pub parameters: Vec<String>,
}

/// One route's arm of `dispatch`: its Rust, and whether it reads the request (P2R-713) and
/// the path's parameters (P2R-714).
#[derive(Clone, Debug, PartialEq)]
pub struct RouteCall {
    pub text: String,
    pub request: bool,
    pub parameters: bool,
}

/// `routes/api.php` read in the form of P2R-706.
pub struct RouteTable {
    /// The text of the module `routes`.
    pub text: String,
    pub routes: Vec<Route>,
    shown: String,
    parsed: File,
    /// The span of each route's `[`, where a stop of P2R-711 points.
    arrays: Vec<(u32, u32)>,
}

impl RouteTable {
    /// The stop lines of P2R-711 for the routes at the indexes `refused`.
    pub fn stops(&self, refused: &[usize]) -> String {
        let problems = refused
            .iter()
            .map(|&index| Problem {
                file: self.parsed.id,
                start: self.arrays[index].0,
                end: self.arrays[index].1,
                origin: Origin::Tool,
                message: "this route converts only to a public method of a class of the app that takes an optional Request and a model for each path parameter and returns JsonResponse (P2R-711)".to_owned(),
            })
            .collect();
        problem::render_files(&[(self.shown.as_str(), &self.parsed)], problems)
    }

    /// The text of the module `routes` with `dispatch`, given the Rust call of each route.
    pub fn with_dispatch(&self, calls: &[RouteCall], middleware: &[String]) -> String {
        let arms: Vec<String> = calls
            .iter()
            .enumerate()
            .map(|(index, call)| format!("        {index} => {},", call.text))
            .collect();
        // rustc warns of a parameter that no route reads (P2R-50).
        let named = |name: &str, read: bool| {
            if read {
                name.to_owned()
            } else {
                format!("_{name}")
            }
        };
        let request = named("request", calls.iter().any(|call| call.request));
        let parameters = named("parameters", calls.iter().any(|call| call.parameters));
        // Laravel's pipeline runs the last middleware's code after `$next` first.
        let after: String = middleware
            .iter()
            .rev()
            .map(|path| format!("    let answer = {path}::after(answer);\n"))
            .collect();
        format!(
            "{}\n/// The answer of the controller method of the route at `route` in `ROUTES`, through a\n/// new object of its class, as Laravel makes one for each request (P2R-711), given\n/// `request` when it takes it (P2R-713) and each model that the route's decoded\n/// `parameters` bind (P2R-714).\npub fn dispatch(route: usize, {request}: &crate::php2rust::http::Request, {parameters}: &[String]) -> crate::php2rust::http::Response {{\n    match route {{\n{}\n        _ => unreachable!(\"the router gives an index of ROUTES\"),\n    }}\n}}\n\n/// The answer of `inner`, the validation and the controller, through the app's middleware:\n/// a panic is Laravel's 500, and each middleware sets its headers on it (P2R-717).\nfn piped(inner: impl FnOnce() -> crate::php2rust::http::Response) -> crate::php2rust::http::Response {{\n    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(inner))\n        .unwrap_or_else(|_| crate::php2rust::http::message(500, \"Server Error\"));\n{after}    answer\n}}\n",
            self.text,
            arms.join("\n")
        )
    }
}

/// `routes/api.php` in the form of P2R-706; or its problem lines.
pub fn route_table(file: ReadFile) -> Result<RouteTable, String> {
    let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
    let tokens = tokens(&parsed);
    let mut cursor = Cursor {
        tokens: &tokens,
        at: 0,
        marks: Vec::new(),
        classes: Vec::new(),
        values: Vec::new(),
        site: None,
        prepended: Vec::new(),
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
            let text = format!(
                "//! The routes of routes/api.php under the prefix api, in their order (P2R-706).\n\n/// Each route's method, path, controller class and controller method.\npub const ROUTES: [(&str, &str, &str, &str); {}] = [\n{}\n];\n",
                routes.len(),
                entries.join("\n")
            );
            let arrays = cursor
                .marks
                .iter()
                .map(|&at| (tokens[at].start, tokens[at].end))
                .collect();
            let routes = routes
                .into_iter()
                .map(|(_, path, class, method)| Route {
                    class,
                    method,
                    parameters: path
                        .split('/')
                        .filter_map(|segment| segment.strip_prefix('{')?.strip_suffix('}'))
                        .map(str::to_owned)
                        .collect(),
                })
                .collect();
            Ok(RouteTable {
                text,
                routes,
                shown: file.shown,
                parsed,
                arrays,
            })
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
        cursor.expect(",")?;
        cursor.marks.push(cursor.at);
        cursor.expect("[")?;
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

/// The module `routes` of a site app from `routes/web.php` in the form of P2R-721, with the
/// health route first when `health` is set (P2R-726), and each controller route, whose
/// marks the module holds (P2R-780); or its problem line.
pub fn web_table(
    file: ReadFile,
    health: bool,
    views: &[String],
) -> Result<(String, Vec<ControllerRoute>, Vec<RouteName>), String> {
    let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
    let tokens = tokens(&parsed);
    let mut cursor = Cursor {
        tokens: &tokens,
        at: 0,
        marks: Vec::new(),
        classes: Vec::new(),
        values: Vec::new(),
        site: None,
        prepended: Vec::new(),
    };
    let mut entries = Vec::new();
    if health {
        entries.push(web_entry(
            &["GET", "HEAD"],
            "(?s)^/up$",
            "Action::Health".to_owned(),
            false,
        ));
    }
    let mut names = Vec::new();
    let mut controllers = Vec::new();
    match web_routes(&mut cursor, health, views, &mut names, &mut controllers) {
        Ok(routes) => {
            for (methods, pattern, action, cached) in routes {
                entries.push(web_entry(methods, &pattern, action, cached));
            }
            // Each name with the number of its path's parameters, which `route()` checks
            // (P2R-769).
            let counted: Vec<RouteName> = names
                .iter()
                .map(|(name, path)| (name.clone(), path.matches('{').count()))
                .collect();
            let names: Vec<String> = names
                .iter()
                .map(|(name, path)| {
                    format!("    ({}, {}),", printer::quote(name), printer::quote(path))
                })
                .collect();
            Ok((
                format!(
                    "//! The routes of routes/web.php in their order, after the health route of\n//! bootstrap/app.php (P2R-721, P2R-726).\n\nuse crate::php2rust::web::{{Action, Route}};\n\n/// Each route's methods, the pattern Laravel compiles from its path, and its answer.\npub const ROUTES: [Route; {}] = [\n{}\n];\n\n/// Each named route and its path, which `route()` writes after the request's root\n/// (P2R-761).\npub const NAMES: [(&str, &str); {}] = [\n{}\n];\n",
                    entries.len(),
                    entries.join("\n"),
                    names.len(),
                    names.join("\n")
                ),
                controllers,
                counted,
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
                message: "this is outside the form of routes/web.php that the tool reads (P2R-721)"
                    .to_owned(),
            };
            Err(problem::render_files(
                &[(file.shown.as_str(), &parsed)],
                vec![problem],
            ))
        }
    }
}

/// One entry of a site app's `ROUTES`.
fn web_entry(methods: &[&str], pattern: &str, action: String, cached: bool) -> String {
    let methods: Vec<String> = methods
        .iter()
        .map(|method| printer::quote(method))
        .collect();
    format!(
        "    Route {{\n        methods: &[{}],\n        pattern: {},\n        action: {action},\n        cached: {cached},\n    }},",
        methods.join(", "),
        printer::quote(pattern)
    )
}

/// A route of `routes/web.php`: its methods, the pattern Laravel's router matches the
/// decoded path against, the Rust of its action, and whether the response cache holds it
/// (P2R-770).
type WebRoute = (&'static [&'static str], String, String, bool);

/// The placeholder of the `n`th controller route's action in the route table, which
/// `controller_action` fills in once the app converts (P2R-780).
pub fn controller_mark(n: usize) -> String {
    format!("__php2rust_controller_{n}__")
}

/// A controller route: the class's full name in lower case, the method as the route
/// names it, and the names of the path's parameters in order (P2R-780).
pub type ControllerRoute = (String, String, Vec<String>);

/// A named route of `routes/web.php` and the number of its path's parameters (P2R-769).
pub type RouteName = (String, usize);

/// The literal status and headers of a controller route that answers a text (P2R-792).
pub type TextRoute<'a> = (u16, &'a [(String, String)]);

/// The action of a controller route: the converted method on a new controller, called
/// with the request and the path's `parameters` decoded values (P2R-780, P2R-781). A
/// method that `throws` gives the exception's class and message to the server (P2R-783).
pub fn controller_action(
    path: &str,
    method: &str,
    parameters: usize,
    (throws, answer, redirect): (bool, Option<TextRoute<'_>>, bool),
) -> String {
    let values: Vec<String> = (0..parameters).map(|at| format!("&values[{at}]")).collect();
    let arguments = ["request".to_owned()]
        .into_iter()
        .chain(values)
        .collect::<Vec<_>>()
        .join(", ");
    let call = format!("{path}::new().{method}({arguments})");
    // A redirect's URL, after its flash data (P2R-903).
    if redirect {
        let result = if throws {
            format!("{call}.map_err(|error| (error.class, error.message))")
        } else {
            format!("Ok({call})")
        };
        let values = if parameters == 0 { "_" } else { "values" };
        return format!("Action::Redirected(|request, {values}| {result})");
    }
    // A text with its literal status and headers (P2R-792).
    if let Some((status, headers)) = answer {
        let result = if throws {
            format!("{call}.map_err(|error| (error.class, error.message))")
        } else {
            format!("Ok({call})")
        };
        let headers: Vec<String> = headers
            .iter()
            .map(|(name, value)| format!("({}, {})", printer::quote(name), printer::quote(value)))
            .collect();
        let values = if parameters == 0 { "_" } else { "values" };
        return format!(
            "Action::Text(|request, {values}| {result}, {status}, &[{}])",
            headers.join(", ")
        );
    }
    match (throws, parameters) {
        (true, 0) => format!(
            "Action::Thrown(|request, _| {call}.map_err(|error| (error.class, error.message)))"
        ),
        (true, _) => format!(
            "Action::Thrown(|request, values| {call}.map_err(|error| (error.class, error.message)))"
        ),
        (false, 0) => format!("Action::View(|request| {call})"),
        (false, _) => format!("Action::Page(|request, values| {call})"),
    }
}

/// The statements of `routes/web.php`.
fn web_routes(
    cursor: &mut Cursor<'_>,
    health: bool,
    views: &[String],
    names: &mut Vec<(String, String)>,
    controllers: &mut Vec<ControllerRoute>,
) -> Result<Vec<WebRoute>, usize> {
    const ANY: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];
    const GET: [&str; 2] = ["GET", "HEAD"];
    let uses = cursor.preamble(true)?;
    let mut found: Vec<WebRoute> = Vec::new();
    // The path of each route of `found`, without its leading and trailing `/`.
    let mut keys: Vec<String> = Vec::new();
    // Inside `Route::middleware(CacheResponse::class)->group(..)` (P2R-770).
    let mut cached = false;
    while cursor.peek().is_some() {
        if cached && cursor.peek() == Some("}") {
            cursor.expect_all("} ) ;")?;
            cached = false;
            continue;
        }
        let at = cursor.at;
        if cursor.class(&uses)? != "illuminate\\support\\facades\\route" {
            return Err(at);
        }
        cursor.expect("::")?;
        if !cached && cursor.eat("middleware") {
            cursor.expect("(")?;
            let class_at = cursor.at;
            if cursor.class(&uses)? != "spatie\\responsecache\\middlewares\\cacheresponse" {
                return Err(class_at);
            }
            cursor.expect_all(":: class ) -> group ( function ( ) : void {")?;
            cached = true;
            continue;
        }
        // `Route::post` of a controller, which a form sends (P2R-902).
        let mut post = false;
        let redirect = if cursor.eat("permanentRedirect") {
            true
        } else if cursor.eat("get") {
            false
        } else if cursor.eat("post") {
            post = true;
            false
        } else {
            return Err(cursor.at);
        };
        cursor.expect("(")?;
        let path_at = cursor.at;
        let path = single_quoted(cursor)?;
        let segments: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|segment| !segment.is_empty() || path.trim_matches('/').is_empty())
            .collect();
        let parameter = route_parameter;
        let literal = |segment: &str| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        let root = path.trim_matches('/').is_empty();
        let count = segments.len();
        for (index, segment) in segments.iter().enumerate() {
            let in_form = match parameter(segment) {
                // An optional parameter only as the last segment, after another.
                Some((_, true)) => index + 1 == count && index > 0,
                Some((_, false)) => true,
                None => root || literal(segment),
            };
            if !in_form {
                return Err(path_at);
            }
        }
        cursor.expect(",")?;
        // A controller route captures its path's parameters for its method (P2R-780).
        let mut controller = false;
        let action = if redirect {
            let to_at = cursor.at;
            let to = single_quoted(cursor)?;
            let to_segments: Vec<&str> = to.strip_prefix('/').unwrap_or("x").split('/').collect();
            let in_form = to == "/"
                || (to.starts_with('/')
                    && !to.ends_with('/')
                    && to_segments.iter().all(|s| literal(s)));
            if !in_form {
                return Err(to_at);
            }
            format!("Action::Redirect({})", printer::quote(&to))
        } else if cursor.peek() == Some("[") {
            // `[<class>::class, '<method>']`, a controller that returns a view (P2R-780);
            // its Rust path is known once the app converts.
            cursor.expect("[")?;
            let class = cursor.class(&uses)?;
            cursor.expect_all(":: class ,")?;
            let method = single_quoted(cursor)?;
            cursor.expect("]")?;
            // Its path's parameters, none of them optional, reach the method by name.
            let mut parameters = Vec::new();
            for segment in &segments {
                match parameter(segment) {
                    Some((_, true)) => return Err(path_at),
                    Some((name, false)) => parameters.push(name.to_owned()),
                    None => {}
                }
            }
            controller = true;
            controllers.push((class, method, parameters));
            controller_mark(controllers.len() - 1)
        } else if post {
            return Err(cursor.at);
        } else {
            cursor.eat("static");
            let arrow = cursor.eat("fn");
            if arrow {
                cursor.expect_all("( ) =>")?;
            } else {
                cursor.expect_all("function ( ) { return")?;
            }
            // `view('<name>')` of a view of `resources/views` (P2R-761).
            let action = if cursor.eat("view") {
                cursor.expect("(")?;
                let view_at = cursor.at;
                let view = single_quoted(cursor)?;
                if !views.contains(&view) {
                    return Err(view_at);
                }
                cursor.close(")")?;
                format!(
                    "Action::View(crate::blade_views::{})",
                    super::blade_lower::function_name(&view)
                )
            } else {
                gone(cursor)?;
                "Action::Gone".to_owned()
            };
            if !arrow {
                cursor.expect_all("; }")?;
            }
            action
        };
        cursor.close(")")?;
        // `->name('<name>')` on a route without parameters (P2R-761).
        if cursor.peek() == Some("->")
            && cursor
                .tokens
                .get(cursor.at + 1)
                .is_some_and(|t| t.text == "name")
        {
            cursor.expect_all("-> name (")?;
            let name_at = cursor.at;
            let name = single_quoted(cursor)?;
            let has_parameters = segments.iter().any(|segment| parameter(segment).is_some());
            if redirect
                || (has_parameters && !controller)
                || names.iter().any(|(other, _)| *other == name)
            {
                return Err(name_at);
            }
            cursor.close(")")?;
            let shown = if root {
                String::new()
            } else {
                format!("/{}", segments.join("/"))
            };
            // `route()` reads the path with its `{<name>}` parameters (P2R-761, P2R-769).
            names.push((name, shown));
        }
        // `->where('<name>', '.*')` on the last parameter lets it match `/` too.
        let mut open = None;
        if cursor.eat("->") {
            cursor.expect_all("where (")?;
            let name_at = cursor.at;
            let name = single_quoted(cursor)?;
            let last = segments.iter().rev().find_map(|segment| parameter(segment));
            if redirect || last.map(|(last, _)| last) != Some(name.as_str()) {
                return Err(name_at);
            }
            cursor.expect(",")?;
            let pattern_at = cursor.at;
            if single_quoted(cursor)? != ".*" {
                return Err(pattern_at);
            }
            cursor.close(")")?;
            open = Some(name);
        }
        cursor.expect(";")?;
        let methods: &'static [&'static str] = match (redirect, post) {
            (true, _) => &ANY,
            (false, true) => &["POST"],
            (false, false) => &GET,
        };
        let shown = segments.join("/");
        if health && shown == "up" {
            return Err(path_at);
        }
        // Laravel keys its routes by method and path: the same methods and path replace an
        // earlier route in its place, a partial overlap would split it, which stops, and
        // other methods of the same path keep both (P2R-902).
        let earlier = keys
            .iter()
            .enumerate()
            .position(|(index, key)| *key == shown && found[index].0 == methods);
        let overlaps = keys.iter().enumerate().any(|(index, key)| {
            *key == shown
                && found[index].0 != methods
                && found[index].0.iter().any(|method| methods.contains(method))
        });
        if overlaps {
            return Err(path_at);
        }
        // The regex that Symfony's `RouteCompiler` writes for the path, which matches the
        // `rawurldecode` of the path without its trailing `/` (P2R-722).
        let mut pattern = String::from("(?s)^");
        if root {
            pattern.push('/');
        }
        for segment in &segments {
            match parameter(segment) {
                Some((name, optional)) => {
                    let requirement = if open.as_deref() == Some(name) {
                        ".*"
                    } else {
                        "[^/]+"
                    };
                    if optional {
                        pattern.push_str(&format!("(?:/{requirement})?"));
                    } else if controller {
                        pattern.push_str(&format!("/({requirement})"));
                    } else {
                        pattern.push_str(&format!("/{requirement}"));
                    }
                }
                None if !root => pattern.push_str(&format!("/{}", regex::escape(segment))),
                None => {}
            }
        }
        pattern.push('$');
        match earlier {
            Some(index) => found[index] = (methods, pattern, action, cached),
            None => {
                keys.push(shown);
                found.push((methods, pattern, action, cached));
            }
        }
    }
    if found.is_empty() {
        return Err(cursor.at);
    }
    Ok(found)
}

/// The name of the parameter `{<name>}` or `{<name>?}` that `segment` is, and whether it is
/// optional.
fn route_parameter(segment: &str) -> Option<(&str, bool)> {
    segment
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .map(|name| {
            name.strip_suffix('?')
                .map_or((name, false), |name| (name, true))
        })
        .filter(|(name, _)| {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// `routes/console.php` of a site app in the form of P2R-720, which is read only when
/// `bootstrap/app.php` names it; the problem line, or nothing.
pub fn read_console(file: ReadFile, site: Site) -> String {
    if !site.commands {
        return format!(
            "{}:1:1: a Laravel app converts no PHP file at this path (P2R-700)\n",
            file.shown
        );
    }
    let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
    let tokens = tokens(&parsed);
    let mut cursor = Cursor {
        tokens: &tokens,
        at: 0,
        marks: Vec::new(),
        classes: Vec::new(),
        values: Vec::new(),
        site: Some(site),
        prepended: Vec::new(),
    };
    match console(&mut cursor) {
        Ok(()) => String::new(),
        Err(at) => {
            let (start, end) = tokens
                .get(at)
                .map_or((parsed.size, parsed.size), |token| (token.start, token.end));
            let problem = Problem {
                file: parsed.id,
                start,
                end,
                origin: Origin::Tool,
                message:
                    "this is outside the form of routes/console.php that the tool reads (P2R-720)"
                        .to_owned(),
            };
            problem::render_files(&[(file.shown.as_str(), &parsed)], vec![problem])
        }
    }
}

/// The functions of a site app's module `routes` that run the prepended and the appended
/// middleware around the rest of the pipeline, the first of each outermost, given each
/// class's Rust path and whether it is prepended; and whether the proxies are trusted
/// (P2R-731, P2R-732).
pub fn pipeline(paths: &[(&String, bool)], trusted: bool) -> String {
    let chain = |prepended: bool| {
        let mut inner = "next(request)".to_owned();
        for (path, _) in paths.iter().rev().filter(|(_, first)| *first == prepended) {
            inner = format!(
                "{path}::new().handle(request, &|request: &crate::php2rust::http::Request| {inner})"
            );
        }
        inner
    };
    format!(
        "\n/// Whether `bootstrap/app.php` trusts the proxies in front of the site (P2R-732).\npub const TRUSTED: bool = {trusted};\n\n/// The middleware the site prepends, the first outermost, around `next` (P2R-731).\npub fn prepended(request: &crate::php2rust::http::Request, next: &dyn Fn(&crate::php2rust::http::Request) -> crate::php2rust::http::Response) -> crate::php2rust::http::Response {{\n    {}\n}}\n\n/// The middleware the site appends, the first outermost, around `next` (P2R-731).\npub fn appended(request: &crate::php2rust::http::Request, next: &dyn Fn(&crate::php2rust::http::Request) -> crate::php2rust::http::Response) -> crate::php2rust::http::Response {{\n    {}\n}}\n",
        chain(true),
        chain(false)
    )
}

/// The `site_config()` of a site's crate: each key of P2R-751 from Laravel's own
/// `config/app.php` and `config/session.php` in the site's `vendor/`, replaced by the key of
/// the site's own file where it has one, as Laravel merges a config file over its own, then
/// each key that `views` name through `config()` and that P2R-753 admits, which come back
/// beside the text. The error is the problem lines; `shown` names a path below the input.
pub fn site_config(
    input: &std::path::Path,
    shown: &dyn Fn(&str) -> String,
    own: &[(String, String)],
    views: &[String],
) -> Result<(String, Vec<String>), String> {
    let mut entries = Vec::new();
    let mut admitted = Vec::new();
    // A view's key: the site's own file where it holds the top-level key, else Laravel's
    // own, else null, as Laravel merges its own config files by top-level key (P2R-753).
    for full in views {
        let Some((name, key)) = full.split_once('.') else {
            continue;
        };
        let read = |path: String| {
            std::fs::read(input.join(path))
                .ok()
                .map(|source| File::ephemeral(Cow::Borrowed(b"config.php"), Cow::Owned(source)))
        };
        let site = read(format!("config/{name}.php"));
        let stock = read(format!("vendor/laravel/framework/config/{name}.php"));
        // Laravel merges the site's file over its own by top-level key, and one level
        // deeper under the options of `LoadConfiguration::mergeableOptions`.
        let mut parts = key.split('.');
        let top = parts.next().unwrap_or_default();
        let deeper = parts
            .next()
            .filter(|_| super::laravel_config::mergeable(name).contains(&top))
            .map(|second| format!("{top}.{second}"));
        let holds = |file: &File| match &deeper {
            Some(prefix) => super::laravel_config::has_key(file, prefix),
            None => super::laravel_config::top_keys(file)
                .iter()
                .any(|other| other == top),
        };
        let from = site.as_ref().filter(|file| holds(file)).or(stock.as_ref());
        // A key no file holds has no entry, which `config()` reads as null and
        // `config()->string()` as missing, so its default applies (P2R-916).
        match from.map(|file| super::laravel_config::scalar_key(file, key)) {
            None | Some(Ok(None)) => {}
            Some(Ok(Some(value))) => {
                entries.push(format!("        ({}, {value}?),", printer::quote(full)));
            }
            Some(Err(())) => continue,
        }
        admitted.push(full.clone());
    }
    for (name, keys) in super::laravel_config::EVALUATED {
        let path = format!("vendor/laravel/framework/config/{name}.php");
        let Ok(source) = std::fs::read(input.join(&path)) else {
            return Err(format!(
                "{}: Laravel's own config/{name}.php is missing, which a site reads (P2R-751)\n",
                shown(&path)
            ));
        };
        let file = File::ephemeral(Cow::Owned(path.clone().into_bytes()), Cow::Owned(source));
        let stock =
            super::laravel_config::read(&file, name, false).map_err(|(span, message)| {
                let problem = Problem {
                    file: file.id,
                    start: span.start.offset,
                    end: span.end.offset,
                    origin: Origin::Tool,
                    message,
                };
                problem::render_files(&[(shown(&path).as_str(), &file)], vec![problem])
            })?;
        for key in keys {
            let full = format!("{name}.{key}");
            let value = own
                .iter()
                .chain(&stock)
                .find(|(other, _)| *other == full)
                .map_or_else(
                    || "Ok::<_, String>(crate::php2rust::web::setting::Value::Null)".to_owned(),
                    |(_, value)| value.clone(),
                );
            entries.push(format!("        ({}, {value}?),", printer::quote(&full)));
        }
    }
    // A package's config, where the site installs the package: the site's own file, else
    // the package's copy (P2R-772).
    for (name, path, keys) in super::laravel_config::PACKAGES {
        let Ok(source) = std::fs::read(input.join(path)) else {
            continue;
        };
        let file = File::ephemeral(Cow::Owned(path.as_bytes().to_vec()), Cow::Owned(source));
        let stock =
            super::laravel_config::read(&file, name, false).map_err(|(span, message)| {
                let problem = Problem {
                    file: file.id,
                    start: span.start.offset,
                    end: span.end.offset,
                    origin: Origin::Tool,
                    message,
                };
                problem::render_files(&[(shown(path).as_str(), &file)], vec![problem])
            })?;
        // Laravel merges a package's config by top-level key: the site's entry, when it has
        // one, replaces the package's whole entry (measured on PHP 8.4 to 8.6).
        let site_top = std::fs::read(input.join(format!("config/{name}.php")))
            .map(|source| {
                let file = File::ephemeral(Cow::Borrowed(b"config.php"), Cow::Owned(source));
                super::laravel_config::top_keys(&file)
            })
            .unwrap_or_default();
        for key in keys {
            let full = format!("{name}.{key}");
            let top = key.split('.').next().unwrap_or_default();
            let from = if site_top.iter().any(|other| other == top) {
                own
            } else {
                &stock
            };
            let found = from.iter().find(|(other, _)| *other == full);
            let value = found.map_or_else(
                || "Ok::<_, String>(crate::php2rust::web::setting::Value::Null)".to_owned(),
                |(_, value)| value.clone(),
            );
            entries.push(format!("        ({}, {value}?),", printer::quote(&full)));
        }
    }
    // The keys a site's own file alone gives, such as Sentry's DSN (P2R-752).
    for (key, value) in own {
        let file = key.split('.').next().unwrap_or_default();
        if super::laravel_config::OWN_ONLY
            .iter()
            .any(|(name, _)| *name == file)
        {
            entries.push(format!("        ({}, {value}?),", printer::quote(key)));
        }
    }
    Ok(format!(
        "\n/// The app and session values the server reads, evaluated at start as PHP evaluates\n/// them (P2R-751).\npub fn site_config() -> Result<Vec<(&'static str, crate::php2rust::web::setting::Value)>, String> {{\n    Ok(vec![\n{}\n    ])\n}}\n",
        entries.join("\n")
    ))
    .map(|text| (text, admitted))
}

/// The stop of a cached site whose `config/cache.php` moves Laravel's file store, where the
/// response cache keeps its entries (P2R-772); `None` without such a file or move.
pub fn moved_cache_store(
    input: &std::path::Path,
    shown: &dyn Fn(&str) -> String,
) -> Option<String> {
    let path = "config/cache.php";
    let source = std::fs::read(input.join(path)).ok()?;
    let file = File::ephemeral(Cow::Borrowed(path.as_bytes()), Cow::Owned(source));
    let span = super::laravel_config::moved_file_store(&file)?;
    let problem = Problem {
        file: file.id,
        start: span.start.offset,
        end: span.end.offset,
        origin: Origin::Tool,
        message: "the response cache converts only with Laravel's file store at storage_path('framework/cache/data') (P2R-772)".to_owned(),
    };
    Some(problem::render_files(
        &[(shown(path).as_str(), &file)],
        vec![problem],
    ))
}

/// True for a service provider whose only members are `register(): void {}` and `boot():
/// void {}` with empty bodies: Laravel runs it and nothing changes, so it is read, not
/// converted (P2R-766).
pub fn empty_provider(source: &[u8]) -> bool {
    use mago_allocator::LocalArena;
    use mago_span::HasSpan;
    use mago_syntax::cst::*;
    let file = File::ephemeral(Cow::Borrowed(b"provider.php"), Cow::Owned(source.to_vec()));
    let arena = LocalArena::new();
    let program = mago_syntax::parser::parse_file(&arena, &file);
    if !program.errors.is_empty() {
        return false;
    }
    let mut provider = false;
    let mut imports_provider = false;
    let mut statements: Vec<&Statement<'_>> = program.statements.iter().collect();
    let mut at = 0;
    while at < statements.len() {
        match statements[at] {
            Statement::OpeningTag(_) | Statement::Declare(_) => {}
            Statement::Namespace(namespace) => statements.extend(namespace.statements().iter()),
            Statement::Use(using) => {
                let text =
                    &source[using.span().start.offset as usize..using.span().end.offset as usize];
                imports_provider |= text == b"use Illuminate\\Support\\ServiceProvider;";
            }
            Statement::Class(class) => {
                let parent = class
                    .extends
                    .as_ref()
                    .and_then(|extends| extends.types.iter().next());
                let parent_ok = matches!(parent, Some(Identifier::Local(name)) if name.value == b"ServiceProvider")
                    || matches!(parent, Some(Identifier::FullyQualified(name)) if name.value == b"\\Illuminate\\Support\\ServiceProvider");
                let members_ok = class.members.iter().all(|member| match member {
                    ClassLikeMember::Method(method) => {
                        matches!(method.name.value, b"register" | b"boot")
                            && method.parameter_list.parameters.is_empty()
                            && matches!(method.return_type_hint.as_ref().map(|hint| &hint.hint), Some(Hint::Void(_)))
                            && matches!(&method.body, MethodBody::Concrete(block) if block.statements.is_empty())
                    }
                    _ => false,
                });
                if provider || !parent_ok || !members_ok || class.implements.is_some() {
                    return false;
                }
                provider = true;
            }
            _ => return false,
        }
        at += 1;
    }
    provider && imports_provider
}

/// True for `bootstrap/providers.php` in Laravel's form, `return [<Class>::class, ..];`:
/// each provider converts as a class of the app, or is read when it is empty (P2R-766).
pub fn providers_list(source: &[u8]) -> bool {
    use mago_allocator::LocalArena;
    use mago_syntax::cst::*;
    let file = File::ephemeral(Cow::Borrowed(b"providers.php"), Cow::Owned(source.to_vec()));
    let arena = LocalArena::new();
    let program = mago_syntax::parser::parse_file(&arena, &file);
    program.errors.is_empty()
        && program.statements.iter().all(|statement| match statement {
            Statement::OpeningTag(_) | Statement::Declare(_) => true,
            Statement::Return(Return {
                value: Some(Expression::Array(array)),
                ..
            }) => array.elements.iter().all(|element| {
                matches!(element, ArrayElement::Value(value)
                    if matches!(value.value, Expression::Access(Access::ClassConstant(access))
                        if matches!(&access.constant, ClassLikeConstantSelector::Identifier(name)
                            if name.value.eq_ignore_ascii_case(b"class"))))
            }),
            _ => false,
        })
}

/// True for a preload script that declares no class, interface, trait or enum: opcache
/// compiles files ahead and nothing it declares reaches the app (P2R-766).
pub fn plain_preload(source: &[u8]) -> bool {
    use mago_allocator::LocalArena;
    use mago_syntax::cst::*;
    let file = File::ephemeral(Cow::Borrowed(b"preload.php"), Cow::Owned(source.to_vec()));
    let arena = LocalArena::new();
    let program = mago_syntax::parser::parse_file(&arena, &file);
    program.errors.is_empty()
        && program.statements.iter().all(|statement| {
            !matches!(
                statement,
                Statement::Class(_)
                    | Statement::Interface(_)
                    | Statement::Trait(_)
                    | Statement::Enum(_)
                    | Statement::Namespace(_)
            )
        })
}

/// `response('', 410)`, the answer of a closure route of P2R-721.
fn gone(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    cursor.expect_all("response ( '' , 410")?;
    cursor.close(")")
}

/// The `Cargo.toml` of an app's crate, naming each crate its Rust files use at the
/// version the tests build (P2R-705).
pub fn cargo_toml(files: &[(String, String)]) -> String {
    let names = |crate_name: &str| {
        files
            .iter()
            .any(|(_, text)| text.contains(&format!("{crate_name}::")))
    };
    let mut dependencies: Vec<String> = [
        "http-body-util = \"=0.1.5\"",
        "hyper = { version = \"=1.13.0\", features = [\"server\", \"http1\"] }",
        "hyper-util = { version = \"=0.1.21\", features = [\"tokio\"] }",
        "rusqlite = { version = \"=0.43.0\", features = [\"bundled\"] }",
        "tokio = { version = \"=1.54.1\", features = [\"rt\", \"net\"] }",
    ]
    .map(str::to_owned)
    .into();
    if names("indexmap") {
        dependencies.push("indexmap = \"=2.14.2\"".to_owned());
    }
    if names("regex") {
        dependencies.push("regex = \"=1.13.1\"".to_owned());
    }
    if names("fancy_regex") {
        dependencies.push("fancy-regex = \"=0.20.2\"".to_owned());
    }
    // `Str::markdown()` (P2R-900).
    if names("comrak") {
        dependencies.push("comrak = { version = \"=1.2.0\", default-features = false }".to_owned());
    }
    // The `email` rule: ICU's UTS 46 mapping and categories, and Punycode (P2R-906).
    for (crate_name, line) in [
        ("icu_normalizer", "icu_normalizer = \"=2.4.0\""),
        ("icu_properties", "icu_properties = \"=2.4.0\""),
        ("idna", "idna = \"=1.1.0\""),
    ] {
        if names(crate_name) {
            dependencies.push(line.to_owned());
        }
    }
    // The HTTP client of a site, without gzip, whose header Guzzle does not send (P2R-913).
    if names("ureq") {
        dependencies.push(
            "ureq = { version = \"=3.5.2\", default-features = false, features = [\"rustls\"] }"
                .to_owned(),
        );
    }
    // TLS of the SMTP transport, on the releases the HTTP client's ureq uses (P2R-921).
    if names("rustls") {
        dependencies.push(
            "rustls = { version = \"=0.23.47\", default-features = false, features = [\"ring\", \"std\", \"tls12\"] }"
                .to_owned(),
        );
    }
    if names("webpki_roots") {
        dependencies.push("webpki-roots = \"=1.0.12\"".to_owned());
    }
    // The cookies of a site app: Laravel's `Encrypter` and the random ids (P2R-723).
    for (crate_name, line) in [
        ("aes", "aes = \"=0.8.4\""),
        ("base64", "base64 = \"=0.22.1\""),
        (
            "cbc",
            "cbc = { version = \"=0.1.2\", features = [\"alloc\", \"block-padding\"] }",
        ),
        ("getrandom", "getrandom = \"=0.3.4\""),
        ("hmac", "hmac = \"=0.12.1\""),
        ("sha1", "sha1 = \"=0.10.7\""),
        ("sha2", "sha2 = \"=0.10.9\""),
    ] {
        if names(crate_name) {
            dependencies.push(line.to_owned());
        }
    }
    format!(
        "# Generated by php2rust (P2R-705).\n[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[lib]\npath = \"lib.rs\"\n\n[[bin]]\nname = \"app\"\npath = \"php2rust/main.rs\"\n\n[dependencies]\n{}\n\n[workspace]\n",
        dependencies.join("\n")
    )
}

/// One read file: the path its problems print, its path in the app, and its bytes.
pub struct ReadFile {
    pub shown: String,
    pub name: String,
    pub source: Vec<u8>,
}

/// What the tool reads from an app's files other than its routes.
pub struct Read {
    /// The problem lines of the read files, in the order given, empty when every file is
    /// in its form.
    pub problems: String,
    /// Each middleware that `bootstrap/app.php` appends, in order: its resolved lowercase
    /// class name and the stop line for a class that is not the app's (P2R-717).
    pub middleware: Vec<(String, String)>,
    /// Each entry of the config files, by `<file>.<key>` (P2R-716).
    pub config: Vec<(String, ConfigValue)>,
    /// What `bootstrap/app.php` gives a site app, `None` for an API app (P2R-720).
    pub site: Option<Site>,
    /// Beside each class of `middleware`, whether a site app prepends it (P2R-730).
    pub prepended: Vec<bool>,
    /// The keys of a site's own `config/app.php` and `config/session.php` that the server
    /// evaluates, by `<file>.<key>`, as Rust (P2R-751).
    pub laravel: Vec<(String, String)>,
}

/// What the converter takes from the files of an app that it reads: the routes (P2R-711),
/// the middleware classes in order (P2R-717) and the config entries (P2R-716).
#[derive(Default)]
pub struct Parts {
    pub routes: Vec<Route>,
    pub middleware: Vec<String>,
    pub config: Vec<(String, ConfigValue)>,
    /// True for a site app, whose middleware convert as classes (P2R-733).
    pub site: bool,
    /// True for the pass that only gives the types at the calls of a site's components
    /// (P2R-762).
    pub view_types: bool,
    /// The config keys a site's views read, which the server evaluates at start (P2R-753).
    pub view_config: Vec<String>,
    /// Each literal key a site's views pass to `__()`, with its line (P2R-796).
    /// `None` for an item that is no string (P2R-796).
    pub translations: Vec<(String, Option<String>)>,
    /// A site's named routes, each with the number of its parameters (P2R-769).
    pub route_names: Vec<RouteName>,
}

/// The names of Laravel 13's own config files, which Laravel reads itself (P2R-702).
const LARAVEL_CONFIG: [&str; 16] = [
    "app",
    "auth",
    "broadcasting",
    "cache",
    "concurrency",
    "cors",
    "database",
    "filesystems",
    "hashing",
    "images",
    "logging",
    "mail",
    "queue",
    "services",
    "session",
    "view",
];

/// The read files of an app in their forms (P2R-701 to P2R-703).
pub fn read(files: Vec<ReadFile>) -> Read {
    let mut text = String::new();
    let mut middleware = Vec::new();
    let mut entries = Vec::new();
    // `bootstrap/app.php` comes first in path order and says whether the app is a site.
    let mut site = None;
    let mut prepended = Vec::new();
    let mut laravel = Vec::new();
    for file in files {
        let config_name = file
            .name
            .strip_prefix("config/")
            .and_then(|name| name.strip_suffix(".php"))
            .map(str::to_owned);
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
        // Laravel reads a config file of its own name itself, which the converted server
        // does not (P2R-702).
        let own_only = |name: &&str| {
            site.is_some()
                && super::laravel_config::OWN_ONLY
                    .iter()
                    .any(|(file, _)| file == name)
        };
        if let Some(name) = config_name
            .as_deref()
            .filter(|name| LARAVEL_CONFIG.contains(name) || own_only(name))
        {
            // A site reads them in Laravel's forms, and the server evaluates the keys it
            // uses (P2R-750, P2R-751).
            if site.is_some() {
                let parsed =
                    File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
                match super::laravel_config::read(&parsed, name, true) {
                    Ok(values) => laravel.extend(values),
                    Err((span, message)) => {
                        let problem = Problem {
                            file: parsed.id,
                            start: span.start.offset,
                            end: span.end.offset,
                            origin: Origin::Tool,
                            message,
                        };
                        text.push_str(&problem::render_files(
                            &[(file.shown.as_str(), &parsed)],
                            vec![problem],
                        ));
                    }
                }
                continue;
            }
            text.push_str(&format!(
                "{}:1:1: Laravel reads config/{name}.php itself, which a converted app does not read yet (P2R-702)\n",
                file.shown
            ));
            continue;
        }
        let parsed = File::ephemeral(Cow::Owned(file.name.into_bytes()), Cow::Owned(file.source));
        let tokens = tokens(&parsed);
        let mut cursor = Cursor {
            tokens: &tokens,
            at: 0,
            marks: Vec::new(),
            classes: Vec::new(),
            values: Vec::new(),
            site,
            prepended: Vec::new(),
        };
        let read = reader(&mut cursor);
        site = cursor.site;
        if !cursor.prepended.is_empty() {
            prepended.clone_from(&cursor.prepended);
        }
        if let Err(at) = read {
            let (start, end) = tokens
                .get(at)
                .map_or((parsed.size, parsed.size), |token| (token.start, token.end));
            let mut problem = Problem {
                file: parsed.id,
                start,
                end,
                origin: Origin::Tool,
                message: message.to_owned(),
            };
            // A site reads a package's config file in Laravel's forms, and a `config()` of
            // its keys stops (P2R-750).
            if let Some(name) = config_name.as_deref().filter(|_| site.is_some()) {
                match super::laravel_config::read(&parsed, name, true) {
                    Ok(values) => {
                        laravel.extend(values);
                        continue;
                    }
                    Err((span, message)) => {
                        problem.start = span.start.offset;
                        problem.end = span.end.offset;
                        problem.message = message;
                    }
                }
            }
            text.push_str(&problem::render_files(
                &[(file.shown.as_str(), &parsed)],
                vec![problem],
            ));
        } else {
            // A site's middleware are no part of P2R-717's form (P2R-730).
            let message = if site.is_some() {
                "a middleware converts only as a class of the app in the form of P2R-733 (P2R-730)"
            } else {
                "a middleware converts only as a class of the app (P2R-717)"
            };
            for (&at, class) in cursor.marks.iter().zip(&cursor.classes) {
                let problem = Problem {
                    file: parsed.id,
                    start: tokens[at].start,
                    end: tokens[at].end,
                    origin: Origin::Tool,
                    message: message.to_owned(),
                };
                let line = problem::render_files(&[(file.shown.as_str(), &parsed)], vec![problem]);
                middleware.push((class.clone(), line));
            }
            if let Some(name) = &config_name {
                for (key, value) in cursor.values {
                    entries.push((format!("{name}.{key}"), value));
                }
            }
        }
    }
    Read {
        problems: text,
        middleware,
        config: entries,
        site,
        prepended,
        laravel,
    }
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
    /// The tokens a reader marks for a later stop: a route's `[`, a middleware's class.
    marks: Vec<usize>,
    /// The resolved lowercase name of each middleware class, beside its mark (P2R-717).
    classes: Vec<String>,
    /// Each entry of a config file, by its key (P2R-716).
    values: Vec<(String, ConfigValue)>,
    /// What `bootstrap/app.php` gives a site app (P2R-720).
    site: Option<Site>,
    /// Beside each middleware class, whether a site app prepends it (P2R-730).
    prepended: Vec<bool>,
}

/// What a site app's `bootstrap/app.php` gives: whether `withRouting` names the console
/// routes and the health route (P2R-720), and whether `withMiddleware` trusts the proxies
/// (P2R-730).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Site {
    pub commands: bool,
    pub health: bool,
    pub trusted: bool,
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
    cursor.expect_all("-> withRouting (")?;
    if cursor.peek() == Some("web") {
        return site_bootstrap(cursor, &uses);
    }
    cursor.expect_all("api : __DIR__ . '/../routes/api.php'")?;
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
            cursor.marks.push(cursor.at);
            let class = cursor.class(&uses)?;
            cursor.classes.push(class);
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

/// The rest of a site app's `bootstrap/app.php` after `->withRouting(`, in the form of
/// P2R-720.
fn site_bootstrap(cursor: &mut Cursor<'_>, uses: &HashMap<String, String>) -> Result<(), usize> {
    // `web:` makes the app a site, also when a later token is out of form, so its other
    // files are read as a site's.
    let mut site = Site::default();
    cursor.site = Some(site);
    cursor.expect_all("web : __DIR__ . '/../routes/web.php'")?;
    if cursor.eat(",") && cursor.eat("commands") {
        cursor.expect_all(": __DIR__ . '/../routes/console.php'")?;
        site.commands = true;
        cursor.site = Some(site);
        cursor.eat(",");
    }
    if cursor.eat("health") {
        cursor.expect_all(": '/up'")?;
        site.health = true;
        cursor.site = Some(site);
    }
    cursor.close(")")?;
    for (method, class) in [
        (
            "withMiddleware",
            "illuminate\\foundation\\configuration\\middleware",
        ),
        (
            "withExceptions",
            "illuminate\\foundation\\configuration\\exceptions",
        ),
    ] {
        cursor.expect_all(&format!("-> {method} ("))?;
        cursor.eat("static");
        cursor.expect_all("function (")?;
        let at = cursor.at;
        if cursor.class(uses)? != class {
            return Err(at);
        }
        let parameter = cursor.variable()?;
        cursor.expect_all(") : void {")?;
        if method == "withMiddleware" {
            middleware_statements(cursor, uses, &parameter, &mut site)?;
            cursor.site = Some(site);
        }
        cursor.expect("}")?;
        cursor.close(")")?;
    }
    cursor.expect_all("-> create ( ) ;")?;
    cursor.site = Some(site);
    cursor.end()
}

/// The statements of a site app's `withMiddleware` body in the form of P2R-730: each
/// prepended or appended class goes to the cursor's marks and classes, in order.
fn middleware_statements(
    cursor: &mut Cursor<'_>,
    uses: &HashMap<String, String>,
    parameter: &str,
    site: &mut Site,
) -> Result<(), usize> {
    while cursor.peek() != Some("}") {
        expect_variable(cursor, parameter)?;
        cursor.expect("->")?;
        if cursor.eat("trustProxies") {
            if site.trusted {
                return Err(cursor.at - 1);
            }
            cursor.expect_all("( at : '*'")?;
            cursor.close(")")?;
            site.trusted = true;
        } else {
            let prepended = if cursor.eat("prepend") {
                true
            } else if cursor.eat("append") {
                false
            } else {
                return Err(cursor.at);
            };
            cursor.expect("(")?;
            let at = cursor.at;
            let class = cursor.class(uses)?;
            if cursor.classes.contains(&class) {
                return Err(at);
            }
            cursor.marks.push(at);
            cursor.classes.push(class);
            cursor.prepended.push(prepended);
            cursor.expect_all(":: class")?;
            cursor.close(")")?;
        }
        cursor.expect(";")?;
    }
    Ok(())
}

/// `routes/console.php` in the form of P2R-720.
fn console(cursor: &mut Cursor<'_>) -> Result<(), usize> {
    let uses = cursor.preamble(true)?;
    let named = |cursor: &mut Cursor<'_>, full: &str| {
        let at = cursor.at;
        if cursor.class(&uses)? == full {
            Ok(())
        } else {
            Err(at)
        }
    };
    named(cursor, "illuminate\\support\\facades\\artisan")?;
    cursor.expect_all(":: command ( 'inspire' , function ( ) { $this -> comment (")?;
    named(cursor, "illuminate\\foundation\\inspiring")?;
    cursor.expect_all(":: quote ( ) ) ; } ) -> purpose (")?;
    let at = cursor.at;
    if single_quoted(cursor)? != "Display an inspiring quote" {
        return Err(at);
    }
    cursor.expect_all(") ;")?;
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
    cursor.expect(";")?;
    // A site app may check for maintenance mode first (P2R-720).
    if cursor.site.is_some() && cursor.eat("if") {
        cursor.expect_all("( file_exists (")?;
        let maintenance = cursor.variable()?;
        cursor.expect_all("= __DIR__ . '/../storage/framework/maintenance.php' ) ) { require")?;
        expect_variable(cursor, &maintenance)?;
        cursor.expect_all("; }")?;
    }
    cursor.expect_all("require __DIR__ . '/../vendor/autoload.php' ;")?;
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
        if !keys.insert(key.clone()) {
            return Err(at);
        }
        cursor.expect("=>")?;
        let value = if cursor.eat("env") {
            cursor.expect("(")?;
            let name = single_quoted(cursor)?;
            let mut default = ConfigValue::Null;
            if cursor.eat(",") && cursor.peek() != Some(")") {
                default = literal(cursor)?;
            }
            cursor.close(")")?;
            ConfigValue::Env(name, Box::new(default))
        } else {
            literal(cursor)?
        };
        cursor.values.push((key, value));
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
fn literal(cursor: &mut Cursor<'_>) -> Result<ConfigValue, usize> {
    if let Ok(text) = single_quoted(cursor) {
        return Ok(ConfigValue::Text(text));
    }
    for (word, value) in [
        ("true", ConfigValue::True),
        ("false", ConfigValue::False),
        ("null", ConfigValue::Null),
    ] {
        if cursor.eat(word) {
            return Ok(value);
        }
    }
    match cursor.peek() {
        Some(token)
            if token.bytes().all(|byte| byte.is_ascii_digit())
                && (token == "0" || !token.starts_with('0')) =>
        {
            let digits = token.to_owned();
            cursor.at += 1;
            Ok(ConfigValue::Text(digits))
        }
        _ => Err(cursor.at),
    }
}

/// A value of a config file (P2R-702): a string or the digits of an int, which PHP's
/// `(string)` writes as they are, `true`, `false`, `null`, or `env()` with its default.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigValue {
    Text(String),
    True,
    False,
    Null,
    Env(String, Box<ConfigValue>),
}

impl ConfigValue {
    /// The Rust of the value as `(string)` writes it (P2R-716).
    fn rust(&self) -> String {
        match self {
            Self::Text(text) => format!("{}.to_owned()", printer::quote(text)),
            Self::True => "\"1\".to_owned()".to_owned(),
            Self::False | Self::Null => "String::new()".to_owned(),
            Self::Env(name, default) => format!(
                "env({}).unwrap_or_else(|| {})",
                printer::quote(name),
                default.rust()
            ),
        }
    }
}

/// The fixed part of the module `php2rust::config` (P2R-716).
const CONFIG: &str = r#"
/// The variable `name` as Laravel's `Env::get` reads it, written as PHP's `(string)` writes
/// it; `None` when it is not set. A value that is not UTF-8 is a known difference (P2R-60).
pub fn env(name: &str) -> Option<String> {
    let value = std::env::var_os(name)?;
    let value = value.to_string_lossy();
    Some(match value.to_ascii_lowercase().as_str() {
        "true" | "(true)" => "1".to_owned(),
        "false" | "(false)" | "empty" | "(empty)" | "null" | "(null)" => String::new(),
        _ => {
            let bytes = value.as_bytes();
            let quoted = bytes.len() >= 2
                && matches!(bytes[0], b'"' | b'\'')
                && bytes[bytes.len() - 1] == bytes[0];
            if quoted {
                value[1..value.len() - 1].to_owned()
            } else {
                value.into_owned()
            }
        }
    })
}
"#;

/// The module `php2rust::config`: `text(key)` gives `(string) config(key)` for each
/// `<file>.<key>` of `values` (P2R-716).
pub fn config_module(values: &[(String, ConfigValue)]) -> String {
    let arms: Vec<String> = values
        .iter()
        .map(|(key, value)| format!("        {} => {},", printer::quote(key), value.rust()))
        .collect();
    format!(
        "//! The config files of the app, read from the process environment (P2R-716).\n\n/// `(string) config(key)` for a `<file>.<key>` of a config file.\npub fn text(key: &str) -> String {{\n    match key {{\n{}\n        _ => unreachable!(\"php2rust converts only a key of a config file\"),\n    }}\n}}\n{CONFIG}",
        arms.join("\n")
    )
}

/// The `http` module of an app's crate is plain Rust, so its rules run here as well. What
/// a site's crate reads and an API's does not is judged in the crates, not here.
#[cfg(test)]
#[allow(dead_code)]
#[path = "app_http.rs"]
mod http;

#[cfg(test)]
mod tests {
    use super::http::{Response, Routed, filter_ip, handle, json_string, preflight, route};

    /// P2R-734: `remove` drops a header of that name in any letter case.
    #[test]
    fn remove_drops_a_header_in_any_letter_case() {
        let mut answer = Response {
            status: 200,
            headers: vec![("X-Powered-By", b"PHP".to_vec()), ("Server", b"x".to_vec())],
            body: String::new(),
        };
        answer.remove("x-powered-by");
        assert_eq!(answer.headers, vec![("Server", b"x".to_vec())]);
    }

    /// P2R-732: an address as PHP's `filter_var` with `FILTER_VALIDATE_IP` reads it.
    #[test]
    fn filter_ip_reads_addresses_as_php_does() {
        for (text, valid) in [
            ("1.2.3.4", true),
            ("0.0.0.0", true),
            ("255.255.255.255", true),
            ("256.1.1.1", false),
            ("01.2.3.4", false),
            ("1.2.3", false),
            ("::1", true),
            ("2001:db8::1", true),
            ("::ffff:1.2.3.4", true),
            ("1::2::3", false),
            ("1:2:3:4:5:6:7:8", true),
            ("1:2:3:4:5:6:7:8:9", false),
            ("12345::1", false),
            ("bad", false),
        ] {
            assert_eq!(filter_ip(text.as_bytes()), valid, "{text}");
        }
    }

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
            .map(|(_, value)| String::from_utf8(value.clone()).expect("a UTF-8 header"))
    }

    /// `headers` with each value as bytes, as `Response` holds them.
    fn bytes<const N: usize>(headers: [(&'static str, &str); N]) -> Vec<(&'static str, Vec<u8>)> {
        headers
            .map(|(name, value)| (name, value.as_bytes().to_vec()))
            .into()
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
                Some(b"patch"),
                Some(b"X-One, content-type"),
            );
            let answer = answer.expect(target);
            assert_eq!((answer.status, answer.body.as_str()), (204, ""));
            assert_eq!(
                answer.headers,
                bytes([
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
                ])
            );
        }
        let empty = preflight("OPTIONS", "/api/projects", Some(b""), None).expect("a preflight");
        assert_eq!(
            header(&empty, "Access-Control-Allow-Methods").as_deref(),
            Some("")
        );
        assert_eq!(
            header(&empty, "Access-Control-Allow-Headers").as_deref(),
            Some("")
        );
        assert_eq!(preflight("OPTIONS", "/api/projects", None, None), None);
        assert_eq!(preflight("GET", "/api/projects", Some(b"POST"), None), None);
        assert_eq!(preflight("OPTIONS", "/none", Some(b"POST"), None), None);
        assert_eq!(preflight("OPTIONS", "/api/%ff", Some(b"POST"), None), None);
    }

    /// The answer of `handle` over `ROUTES`, whose dispatch answers `{"route":<index>}`.
    fn handled(
        method: &str,
        target: &str,
        headers: &[(&str, &[u8])],
        body: Option<&[u8]>,
    ) -> Response {
        let headers: Vec<(String, Vec<u8>)> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.to_vec()))
            .collect();
        let dispatch = |route: usize, request: &Request, _: &[String]| {
            let name = request.string("name").expect("a string");
            json_object(
                200,
                [
                    ("route", Json::from(route as i64)),
                    ("name", Json::from(name)),
                ],
            )
        };
        handle(&ROUTES, dispatch, method, target, &headers, body)
    }

    /// Each row was measured on a copy of the demo app under PHP 8.3 to 8.5 on 29 Nov 2026,
    /// where PHP 8.6's `php -S` answers each body over 8 MiB itself (P2R-712).
    #[test]
    fn a_request_is_answered_in_laravels_order() {
        let found = handled("GET", "/api/projects", &[], Some(b""));
        let body = "{\"route\":0,\"name\":\"\"}";
        assert_eq!((found.status, found.body.as_str()), (200, body));
        // The controller gets the request's input (P2R-713).
        let query = handled("GET", "/api/projects?name=a", &[], Some(b""));
        assert_eq!(query.body, "{\"route\":0,\"name\":\"a\"}");
        let json: [(&str, &[u8]); 1] = [("Content-Type", b"application/json")];
        let posted = handled("POST", "/api/projects", &json, Some(b"{\"name\":\" b \"}"));
        assert_eq!(posted.body, "{\"route\":1,\"name\":\"b\"}");
        let json = [
            ("Cache-Control", "no-cache, private"),
            ("Content-Type", "application/json"),
        ];
        let cors = ("Access-Control-Allow-Origin", "*");
        assert_eq!(found.headers, bytes([json[0], json[1], cors]));
        let head = handled("HEAD", "/api/projects", &[], Some(b""));
        assert_eq!((head.status, head.body.as_str()), (200, ""));
        assert_eq!(head.headers, found.headers);
        let missing = handled("HEAD", "/api/none", &[], Some(b""));
        assert_eq!((missing.status, missing.body.as_str()), (404, ""));
        assert_eq!(missing.headers, bytes([json[0], json[1], cors]));
        let too_large = "{\n    \"message\": \"The POST data is too large.\"\n}";
        for (method, target) in [("POST", "/api/projects"), ("GET", "/api/none")] {
            let answer = handled(method, target, &[], None);
            assert_eq!((answer.status, answer.body.as_str()), (413, too_large));
            assert_eq!(answer.headers, bytes([json[0], json[1], cors]));
        }
        let outside = handled("POST", "/none", &[], None);
        assert_eq!((outside.status, outside.headers), (413, bytes(json)));
        let options = handled("OPTIONS", "/api/projects", &[], None);
        let vary = ("Vary", "Access-Control-Request-Method");
        assert_eq!(options.headers, bytes([json[0], json[1], vary, cors]));
        let malformed = handled("POST", "/api/%FF", &[], None);
        assert_eq!(
            (malformed.status, malformed.body.as_str()),
            (400, "{\n    \"message\": \"Malformed URL.\"\n}")
        );
        let asked: [(&str, &[u8]); 2] = [
            ("access-control-request-method", b"post"),
            ("access-control-request-headers", b"X-\xe9"),
        ];
        let preflight = handled("OPTIONS", "/api/projects", &asked, None);
        assert_eq!(preflight.status, 204);
        let allowed = preflight
            .headers
            .iter()
            .find(|(name, _)| *name == "Access-Control-Allow-Headers");
        assert_eq!(
            allowed.map(|(_, value)| value.as_slice()),
            Some(b"X-\xe9".as_slice())
        );
    }

    /// Laravel answers an uncaught error with 500 under `APP_DEBUG=false` and serves the
    /// next request, measured on PHP 8.3 to 8.6 on 29 Nov 2026 (P2R-712).
    #[test]
    fn a_panic_of_the_app_answers_500() {
        let broken = |_: usize, _: &Request, _: &[String]| -> Response { panic!("a broken store") };
        let answer = handle(&ROUTES, broken, "GET", "/api/projects", &[], Some(b""));
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (500, "{\n    \"message\": \"Server Error\"\n}")
        );
        assert_eq!(
            answer.headers,
            bytes([
                ("Cache-Control", "no-cache, private"),
                ("Content-Type", "application/json"),
                ("Access-Control-Allow-Origin", "*"),
            ])
        );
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

    /// P2R-706 and P2R-711: each statement's entry under `api`, and what dispatch reads.
    #[test]
    fn the_route_table_keeps_each_route_in_order() {
        let source = "<?php\n\nuse App\\Http\\Controllers\\TaskController;\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/projects', [\\App\\Http\\Controllers\\ProjectController::class, 'index']);\nRoute::patch('/tasks/{task}', [TaskController::class, 'update'],);\n";
        let file = super::ReadFile {
            shown: "routes/api.php".to_owned(),
            name: "routes/api.php".to_owned(),
            source: source.as_bytes().to_vec(),
        };
        let table = super::route_table(file).unwrap_or_else(|lines| panic!("{lines}"));
        assert!(
            table
                .text
                .contains("pub const ROUTES: [(&str, &str, &str, &str); 2] = [")
        );
        assert!(table.text.contains("    (\"PATCH\", \"api/tasks/{task}\", \"app\\\\http\\\\controllers\\\\taskcontroller\", \"update\"),"), "{}", table.text);
        let read: Vec<(&str, &str, &[String])> = table
            .routes
            .iter()
            .map(|route| {
                let parameters = route.parameters.as_slice();
                (route.class.as_str(), route.method.as_str(), parameters)
            })
            .collect();
        let task = ["task".to_owned()];
        assert_eq!(
            read,
            [
                (
                    "app\\http\\controllers\\projectcontroller",
                    "index",
                    &[][..]
                ),
                (
                    "app\\http\\controllers\\taskcontroller",
                    "update",
                    &task[..]
                ),
            ]
        );
        let stops = table.stops(&[1]);
        assert!(
            stops.starts_with("routes/api.php:7:31: this route converts only"),
            "{stops}"
        );
        let call = |text: &str, request: bool| super::RouteCall {
            text: text.to_owned(),
            request,
            parameters: false,
        };
        let calls = [call("a()", false), call("b(request)", true)];
        let module = table.with_dispatch(&calls, &["m::A".to_owned(), "m::B".to_owned()]);
        assert!(
            module.contains("        0 => a(),\n        1 => b(request),\n"),
            "{module}"
        );
        // A parameter that no route reads keeps rustc quiet (P2R-50).
        assert!(
            module.contains("request: &crate::php2rust::http::Request, _parameters: &[String])"),
            "{module}"
        );
        // The last middleware sets its headers first (P2R-717).
        assert!(
            module.contains(
                "    let answer = m::B::after(answer);\n    let answer = m::A::after(answer);\n"
            ),
            "{module}"
        );
    }

    /// Symfony's `HeaderBag::set` and PHP's `header()`, measured with the demo's middleware
    /// on PHP 8.3 to 8.6 on 29 Nov 2026 (P2R-717).
    #[test]
    fn a_header_is_set_and_sent_as_php_sends_it() {
        let mut answer = json_object(200, [("a", Json::from(1))]);
        answer.set("x-demo-app", b"one".to_vec());
        answer.set("X-Demo-App", b"two".to_vec());
        answer.set("cache-control", b"no-store".to_vec());
        assert_eq!(
            answer.headers,
            bytes([
                ("cache-control", "no-store"),
                ("Content-Type", "application/json"),
                ("X-Demo-App", "two"),
            ])
        );
        let dispatch = |_: usize, _: &Request, _: &[String]| {
            let mut answer = json_object(200, [("a", Json::from(1))]);
            answer.set("X-Demo-App", b"  pad \t ".to_vec());
            answer.set("X-Bad", b"a\x01b".to_vec());
            answer
        };
        let routes = [("GET", "api/a", "", "a")];
        let sent = handle(&routes, dispatch, "GET", "/api/a", &[], Some(b""));
        assert_eq!(
            sent.headers,
            bytes([
                ("Cache-Control", "no-cache, private"),
                ("Content-Type", "application/json"),
                ("X-Demo-App", "  pad"),
                ("Access-Control-Allow-Origin", "*"),
            ])
        );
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

    use super::http::{
        Input, Json, Request, ServerError, decode_json, encode, float_string, json_object,
        json_response, parse_str,
    };

    /// The answers of the demo app's `JsonResponse` and resources, as measured (P2R-709).
    #[test]
    fn answers_are_encoded_as_json_encode_writes_them() {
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
            bytes([
                ("Cache-Control", "no-cache, private"),
                ("Content-Type", "application/json"),
            ])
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

    fn json(body: &str) -> Request {
        Request::new("POST", "/api/reads", "application/json", body.as_bytes())
    }

    /// The typed reads of one JSON value under `v`: has, string, integer (8.3 and 8.4),
    /// boolean.
    fn reads(
        value: &str,
    ) -> (
        bool,
        Result<String, ServerError>,
        Result<i64, ServerError>,
        bool,
    ) {
        let request = json(&format!("{{\"v\":{value}}}"));
        (
            request.has("v"),
            request.string("v"),
            request.integer("v", false),
            request.boolean("v"),
        )
    }

    /// Each row was measured with a probe route on a copy of the demo app under PHP 8.5.13
    /// on 28 Nov 2026 (P2R-708).
    #[test]
    fn typed_reads_give_what_laravel_gave() {
        let s = |text: &str| Ok(text.to_owned());
        for (value, string, integer, boolean) in [
            ("\"5\"", s("5"), Ok(5), false),
            ("\" 5 \"", s("5"), Ok(5), false),
            ("\"5abc\"", s("5abc"), Ok(5), false),
            ("\"abc\"", s("abc"), Ok(0), false),
            ("\"\"", s(""), Ok(0), false),
            ("\"  \"", s(""), Ok(0), false),
            ("true", s("1"), Ok(1), true),
            ("false", s(""), Ok(0), false),
            ("null", s(""), Ok(0), false),
            ("5", s("5"), Ok(5), false),
            ("0", s("0"), Ok(0), false),
            ("5.7", s("5.7"), Ok(5), false),
            ("-3", s("-3"), Ok(-3), false),
            ("\"yes\"", s("yes"), Ok(0), true),
            ("\"on\"", s("on"), Ok(0), true),
            ("\"no\"", s("no"), Ok(0), false),
            ("\"1\"", s("1"), Ok(1), true),
            ("\"true\"", s("true"), Ok(0), true),
            ("\"\u{e9}\"", s("\u{e9}"), Ok(0), false),
            (
                "9223372036854775807",
                s("9223372036854775807"),
                Ok(i64::MAX),
                false,
            ),
            ("1e3", s("1000"), Ok(1000), false),
        ] {
            assert_eq!(reads(value), (true, string, integer, boolean), "{value}");
        }
        for value in ["[1,2]", "{\"a\":1}"] {
            assert_eq!(reads(value).1, Err(ServerError), "{value}");
        }
        let missing = json("{}");
        assert_eq!(
            (
                missing.has("v"),
                missing.string("v"),
                missing.integer("v", true)
            ),
            (false, Ok(String::new()), Ok(0))
        );
    }

    /// PHP 8.3 and 8.4 wrap a float outside the int range; 8.5 and 8.6 answer 500.
    #[test]
    fn an_integer_read_of_a_large_float_depends_on_the_version() {
        let big = json("{\"v\":9223372036854775808,\"w\":1e20}");
        assert_eq!(big.integer("v", false), Ok(i64::MIN));
        assert_eq!(big.integer("w", false), Ok(7_766_279_631_452_241_920));
        assert_eq!(big.integer("v", true), Err(ServerError));
        assert_eq!(big.string("v"), Ok("9.2233720368548E+18".to_owned()));
        assert_eq!(big.string("w"), Ok("1.0E+20".to_owned()));
    }

    #[test]
    fn floats_are_written_as_php_casts_them() {
        for (value, text) in [
            (1e13, "10000000000000"),
            (1e14, "1.0E+14"),
            (99_999_999_999_999.0, "99999999999999"),
            (123_456_789_012_345.0, "1.2345678901234E+14"),
            (0.0001, "0.0001"),
            (0.00001, "1.0E-5"),
            (1.5e-5, "1.5E-5"),
            (-0.0, "-0"),
            (0.1 + 0.2, "0.3"),
            (1.0 / 3.0, "0.33333333333333"),
            (5.0, "5"),
            (2.5, "2.5"),
            (1e100, "1.0E+100"),
            (9_007_199_254_740_993.0, "9.007199254741E+15"),
            (0.000_123_456_789_012_345, "0.00012345678901234"),
        ] {
            assert_eq!(float_string(value), text, "{value}");
        }
    }

    /// The input after Laravel's middleware, as the probe route's `$request->all()` gave it.
    #[test]
    fn input_is_read_and_cleaned_as_laravel_reads_it() {
        // The query ends at a fragment, as PHP 8.3 to 8.6 read it on the probe route.
        for (target, x) in [
            ("/x?x=1", Some("1")),
            ("/x#frag?x=1", None),
            ("/x?x=1#frag", Some("1")),
            ("/x?#x=1", None),
            ("/x?x=1?y=2", Some("1?y=2")),
            ("/x?x=1%23frag", Some("1#frag")),
            ("http://x/x?x=1#frag", Some("1")),
        ] {
            let request = Request::new("GET", target, "", b"");
            let read = request.has("x").then(|| request.string("x"));
            assert_eq!(read, x.map(|x| Ok(x.to_owned())), "{target}");
        }
        let text = |text: &str| Input::Text(text.to_owned());
        let form = |body: &str| {
            Request::new(
                "POST",
                "/x",
                "application/x-www-form-urlencoded",
                body.as_bytes(),
            )
        };
        let request = form("a.b=1&c+d=2&e[f]=3&e[g]=4&h[]=5&h[]=6&i=7&i=8&j&k=&%20l=9");
        assert_eq!(request.string("a_b"), Ok("1".to_owned()));
        assert_eq!(request.string("c_d"), Ok("2".to_owned()));
        assert_eq!(request.string("i"), Ok("8".to_owned()));
        assert!(request.has("j") && request.has("k") && request.has("l"));
        assert_eq!(request.string("e"), Err(ServerError));
        assert_eq!(request.integer("h", false), Ok(1));
        assert_eq!(
            parse_str(b"e[f]=3&e[g]=4&h[]=5&h[]=6"),
            vec![
                (
                    "e".to_owned(),
                    Input::Array(vec![
                        ("f".to_owned(), text("3")),
                        ("g".to_owned(), text("4"))
                    ])
                ),
                (
                    "h".to_owned(),
                    Input::Array(vec![
                        ("0".to_owned(), text("5")),
                        ("1".to_owned(), text("6"))
                    ])
                ),
            ]
        );
        let request = form("password=%20x%20&name=%20y%20");
        assert_eq!(request.string("password"), Ok(" x ".to_owned()));
        assert_eq!(request.string("name"), Ok("y".to_owned()));
        let request = form("u=%C2%A0x%E2%80%83&w=%E2%80%8Bq%EF%BB%BF&z=%E3%80%80r");
        for (key, value) in [("u", "x"), ("w", "q"), ("z", "r")] {
            assert_eq!(request.string(key), Ok(value.to_owned()), "{key}");
        }
        // PHP's `\s` with `u` also takes NEL, U+1680, U+2028, U+2029 and a form feed.
        let request = form("a=%C2%85x&b=%E1%9A%80x&c=%E2%80%A8x&d=%E2%80%A9x&e=%0Cx&f=%C2%85");
        for key in ["a", "b", "c", "d", "e"] {
            assert_eq!(request.string(key), Ok("x".to_owned()), "{key}");
        }
        assert!(request.has("f") && request.string("f") == Ok(String::new()));
        // PHP's caps, as measured: 1000 pairs, and a key nested 64 levels deep but not 65.
        let many: Vec<String> = (0..1001).map(|at| format!("k{at}={at}")).collect();
        let request = form(&many.join("&"));
        assert!(request.has("k999") && !request.has("k1000"));
        let deep = |name: &str, levels: usize| format!("{name}{}=1", "[x]".repeat(levels));
        let request = form(&format!("{}&{}&c=3", deep("a", 64), deep("b", 65)));
        assert!(request.has("a") && !request.has("b") && request.has("c"));
        let get = Request::new("GET", "/x?a.b=1&q=%20s%20", "", b"");
        assert_eq!(get.string("q"), Ok("s".to_owned()));
        let both = Request::new(
            "POST",
            "/x?q=query&r=2",
            "application/json",
            b"{\"q\":\"body\"}",
        );
        assert_eq!(
            (both.string("q"), both.string("r")),
            (Ok("body".to_owned()), Ok("2".to_owned()))
        );
        let patch = Request::new(
            "PATCH",
            "/x",
            "application/x-www-form-urlencoded",
            b"q=%20p%20",
        );
        assert_eq!(patch.string("q"), Ok("p".to_owned()));
        for body in ["5", "[1,2]"] {
            assert!(json(body).has("0"), "{body}");
        }
        for body in ["null", "   ", "{\"s\":\"\\ud800\"}", "{v:"] {
            assert!(!json(body).has("s") && !json(body).has("v"), "{body}");
        }
        let nested = json("{\"a\":1,\"a\":2,\"b\":{\"c\":\" d \",\"e\":\"\"}}");
        assert_eq!(nested.integer("a", false), Ok(2));
        assert_eq!(
            decode_json("{\"big\":12345678901234567890,\"neg0\":-0,\"e\":1E2}"),
            Some(Input::Array(vec![
                ("big".to_owned(), Input::Float(12_345_678_901_234_567_890.0)),
                ("neg0".to_owned(), Input::Int(0)),
                ("e".to_owned(), Input::Float(100.0)),
            ]))
        );
        assert!(
            Request::new(
                "POST",
                "/x",
                "application/json; charset=utf-8",
                b"{\"a\":1}"
            )
            .has("a")
        );
        assert!(Request::new("POST", "/x", "application/vnd.api+json", b"{\"a\":1}").has("a"));
        assert!(!Request::new("POST", "/x", "", b"{\"a\":1}").has("a"));
    }

    /// A multipart body, as curl's `-F` sent it and the probe route's `$request->all()` and
    /// reads gave it (P2R-708).
    #[test]
    fn multipart_fields_read_like_a_form_and_files_count_for_has() {
        let body = |parts: &[(&str, &str, Option<&str>)]| {
            let mut text = String::new();
            for (name, value, file) in parts {
                let file = file.map_or(String::new(), |file| format!("; filename=\"{file}\""));
                text.push_str(&format!(
                    "--XX\r\nContent-Disposition: form-data; name=\"{name}\"{file}\r\nContent-Type: text/plain\r\n\r\n{value}\r\n"
                ));
            }
            text.push_str("--XX--\r\n");
            text
        };
        let send = |parts: &[(&str, &str, Option<&str>)], target: &str| {
            Request::new(
                "POST",
                target,
                "multipart/form-data; boundary=XX",
                body(parts).as_bytes(),
            )
        };
        let fields = send(
            &[
                ("v", " 5 ", None),
                ("a[b]", "x", None),
                ("a[c]", "y", None),
                ("e", "", None),
            ],
            "/x",
        );
        assert_eq!(fields.string("v"), Ok("5".to_owned()));
        assert_eq!(fields.integer("v", false), Ok(5));
        assert!(fields.has("e") && fields.string("e") == Ok(String::new()));
        assert_eq!(
            fields.string("a"),
            Err(ServerError),
            "a nested key is an array"
        );
        let file = send(&[("v", "hello", Some("up.txt"))], "/x");
        assert!(file.has("v"));
        assert_eq!(
            (
                file.string("v"),
                file.integer("v", false),
                file.boolean("v")
            ),
            (Ok(String::new()), Ok(0), false)
        );
        let over_query = send(&[("v", "body", None)], "/x?v=query&w=2");
        assert_eq!(over_query.string("v"), Ok("body".to_owned()));
        assert_eq!(over_query.string("w"), Ok("2".to_owned()));
    }

    /// Raw multipart bodies, as PHP parsed them on the probe route (P2R-708).
    #[test]
    fn raw_multipart_bodies_parse_as_php_parses_them() {
        let send = |content_type: &str, body: &[u8]| Request::new("POST", "/x", content_type, body);
        let raw = |body: &[u8]| send("multipart/form-data; boundary=XX", body);
        let field = |request: &Request, key: &str| request.string(key).unwrap_or_default();
        let part = |disposition: &str, content: &str| {
            format!("--XX\r\nContent-Disposition: {disposition}\r\n\r\n{content}\r\n")
        };
        let body = |parts: &[String]| format!("{}--XX--\r\n", parts.concat());
        let request = raw(body(&[part("form-data; name=\"a\"", "x--XXy")]).as_bytes());
        assert_eq!(field(&request, "a"), "x--XXy");
        let request = raw(body(&[part("form-data; name=\"a\"", "x\r\n--XXjunk\r\ny")]).as_bytes());
        assert_eq!(field(&request, "a"), "x");
        let request = raw(b"--XX\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n1\r\n--XX\r\nContent-Disposition: form-data; name=\"b\"\r\n\r\n2");
        assert_eq!(
            (field(&request, "a"), field(&request, "b")),
            ("1".to_owned(), "2".to_owned())
        );
        let request = raw(b"--XX\nContent-Disposition: form-data; name=\"a\"\n\n1\n--XX--\n");
        assert_eq!(field(&request, "a"), "1");
        for (disposition, key) in [
            ("form-data; name=\"a;b\"", "a;b"),
            ("form-data; name=\"a\\\"b\"", "a\"b"),
            ("form-data; name=\"a\"; name=\"b\"", "b"),
            ("form-data; name=a", "a"),
        ] {
            let request = raw(body(&[part(disposition, "1")]).as_bytes());
            assert_eq!(field(&request, key), "1", "{disposition}");
        }
        let request =
            raw(body(&[part("form-data; filename=\"f.txt\"; name=\"a\"", "1")]).as_bytes());
        assert!(request.has("a") && field(&request, "a").is_empty());
        let request = raw(body(&[part("form-data; name=\"a\"; filename=\"\"", "")]).as_bytes());
        assert!(!request.has("a"));
        let request =
            raw(b"--XX  \r\nContent-Disposition: form-data; name=\"a\"\r\n\r\n1\r\n--XX--");
        assert!(!request.has("a"));
        let request = raw(format!(
            "preamble\r\n{}",
            body(&[part("form-data; name=\"a\"", "1")])
        )
        .as_bytes());
        assert_eq!(field(&request, "a"), "1");
        let request = raw(b"--XX\r\nContent-Type: text/plain\r\n\r\n1\r\n--XX--\r\n");
        assert!(!request.has("a"));
        let request = send(
            "multipart/form-data; boundary=\"XX\"",
            body(&[part("form-data; name=\"a\"", "1")]).as_bytes(),
        );
        assert_eq!(field(&request, "a"), "1");
        for (disposition, key) in [
            ("form-data; name='a'", "a"),
            ("form-data; name='a\"b;c'", "a\"b;c"),
            ("form-data; name='a\\'b'", "a'b"),
            ("form-data; name=\"a\\\\b\"", "a\\b"),
            ("form-data; name=\"a\\nb\"", "a\\nb"),
            ("form-data; name=a b", "a"),
            ("form-data; NAME=\"a\"", "a"),
            ("attachment; name=\"a\"", "a"),
            ("form-data; name=\"a", "a"),
            ("form-data; name=a\\\\b", "a\\b"),
            ("form-data; name=a\\nb", "a\\nb"),
            ("form-data; name=a\"b;c\"", "a\"b;c\""),
            ("form-data; name=\"a\"b", "a"),
            ("form-data; name= \"a\"", "a"),
            ("form-data;name=\"a\"", "a"),
            ("form-data;\r\n name=\"a\"", "a"),
            ("form-data;\r\n\tname=\"a\"", "a"),
            ("form-data;\r\nname=\"a\"", "a"),
            ("form-data;\r\n name=\"a:b\"", "a:b"),
            (
                "form-data; name=\"a\"\r\nContent-Disposition: form-data; name=\"b\"",
                "a",
            ),
        ] {
            let request = raw(body(&[part(disposition, "1")]).as_bytes());
            assert_eq!(field(&request, key), "1", "{disposition}");
        }
        for (content_type, read) in [
            ("multipart/form-data; boundary='XX'", false),
            ("multipart/form-data; boundary=XX; charset=utf-8", true),
            ("multipart/form-data; boundary=XX, x", true),
            ("multipart/form-data; BOUNDARY=XX", true),
            ("multipart/form-data; boundary=YY; boundary=XX", false),
            ("multipart/form-data; boundary=XX; boundary=YY", true),
            ("multipart/form-data; boundary=XX y", false),
            ("multipart/form-data", false),
        ] {
            let request = send(
                content_type,
                body(&[part("form-data; name=\"a\"", "1")]).as_bytes(),
            );
            assert_eq!(request.has("a"), read, "{content_type}");
        }
        let named = part("form-data; name=\"a\"", "1");
        let request = raw(body(&[named.replace("--XX\r\n", "--XX\r\njunk\r\n")]).as_bytes());
        assert_eq!(field(&request, "a"), "1");
        // PHP reads a part after the closing line too.
        let request = raw(format!("--XX--\r\n{}", body(&[named])).as_bytes());
        assert_eq!(field(&request, "a"), "1");
    }

    /// PHP's limits on a multipart body at their defaults, as PHP 8.3 to 8.6 applied them
    /// on the probe route (P2R-708).
    #[test]
    fn multipart_limits_skip_or_end_as_in_php() {
        let raw = |parts: &[String]| {
            let body = format!("{}--XX--\r\n", parts.concat());
            let content_type = "multipart/form-data; boundary=XX";
            Request::new("POST", "/x", content_type, body.as_bytes())
        };
        let part = |disposition: &str| {
            format!("--XX\r\nContent-Disposition: form-data{disposition}\r\n\r\n1\r\n")
        };
        let field = |name: &str| part(&format!("; name=\"{name}\""));
        let upload =
            |name: &str, file: &str| part(&format!("; name=\"{name}\"; filename=\"{file}\""));
        let fields = |count: usize| (0..count).map(|at| field(&format!("k{at}")));
        let files = |count: usize, file: &str| -> Vec<String> {
            (0..count)
                .map(|at| upload(&format!("f{at}"), file))
                .collect()
        };
        // The 21st file and the 1001st field are skipped, and the reading goes on.
        let request = raw(&[files(21, "x"), vec![field("after")]].concat());
        assert!(request.has("f19") && !request.has("f20") && request.has("after"));
        let request = raw(&fields(1001).chain([upload("f", "x")]).collect::<Vec<_>>());
        assert!(request.has("k999") && !request.has("k1000") && request.has("f"));
        // The reading ends after 1020 parts; a skipped file and an empty file name count.
        for file in ["x", ""] {
            let request = raw(&files(30, file)
                .into_iter()
                .chain(fields(1000))
                .collect::<Vec<_>>());
            assert!(request.has("k989") && !request.has("k990"), "{file}");
        }
        // A part without a `Content-Disposition` does not count.
        let bare = "--XX\r\nX: y\r\n\r\n1\r\n".to_owned();
        let request = raw(&[vec![bare; 1100], vec![field("b")]].concat());
        assert!(request.has("b"));
        // An empty file name is no upload; a file of an empty name is one.
        let request = raw(&[files(21, ""), vec![upload("g", "x")]].concat());
        assert!(request.has("g") && !request.has("f0"));
        let request = raw(&[vec![upload("", "x"); 20], vec![upload("g", "x")]].concat());
        assert!(!request.has("g"));
        // A part with neither a name nor a file name ends the reading.
        for disposition in ["", "; name", "; name =\"c\""] {
            let request = raw(&[field("a"), part(disposition), field("b")]);
            assert!(request.has("a") && !request.has("b"), "{disposition}");
        }
        // A space before the colon is another header, so the part is skipped.
        let spaced = field("a").replace("Disposition:", "Disposition :");
        let request = raw(&[spaced, field("b")]);
        assert!(!request.has("a") && request.has("b"));
        // A file without a name takes the next number, an empty file name included.
        let nameless = part("; filename=\"x\"");
        let request = raw(&[nameless.clone(), upload("f", "x"), nameless.clone()]);
        assert!(request.has("0") && request.has("f") && request.has("1") && !request.has("2"));
        let request = raw(&[part("; filename=\"\""), nameless]);
        assert!(!request.has("0") && request.has("1"));
    }

    use super::http::{Rule, validate};

    /// The answer of `validate` for a JSON `body`: `ok`, or the 422's body.
    fn validated(rules: &[(&str, &[Rule])], body: &str) -> String {
        let request = Request::new("POST", "/api/x", "application/json", body.as_bytes());
        match validate(&request, rules) {
            Ok(()) => "ok".to_owned(),
            Err(answer) => {
                assert_eq!(answer.status, 422, "{body}");
                assert_eq!(
                    answer.headers,
                    bytes([
                        ("Cache-Control", "no-cache, private"),
                        ("Content-Type", "application/json"),
                    ])
                );
                answer.body
            }
        }
    }

    const PROJECT: [(&str, &[Rule]); 2] = [
        ("name", &[Rule::Required, Rule::String, Rule::Max(40)]),
        ("budget", &[Rule::Required, Rule::Integer, Rule::Min(0)]),
    ];
    const TASK: [(&str, &[Rule]); 2] = [
        ("title", &[Rule::Required, Rule::String, Rule::Max(80)]),
        ("hours", &[Rule::Nullable, Rule::Integer, Rule::Min(1)]),
    ];
    const PROBE: [(&str, &[Rule]); 6] = [
        ("short_name", &[Rule::String, Rule::Min(3)]),
        ("b", &[Rule::Integer, Rule::Max(5)]),
        ("c", &[Rule::Nullable, Rule::String]),
        ("d", &[Rule::Required]),
        ("e", &[Rule::Integer]),
        ("f", &[Rule::Min(2), Rule::Max(3)]),
    ];

    /// Each row is the 422 that the demo app's form requests and a probe form request gave
    /// under `php -S` on PHP 8.3 to 8.6 on 29 Nov 2026 (P2R-715).
    #[test]
    fn validation_answers_as_laravel_answered() {
        let required = |key: &str| format!("The {key} field is required.");
        let one = |message: &str, key: &str| {
            format!("{{\"message\":\"{message}\",\"errors\":{{\"{key}\":[\"{message}\"]}}}}")
        };
        for body in [
            r#"{"name":"a","budget":5}"#,
            r#"{"name":"a","budget":true}"#,
        ] {
            assert_eq!(validated(&PROJECT, body), "ok", "{body}");
        }
        for budget in ["1.0", "\" 7 \"", "\"-0\"", "\"+5\"", "1e3", "0"] {
            let body = format!(r#"{{"name":"{}","budget":{budget}}}"#, "x".repeat(40));
            assert_eq!(validated(&PROJECT, &body), "ok", "{body}");
        }
        let body = format!(r#"{{"name":"{}","budget":1}}"#, "\u{e9}".repeat(40));
        assert_eq!(validated(&PROJECT, &body), "ok");
        assert_eq!(
            validated(&PROJECT, "{}"),
            r#"{"message":"The name field is required. (and 1 more error)","errors":{"name":["The name field is required."],"budget":["The budget field is required."]}}"#
        );
        for body in [r#"{"name":"","budget":5}"#, r#"{"name":"  ","budget":1}"#] {
            assert_eq!(validated(&PROJECT, body), one(&required("name"), "name"));
        }
        let string = "The name field must be a string.";
        for name in [
            "5",
            "true",
            "{\"x\":1}",
            "12345678901234567890123456789012345678901",
        ] {
            let body = format!(r#"{{"name":{name},"budget":"5"}}"#);
            assert_eq!(validated(&PROJECT, &body), one(string, "name"), "{body}");
        }
        let integer = "The budget field must be an integer.";
        for budget in [
            "\"abc\"",
            "5.5",
            "\"1e3\"",
            "\"0x1A\"",
            "9223372036854775808",
            "\"9223372036854775808\"",
            "false",
            "\"05\"",
            "\"5.0\"",
        ] {
            let body = format!(r#"{{"name":"a","budget":{budget}}}"#);
            assert_eq!(validated(&PROJECT, &body), one(integer, "budget"), "{body}");
        }
        for budget in ["{}", "[]", "\"  \""] {
            let body = format!(r#"{{"name":"a","budget":{budget}}}"#);
            assert_eq!(
                validated(&PROJECT, &body),
                one(&required("budget"), "budget")
            );
        }
        let least = "The budget field must be at least 0.";
        for budget in ["-5", "\"-5\""] {
            let body = format!(r#"{{"name":"a","budget":{budget}}}"#);
            assert_eq!(validated(&PROJECT, &body), one(least, "budget"), "{body}");
        }
        for budget in ["-1.5", "\"-1e3\""] {
            let body = format!(r#"{{"name":"a","budget":{budget}}}"#);
            assert_eq!(
                validated(&PROJECT, &body),
                format!(
                    r#"{{"message":"{integer} (and 1 more error)","errors":{{"budget":["{integer}","{least}"]}}}}"#
                ),
                "{body}"
            );
        }
        let greater = "The name field must not be greater than 40 characters.";
        let body = format!(r#"{{"name":"{}","budget":1}}"#, "\u{e9}".repeat(41));
        assert_eq!(validated(&PROJECT, &body), one(greater, "name"));
        let body = format!(r#"{{"name":"{}","budget":1}}"#, "1".repeat(41));
        assert_eq!(validated(&PROJECT, &body), one(greater, "name"));
        let items = format!("[{}]", vec!["\"a\""; 41].join(","));
        assert_eq!(
            validated(&PROJECT, &format!(r#"{{"name":{items},"budget":[]}}"#)),
            format!(
                r#"{{"message":"{string} (and 2 more errors)","errors":{{"name":["{string}","{greater}"],"budget":["The budget field is required."]}}}}"#
            )
        );
        let items = format!("[{}]", vec!["\"a\""; 40].join(","));
        let body = format!(r#"{{"name":{items},"budget":1}}"#);
        assert_eq!(validated(&PROJECT, &body), one(string, "name"));
        for body in [
            r#"{"title":"t","hours":null}"#,
            r#"{"title":"t","hours":"1"}"#,
            r#"{"title":"t","hours":""}"#,
            r#"{"title":"t"}"#,
        ] {
            assert_eq!(validated(&TASK, body), "ok", "{body}");
        }
        let hours = "The hours field must be an integer.";
        let at_least = "The hours field must be at least 1.";
        for hours_value in ["[]", "{}"] {
            let body = format!(r#"{{"title":"t","hours":{hours_value}}}"#);
            assert_eq!(
                validated(&TASK, &body),
                format!(
                    r#"{{"message":"{hours} (and 1 more error)","errors":{{"hours":["{hours}","{at_least}"]}}}}"#
                )
            );
        }
        for hours_value in ["[1,2]", "1.5", "\"abc\""] {
            let body = format!(r#"{{"title":"t","hours":{hours_value}}}"#);
            assert_eq!(validated(&TASK, &body), one(hours, "hours"), "{body}");
        }
        for hours_value in ["0", "-3"] {
            let body = format!(r#"{{"title":"t","hours":{hours_value}}}"#);
            assert_eq!(validated(&TASK, &body), one(at_least, "hours"), "{body}");
        }
        assert_eq!(
            validated(&TASK, r#"{"hours":0}"#),
            format!(
                r#"{{"message":"The title field is required. (and 1 more error)","errors":{{"title":["The title field is required."],"hours":["{at_least}"]}}}}"#
            )
        );
        let title = "The title field must not be greater than 80 characters.";
        let body = format!(r#"{{"title":"{}","hours":"x"}}"#, "x".repeat(81));
        assert_eq!(
            validated(&TASK, &body),
            format!(
                r#"{{"message":"{title} (and 1 more error)","errors":{{"title":["{title}"],"hours":["{hours}"]}}}}"#
            )
        );
        for body in [
            r#"{"d":1}"#,
            r#"{"d":1,"f":1.5}"#,
            r#"{"d":0}"#,
            r#"{"d":false}"#,
            r#"{"d":"0"}"#,
            r#"{"d":[null]}"#,
            r#"{"d":1,"e":true}"#,
        ] {
            assert_eq!(validated(&PROBE, body), "ok", "{body}");
        }
        assert_eq!(validated(&PROBE, r#"{"d":[]}"#), one(&required("d"), "d"));
        assert_eq!(
            validated(
                &PROBE,
                r#"{"d":1,"short_name":"ab","b":6,"c":null,"e":null}"#
            ),
            r#"{"message":"The short name field must be at least 3 characters. (and 2 more errors)","errors":{"short_name":["The short name field must be at least 3 characters."],"b":["The b field must not be greater than 5."],"e":["The e field must be an integer."]}}"#
        );
        assert_eq!(
            validated(&PROBE, r#"{"d":1,"short_name":"abc","b":5,"c":5,"e":"x"}"#),
            r#"{"message":"The c field must be a string. (and 1 more error)","errors":{"c":["The c field must be a string."],"e":["The e field must be an integer."]}}"#
        );
        assert_eq!(
            validated(&PROBE, r#"{"d":1,"short_name":12,"b":"6","e":1.0}"#),
            r#"{"message":"The short name field must be a string. (and 2 more errors)","errors":{"short_name":["The short name field must be a string.","The short name field must be at least 3 characters."],"b":["The b field must not be greater than 5."]}}"#
        );
        assert_eq!(
            validated(
                &PROBE,
                r#"{"d":1,"short_name":["a","b"],"b":[1,2,3,4,5,6]}"#
            ),
            r#"{"message":"The short name field must be a string. (and 3 more errors)","errors":{"short_name":["The short name field must be a string.","The short name field must be at least 3 characters."],"b":["The b field must be an integer.","The b field must not be greater than 5."]}}"#
        );
        let least_f = "The f field must be at least 2 characters.";
        for f in ["\"a\"", "5", "[1]", "true", "null"] {
            let body = format!(r#"{{"d":1,"f":{f}}}"#);
            assert_eq!(validated(&PROBE, &body), one(least_f, "f"), "{body}");
        }
        let body = r#"{"d":1,"f":"abcd"}"#;
        assert_eq!(
            validated(&PROBE, body),
            one("The f field must not be greater than 3 characters.", "f")
        );
        assert_eq!(
            validated(&PROBE, r#"{"d":1,"short_name":null}"#),
            r#"{"message":"The short name field must be a string. (and 1 more error)","errors":{"short_name":["The short name field must be a string.","The short name field must be at least 3 characters."]}}"#
        );
    }
}
