//! The web routes of a site app through Laravel 13's `web` group: the router, the encrypted
//! cookies, the database session, the request-forgery check and the error pages, as
//! measured under `php -S` (P2R-722 to P2R-726).

use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};

use crate::php2rust::http::{self, Input, Response};
use crate::php2rust::{database, routes, views};

/// The methods of `Route::any`, in the order of Laravel's `Router::$verbs`.
const VERBS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// The session's lifetime in minutes, Laravel's default (P2R-723).
const LIFETIME_MINUTES: u64 = 120;

/// The values of the site's app and session config, and the PHP helpers that give them
/// (P2R-751).
pub mod setting {
/// A config value as PHP holds it (P2R-751).
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
    List(Vec<Value>),
}

impl Value {
    /// The value as the start line shows it (P2R-752).
    pub(super) fn shown(&self) -> String {
        match self {
            Value::Null => "null".to_owned(),
            Value::Bool(value) => value.to_string(),
            Value::Int(value) => value.to_string(),
            Value::Text(text) => format!("'{text}'"),
            Value::List(items) => {
                let items: Vec<String> = items.iter().map(Value::shown).collect();
                format!("[{}]", items.join(", "))
            }
        }
    }
}

/// `env('<name>', <default>)` as Laravel's `Env::get` reads the process environment: the
/// default when unset, the four words in any letter case with or without parentheses, one
/// pair of matching quotes stripped, else the text (P2R-716, P2R-751).
pub fn laravel_env(
    name: &str,
    default: impl FnOnce() -> Result<Value, String>,
) -> Result<Value, String> {
    let Some(value) = std::env::var_os(name) else {
        return default();
    };
    let Some(value) = value.to_str() else {
        return Err(format!("{name} is not UTF-8 (P2R-751)"));
    };
    Ok(match value.to_ascii_lowercase().as_str() {
        "true" | "(true)" => Value::Bool(true),
        "false" | "(false)" => Value::Bool(false),
        "empty" | "(empty)" => Value::Text(String::new()),
        "null" | "(null)" => Value::Null,
        _ => {
            let bytes = value.as_bytes();
            let quoted = bytes.len() >= 2
                && matches!(bytes[0], b'"' | b'\'')
                && bytes[bytes.len() - 1] == bytes[0];
            Value::Text(if quoted {
                value[1..value.len() - 1].to_owned()
            } else {
                value.to_owned()
            })
        }
    })
}

/// `storage_path('<path>')`: the app's folder, where the server runs as `php -S` does, then
/// `storage` and the path (P2R-910).
pub fn storage_path(path: &str) -> Result<Value, String> {
    let base = std::env::current_dir().map_err(|error| error.to_string())?;
    let storage = base.join("storage");
    let full = if path.is_empty() { storage } else { storage.join(path) };
    Ok(Value::Text(full.display().to_string()))
}

/// `(string)`: an error where PHP warns (an array).
pub fn to_text(value: Value) -> Result<Value, String> {
    Ok(Value::Text(match value {
        Value::Null | Value::Bool(false) => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::Int(value) => value.to_string(),
        Value::Text(text) => text,
        Value::List(_) => return Err("a config value is an array read as a string (P2R-751)".to_owned()),
    }))
}

/// `(int)` of a value; a string other than an optional `-` and decimal digits is an error
/// (P2R-751).
pub fn to_int(value: Value) -> Result<Value, String> {
    Ok(Value::Int(match value {
        Value::Null | Value::Bool(false) => 0,
        Value::Bool(true) => 1,
        Value::Int(value) => value,
        Value::Text(text) => {
            let digits = text.strip_prefix('-').unwrap_or(&text);
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("(int) '{text}' is outside what the converted site reads (P2R-751)"));
            }
            text.parse()
                .map_err(|_| format!("(int) '{text}' is outside what the converted site reads (P2R-751)"))?
        }
        Value::List(items) => i64::from(!items.is_empty()),
    }))
}

/// `(bool)` of a value, PHP's truthiness.
pub fn to_bool(value: Value) -> Result<Value, String> {
    Ok(Value::Bool(match value {
        Value::Null => false,
        Value::Bool(value) => value,
        Value::Int(value) => value != 0,
        Value::Text(text) => !text.is_empty() && text != "0",
        Value::List(items) => !items.is_empty(),
    }))
}

/// `$a . $b`.
pub fn joined(left: Value, right: Value) -> Result<Value, String> {
    let (Value::Text(left), Value::Text(right)) = (to_text(left)?, to_text(right)?) else {
        unreachable!("to_text gives text");
    };
    Ok(Value::Text(left + &right))
}

/// The text of a value given to `Str::slug` or `Str::snake`: text of ASCII letters, digits,
/// spaces, `-` and `_` only (P2R-751).
fn helper_text(value: Value, helper: &str) -> Result<String, String> {
    match value {
        Value::Text(text)
            if text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b" -_".contains(&byte)) =>
        {
            Ok(text)
        }
        other => Err(format!(
            "Str::{helper} is given {}, outside ASCII letters, digits, spaces, - and _ (P2R-751)",
            other.shown()
        )),
    }
}

/// `Str::slug($title, $separator)` of Laravel 13 for text of ASCII letters, digits, spaces,
/// `-` and `_`, with `-` or `_` as the separator (P2R-751).
pub fn slug(value: Value, separator: &str) -> Result<Value, String> {
    let title = helper_text(value, "slug")?;
    let (separator, flip) = match separator {
        "-" => ('-', '_'),
        "_" => ('_', '-'),
        other => return Err(format!("Str::slug with the separator '{other}' is outside what the converted site reads (P2R-751)")),
    };
    // The flipped separator becomes the separator, the text goes to lower case, and each
    // run of separators and spaces becomes one separator, trimmed at both ends.
    let mut out = String::new();
    for c in title.to_ascii_lowercase().chars() {
        let c = if c == flip { separator } else { c };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(separator) {
            out.push(separator);
        }
    }
    Ok(Value::Text(out.trim_matches(separator).to_owned()))
}

/// `Str::snake($value)` of Laravel 13 for text of ASCII letters, digits, spaces, `-` and
/// `_` (P2R-751).
pub fn snake(value: Value) -> Result<Value, String> {
    let text = helper_text(value, "snake")?;
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return Ok(Value::Text(text));
    }
    // `ucwords`, then without whitespace, then `_` before each capital after the first
    // character, in lower case.
    let mut words = String::new();
    let mut start = true;
    for c in text.chars() {
        if c == ' ' {
            start = true;
            continue;
        }
        words.push(if start { c.to_ascii_uppercase() } else { c });
        start = false;
    }
    let mut out = String::new();
    for (at, c) in words.chars().enumerate() {
        if at > 0 && c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    Ok(Value::Text(out))
}

/// `explode('<separator>', $value)` of text.
pub fn explode(separator: &str, value: Value) -> Result<Value, String> {
    let Value::Text(text) = value else {
        return Err(format!("explode is given {} (P2R-751)", value.shown()));
    };
    Ok(Value::List(
        text.split(separator)
            .map(|part| Value::Text(part.to_owned()))
            .collect(),
    ))
}

/// `rtrim($value, '<characters>')` of text, which strips each of the characters from the
/// end (P2R-785).
pub fn rtrim(value: Value, characters: &str) -> Result<Value, String> {
    let Value::Text(text) = value else {
        return Err(format!("rtrim is given {} (P2R-751)", value.shown()));
    };
    let trimmed = text.trim_end_matches(|c: char| characters.contains(c));
    Ok(Value::Text(trimmed.to_owned()))
}

/// `parse_url($url, PHP_URL_HOST)`: the host after `://`, without user, password and port,
/// null for a text without one; an empty host before a port, which PHP refuses with false,
/// stops at start (P2R-921).
pub fn url_host(value: Value) -> Result<Value, String> {
    let Value::Text(text) = value else {
        return Err(format!("parse_url is given {} (P2R-921)", value.shown()));
    };
    // A text without `://` has no host for PHP either.
    let Some((_, rest)) = text.split_once("://") else {
        return Ok(Value::Null);
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // An empty host before a port is a URL PHP refuses with false.
    if authority.starts_with(':') {
        return Err(format!("parse_url is given {text:?}, which PHP refuses (P2R-921)"));
    }
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    // An IPv6 host keeps its brackets; a `:<digits>` after the host is its port.
    let host = if host.starts_with('[') {
        host.find(']').map_or(host, |end| &host[..=end])
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => host,
        }
    };
    Ok(if host.is_empty() {
        Value::Null
    } else {
        Value::Text(host.to_owned())
    })
}

/// `array_filter($list)`: the items PHP reads as true.
pub fn array_filter(value: Value) -> Result<Value, String> {
    let Value::List(items) = value else {
        return Err(format!("array_filter is given {} (P2R-751)", value.shown()));
    };
    let mut kept = Vec::new();
    for item in items {
        if to_bool(item.clone())? == Value::Bool(true) {
            kept.push(item);
        }
    }
    Ok(Value::List(kept))
}

/// The items of `...$list` in an array.
pub fn spread(value: Value) -> Result<Vec<Value>, String> {
    match value {
        Value::List(items) => Ok(items),
        other => Err(format!("a spread is given {} (P2R-751)", other.shown())),
    }
}
}

/// What a route of `routes/web.php` answers (P2R-721, P2R-726).
pub enum Action {
    /// `Route::permanentRedirect` to this path.
    Redirect(&'static str),
    /// A closure that returns `response('', 410)`.
    Gone,
    /// The health route, outside the `web` group.
    Health,
    /// A closure that returns `view('<name>')`: the view's function (P2R-761).
    View(fn(&http::Request) -> String),
    /// A controller's page whose path has parameters, which it gets decoded (P2R-780).
    Page(fn(&http::Request, &[String]) -> String),
    /// A controller's page that may throw, with the class and message of what it threw
    /// (P2R-783).
    Thrown(fn(&http::Request, &[String]) -> Result<String, (&'static str, String)>),
    /// A controller's text with its literal status and headers (P2R-792).
    Text(
        fn(&http::Request, &[String]) -> Result<String, (&'static str, String)>,
        u16,
        &'static [(&'static str, &'static str)],
    ),
    /// A controller's redirect: the URL it answers 302 with, after the flash data it puts
    /// into the session (P2R-903).
    Redirected(fn(&http::Request, &[String]) -> Result<String, (&'static str, String)>),
}

/// One link of a redirect that flashes data, in the order of the chain (P2R-903, P2R-907).
enum Flash {
    /// `->with('<key>', $value)`.
    With(String, String),
    /// `->withInput()`: the request's whole input.
    Input,
    /// One pair of `->withErrors([..])`; `first` starts the call's new default bag.
    Error {
        first: bool,
        key: String,
        message: String,
    },
}

thread_local! {
    /// The flash data that a redirect's links put, for the session of this request
    /// (P2R-903, P2R-907).
    static FLASHED: std::cell::RefCell<Vec<Flash>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `->with('<key>', $value)` on a redirect to `to`: flashes the value into the session, as
/// `Store::flash` does once the answer leaves the controller (P2R-903).
pub fn flash_with(to: String, key: &str, value: &str) -> String {
    FLASHED.with(|flashed| {
        flashed
            .borrow_mut()
            .push(Flash::With(key.to_owned(), value.to_owned()))
    });
    to
}

/// `->withInput()` on a redirect to `to`: flashes the request's whole input as
/// `_old_input`, the password keys too (P2R-907).
pub fn flash_input(to: String) -> String {
    FLASHED.with(|flashed| flashed.borrow_mut().push(Flash::Input));
    to
}

/// One pair of `->withErrors(['<key>' => $message, ..])` on a redirect to `to`: the call
/// flashes `errors`, a `ViewErrorBag` whose default bag holds each key's message (P2R-907).
pub fn flash_error(to: String, key: &str, message: &str, first: bool) -> String {
    FLASHED.with(|flashed| {
        flashed.borrow_mut().push(Flash::Error {
            first,
            key: key.to_owned(),
            message: message.to_owned(),
        })
    });
    to
}

/// `e($value)` of a string: `htmlspecialchars` with `ENT_QUOTES` and `ENT_SUBSTITUTE`, which
/// encodes `&` again (P2R-761).
pub fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    out
}

/// `csrf_token()` in a view: the session's token (P2R-763).
pub fn csrf_token(request: &http::Request) -> String {
    request.token.clone()
}

/// `@vite([..])` in a view: Laravel's tags for the entry points from the build's
/// `public/build/manifest.json`, which Laravel reads at each request; a missing manifest or
/// entry panics, which the pipeline answers 500, as Laravel does (P2R-765).
pub fn vite(request: &http::Request, entries: &[&str]) -> String {
    const LOST: &str = "Laravel answers 500 for a Vite manifest or entry it cannot read (P2R-765)";
    let text = std::fs::read_to_string("public/build/manifest.json").expect(LOST);
    let Some(http::Input::Array(manifest)) = http::decode_json(&text) else {
        panic!("{LOST}");
    };
    let field = |chunk: &'_ http::Input, name: &str| -> Option<http::Input> {
        match chunk {
            http::Input::Array(fields) => fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone()),
            _ => None,
        }
    };
    let file = |chunk: &http::Input| match field(chunk, "file") {
        Some(http::Input::Text(file)) => file,
        _ => panic!("{LOST}"),
    };
    let list = |chunk: &http::Input, name: &str| -> Vec<String> {
        match field(chunk, name) {
            Some(http::Input::Array(items)) => items
                .into_iter()
                .filter_map(|(_, item)| match item {
                    http::Input::Text(text) => Some(text),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    // `asset('build/<file>')`: the request's root, as `route()` writes it.
    let lookup = |key: &str| header_of(request, key);
    let origin = Origin::of(&lookup, "", request.trusted);
    let root = format!("{}{}", origin.scheme_and_host(), origin.prefix);
    let url = |file: &str| format!("{root}/build/{}", file.trim_matches('/'));
    let css = |url: &str| {
        let path = url.split('?').next().unwrap_or(url);
        [".css", ".less", ".sass", ".scss", ".styl", ".stylus", ".pcss", ".postcss"]
            .iter()
            .any(|extension| path.ends_with(extension))
    };
    let (mut preloads, mut tags): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let add = |list: &mut Vec<String>, item: String| {
        if !list.contains(&item) {
            list.push(item);
        }
    };
    for entry in entries {
        let chunk = chunk_or_lost(&manifest, entry);
        let own = url(&file(&chunk));
        add(&mut preloads, own.clone());
        for import in list(&chunk, "imports") {
            let imported = chunk_or_lost(&manifest, &import);
            add(&mut preloads, url(&file(&imported)));
            for sheet in list(&imported, "css") {
                add(&mut preloads, url(&sheet));
                add(&mut tags, url(&sheet));
            }
        }
        add(&mut tags, own);
        for sheet in list(&chunk, "css") {
            add(&mut preloads, url(&sheet));
            add(&mut tags, url(&sheet));
        }
    }
    // The preloads of style sheets first, then the style sheets, then the scripts.
    let (sheets, scripts): (Vec<String>, Vec<String>) = preloads.into_iter().partition(|url| css(url));
    let mut out = String::new();
    for url in &sheets {
        out.push_str(&format!("<link rel=\"preload\" as=\"style\" href=\"{url}\" />"));
    }
    for url in &scripts {
        out.push_str(&format!("<link rel=\"modulepreload\" as=\"script\" href=\"{url}\" />"));
    }
    let (sheets, scripts): (Vec<String>, Vec<String>) = tags.into_iter().partition(|url| css(url));
    // Livewire, which Laravel discovers, tracks the style sheets and scripts (P2R-920).
    let track = if routes::VITE_TRACK {
        " data-navigate-track=\"reload\""
    } else {
        ""
    };
    for url in &sheets {
        out.push_str(&format!("<link rel=\"stylesheet\" href=\"{url}\"{track} />"));
    }
    for url in &scripts {
        out.push_str(&format!("<script type=\"module\" src=\"{url}\"{track}></script>"));
    }
    out
}

/// The manifest's chunk of `key`, or the panic of a lost entry (P2R-765).
fn chunk_or_lost(manifest: &[(String, http::Input)], key: &str) -> http::Input {
    manifest
        .iter()
        .find(|(other, _)| other == key)
        .map(|(_, chunk)| chunk.clone())
        .expect("Laravel answers 500 for a Vite manifest or entry it cannot read (P2R-765)")
}

/// `session('<key>')` in a view: the session's string of that key, or null (P2R-763).
pub fn session(request: &http::Request, key: &str) -> Option<String> {
    request
        .session
        .iter()
        .find(|(other, _)| other == key)
        .map(|(_, value)| value.clone())
}

/// `old('<key>')` in a view: the flashed old input's string of that key, or null, also for
/// an array, which no string literal equals (P2R-763, P2R-909).
pub fn old(request: &http::Request, key: &str) -> Option<String> {
    request
        .old
        .iter()
        .find(|(other, _)| other == key)
        .and_then(|(_, value)| value.clone())
}

/// `{{ old('<key>') }}`: the escaped string; an array is the `TypeError` of `e()`, which
/// Laravel answers with its 500 (P2R-909).
pub fn escaped_old(request: &http::Request, key: &str) -> String {
    match request.old.iter().find(|(other, _)| other == key) {
        Some((_, None)) => panic!("e(): Argument #1 ($value) must be of type string, array given"),
        Some((_, Some(text))) => escaped(text),
        None => String::new(),
    }
}

/// `@error('<key>')` in a view: whether the session's error bag has a message for the key
/// (P2R-763, P2R-905).
pub fn error_has(request: &http::Request, key: &str) -> bool {
    request
        .errors
        .iter()
        .any(|(other, messages)| other == key && !messages.is_empty())
}

/// `$message` of `@error('<key>')`: the key's first message (P2R-763, P2R-905).
pub fn error_first(request: &http::Request, key: &str) -> String {
    request
        .errors
        .iter()
        .find(|(other, _)| other == key)
        .and_then(|(_, messages)| messages.first().cloned())
        .unwrap_or_default()
}

/// The class of Laravel's exception for a failed validation (P2R-905).
const VALIDATION: &str = "Illuminate\\Validation\\ValidationException";

thread_local! {
    /// The messages of a failed `validate()`, which the redirect back flashes (P2R-905).
    static INVALID: std::cell::RefCell<Vec<(String, Vec<String>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `$request->validate([..])` in a site's controller: `Err` with Laravel's
/// `ValidationException` and its summary when a key fails, whose messages the redirect back
/// flashes (P2R-905).
pub fn validate_back(
    request: &http::Request,
    rules: &[(&str, &[http::Rule])],
) -> Result<(), (&'static str, String)> {
    let failed = http::failures(request, rules);
    match http::summary(&failed) {
        None => Ok(()),
        Some(message) => {
            INVALID.with(|invalid| *invalid.borrow_mut() = failed);
            Err((VALIDATION, message))
        }
    }
}

/// `url()->previous()`, where a failed validation redirects: the `Referer`, a URL as it is
/// and a path below the root, else the session's previous URL, else the root (P2R-905).
fn previous_url(request: &http::Request, previous: Option<&str>) -> String {
    match header(request, "Referer").filter(|referer| !referer.is_empty()) {
        Some(referer) => {
            let absolute = ["#", "//", "mailto:", "tel:", "sms:", "http://", "https://"]
                .iter()
                .any(|prefix| referer.starts_with(prefix))
                || referer.contains("://");
            if absolute {
                referer
            } else {
                url(request, &referer)
            }
        }
        None => previous
            .map(str::to_owned)
            .unwrap_or_else(|| url(request, "/")),
    }
}

/// `route('<name>')`: the request's root, its scheme and host through the trusted proxies
/// and the forwarded prefix, then the named route's path (P2R-761).
pub fn route(request: &http::Request, name: &str) -> String {
    route_url(request, name, None)
}

/// `route('<name>', $value)` of a named route with one parameter (P2R-769).
pub fn route_with(request: &http::Request, name: &str, value: &str) -> String {
    route_url(request, name, Some(value))
}

/// `route()` outside a view (P2R-769).
pub fn route_now(name: &str) -> String {
    current_request(|request| route_url(request, name, None))
}

/// `route('<name>', $value)` outside a view (P2R-769).
pub fn route_with_now(name: &str, value: &str) -> String {
    current_request(|request| route_url(request, name, Some(value)))
}

/// Laravel's `RouteUrlGenerator::to()` for a named route that the tool checked: the value
/// in the parameter's place with `%`, `?` and `#` encoded, the path trimmed of `/`, the root
/// and path joined and trimmed of `/`, then the whole URL through `rawurlencode` with the
/// characters Laravel does not encode written back (P2R-769). An empty value throws
/// `UrlGenerationException` in Laravel, which the server answers as an uncaught error.
fn route_url(request: &http::Request, name: &str, value: Option<&str>) -> String {
    let lookup = |key: &str| header_of(request, key);
    let origin = Origin::of(&lookup, "", request.trusted);
    let template = routes::NAMES
        .iter()
        .find(|(other, _)| *other == name)
        .map_or("", |(_, path)| path);
    let path = match (template.find('{'), value) {
        (Some(open), Some(value)) => {
            if value.is_empty() {
                panic!(
                    "Missing required parameter for [Route: {name}] [URI: {}]",
                    template.trim_start_matches('/')
                );
            }
            let close = template[open..].find('}').map_or(template.len(), |at| open + at + 1);
            let encoded = value
                .replace('%', "%25")
                .replace('?', "%3F")
                .replace('#', "%23");
            format!("{}{encoded}{}", &template[..open], &template[close..])
        }
        _ => template.to_owned(),
    };
    let joined = format!(
        "{}{}/{}",
        origin.scheme_and_host(),
        origin.prefix,
        path.trim_matches('/')
    );
    // Laravel looks for a parameter left unfilled with `/{(.*?)}/` in the joined URL, so a
    // `{` and a later `}` on one line throw as a missing parameter does.
    let unfilled = joined.match_indices('{').any(|(at, _)| {
        joined[at..]
            .split('\n')
            .next()
            .is_some_and(|line| line.contains('}'))
    });
    if unfilled {
        panic!("Missing required parameter for [Route: {name}]");
    }
    laravel_encoded(joined.trim_matches('/'))
}

/// `strtr(rawurlencode($uri), $dontEncode)` of Laravel's `RouteUrlGenerator` (P2R-769).
fn laravel_encoded(uri: &str) -> String {
    const KEPT: [(&str, char); 14] = [
        ("%2F", '/'),
        ("%40", '@'),
        ("%3A", ':'),
        ("%3B", ';'),
        ("%2C", ','),
        ("%3D", '='),
        ("%2B", '+'),
        ("%21", '!'),
        ("%2A", '*'),
        ("%7C", '|'),
        ("%3F", '?'),
        ("%26", '&'),
        ("%23", '#'),
        ("%25", '%'),
    ];
    let mut raw = String::new();
    for byte in uri.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            raw.push(char::from(byte));
        } else {
            raw.push_str(&format!("%{byte:02X}"));
        }
    }
    let mut out = String::new();
    let mut at = 0;
    while at < raw.len() {
        match KEPT.iter().find(|(code, _)| raw[at..].starts_with(code)) {
            Some((_, kept)) => {
                out.push(*kept);
                at += 3;
            }
            None => {
                let next = raw[at..].chars().next().expect("a character");
                out.push(next);
                at += next.len_utf8();
            }
        }
    }
    out
}

/// `url('<path>')`: the request's root through the trusted proxies, with the path trimmed of
/// `/` after one `/`, or the root alone for an empty path; nothing is encoded (P2R-767).
pub fn url(request: &http::Request, path: &str) -> String {
    let lookup = |key: &str| header_of(request, key);
    let origin = Origin::of(&lookup, "", request.trusted);
    let trimmed = path.trim_matches('/');
    let tail = if trimmed.is_empty() {
        String::new()
    } else {
        format!("/{trimmed}")
    };
    format!("{}{}{tail}", origin.scheme_and_host(), origin.prefix)
}

/// `asset('<path>')`: the request's root, `/` and the path trimmed of `/`, which keeps the
/// `/` for an empty path; the server refuses a set `app.asset_url` at start (P2R-768).
pub fn asset(request: &http::Request, path: &str) -> String {
    let lookup = |key: &str| header_of(request, key);
    let origin = Origin::of(&lookup, "", request.trusted);
    format!(
        "{}{}/{}",
        origin.scheme_and_host(),
        origin.prefix,
        path.trim_matches('/')
    )
}

thread_local! {
    /// The request the server answers on this thread, which Laravel's container gives
    /// `url()` and `asset()` outside a view (P2R-767, P2R-768).
    static CURRENT: std::cell::RefCell<Option<http::Request>> = const { std::cell::RefCell::new(None) };
}

/// The request the server answers on this thread; the pipeline sets it before any code of
/// the site runs.
fn current_request<T>(read: impl FnOnce(&http::Request) -> T) -> T {
    CURRENT.with(|current| {
        let current = current.borrow();
        read(current.as_ref().expect("the pipeline sets the request first"))
    })
}

/// `url('<path>')` outside a view (P2R-767).
pub fn url_now(path: &str) -> String {
    current_request(|request| url(request, path))
}

/// `asset('<path>')` outside a view (P2R-768).
pub fn asset_now(path: &str) -> String {
    current_request(|request| asset(request, path))
}

/// `url()->current()` outside a view (P2R-767).
pub fn current_url_now() -> String {
    current_request(current_url)
}

/// `__('<group>.<item>')`: Laravel's English `line` where `app.locale` or
/// `app.fallback_locale` is `en`, and the `key` itself where neither is, because Laravel
/// ships no other language (P2R-796).
pub fn english_line(line: &str, key: &str) -> String {
    let english = |name: &str| config_text(name).as_deref() == Some("en");
    if english("app.locale") || english("app.fallback_locale") {
        line.to_owned()
    } else {
        key.to_owned()
    }
}

/// Laravel's `LengthAwarePaginator` of a store chain's rows: the rows of the request's page
/// and the links that the site's pagination view reads (P2R-798).
#[derive(Clone, Debug)]
pub struct Paginated<T> {
    pub items: Vec<T>,
    pub links: PageLinks,
}

/// The current page, the last page and the path of a paginator (P2R-798).
#[derive(Clone, Debug)]
pub struct PageLinks {
    pub current: i64,
    pub last: i64,
    pub path: String,
}

/// PHP's `filter_var($text, FILTER_VALIDATE_INT)`: an int of decimal digits without a
/// leading zero, after an optional sign, with whitespace around it, inside the int range.
pub fn filter_int(text: &str) -> Option<i64> {
    let trimmed = text.trim_matches([' ', '\t', '\r', '\n', '\x0b']);
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty()
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    trimmed.strip_prefix('+').unwrap_or(trimmed).parse().ok()
}

/// `paginate($perPage)` of a store chain whose rows are `rows`: Laravel's
/// `resolveCurrentPage`, which takes the `page` input where `FILTER_VALIDATE_INT` accepts it
/// and it is 1 or more, else 1, and the rows of that page; the path is `Request::url()`.
pub fn paginate<T>(rows: Vec<T>, per_page: i64) -> Paginated<T> {
    // A JSON body's value, which `filter_var` reads through its string: `2.0` is `"2"` and
    // `true` is `"1"`; a float from 1e15 on is written with an exponent.
    let current = current_request(|request| match request.value("page") {
        Some(http::Input::Text(text)) => filter_int(text),
        Some(http::Input::Int(number)) => Some(*number),
        Some(http::Input::Float(number)) if number.fract() == 0.0 && number.abs() < 1e15 => {
            Some(*number as i64)
        }
        Some(http::Input::Bool(true)) => Some(1),
        _ => None,
    })
    .filter(|page| *page >= 1)
    .unwrap_or(1);
    let total = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    let last = (total / per_page + i64::from(total % per_page != 0)).max(1);
    // Laravel reads no rows when there are none, so only then the offset is computed.
    let items = if total == 0 {
        Vec::new()
    } else {
        // PHP 8.5 and 8.6 throw where the offset leaves the int range (P2R-60).
        let offset = (current - 1)
            .checked_mul(per_page)
            .expect("the offset of the page fits an int");
        rows.into_iter()
            .skip(usize::try_from(offset).unwrap_or(usize::MAX))
            .take(usize::try_from(per_page).unwrap_or(usize::MAX))
            .collect()
    };
    Paginated {
        items,
        links: PageLinks {
            current,
            last,
            path: current_request(current_url),
        },
    }
}

impl PageLinks {
    pub fn has_pages(&self) -> bool {
        self.current != 1 || self.has_more_pages()
    }

    pub fn on_first_page(&self) -> bool {
        self.current <= 1
    }

    pub fn has_more_pages(&self) -> bool {
        self.current < self.last
    }

    pub fn current_page(&self) -> i64 {
        self.current
    }

    pub fn previous_page_url(&self) -> Option<String> {
        (self.current > 1).then(|| self.url(self.current - 1))
    }

    pub fn next_page_url(&self) -> Option<String> {
        self.has_more_pages().then(|| self.url(self.current + 1))
    }

    /// `url($page)`: the path and `?page=<page>`, no other query parameter.
    fn url(&self, page: i64) -> String {
        format!("{}?page={}", self.path, page.max(1))
    }

    /// `getUrlRange($from, $to)`: each page with its URL.
    fn range(&self, from: i64, to: i64) -> Vec<(i64, String)> {
        (from..=to).map(|page| (page, self.url(page))).collect()
    }

    /// The `$elements` of Laravel's `LengthAwarePaginator::elements()`: `UrlWindow` with 3
    /// pages on each side, its ranges of pages as `pages` and each `...` between them as
    /// `text`.
    pub fn elements<U>(
        &self,
        text: impl Fn(String) -> U,
        pages: impl Fn(Vec<(i64, String)>) -> U,
    ) -> Vec<U> {
        const ON_EACH_SIDE: i64 = 3;
        const WINDOW: i64 = ON_EACH_SIDE + 4;
        let (first, slider, last) = if self.last < ON_EACH_SIDE * 2 + 8 {
            (self.range(1, self.last), None, None)
        } else if self.current <= WINDOW {
            (
                self.range(1, WINDOW + ON_EACH_SIDE),
                None,
                Some(self.range(self.last - 1, self.last)),
            )
        } else if self.current > self.last - WINDOW {
            (
                self.range(1, 2),
                None,
                Some(self.range(self.last - (WINDOW + ON_EACH_SIDE - 1), self.last)),
            )
        } else {
            (
                self.range(1, 2),
                Some(self.range(self.current - ON_EACH_SIDE, self.current + ON_EACH_SIDE)),
                Some(self.range(self.last - 1, self.last)),
            )
        };
        let mut elements = vec![pages(first)];
        if let Some(slider) = slider {
            elements.push(text("...".to_owned()));
            elements.push(pages(slider));
        }
        if let Some(last) = last {
            elements.push(text("...".to_owned()));
            elements.push(pages(last));
        }
        elements
    }
}

/// `__($key, $replace)`: Laravel's `makeReplacements`, which writes `:Name` as the value
/// with its first letter upper case, `:NAME` upper case and `:name` as it is, by `strtr`, the
/// longest match first (P2R-796).
pub fn translated(line: &str, replace: &[(&str, String)]) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (name, value) in replace {
        let mut first = name.chars();
        let upper_first = first
            .next()
            .map(|c| c.to_uppercase().chain(first).collect::<String>())
            .unwrap_or_default();
        let mut value_first = value.chars();
        let value_upper_first = value_first
            .next()
            .map(|c| c.to_uppercase().chain(value_first).collect::<String>())
            .unwrap_or_default();
        pairs.push((format!(":{upper_first}"), value_upper_first));
        pairs.push((format!(":{}", name.to_uppercase()), value.to_uppercase()));
        pairs.push((format!(":{name}"), value.clone()));
    }
    let mut out = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        let found = pairs
            .iter()
            .filter(|(from, _)| !from.is_empty() && rest.starts_with(from.as_str()))
            .max_by_key(|(from, _)| from.len());
        match found {
            Some((from, to)) => {
                out.push_str(to);
                rest = &rest[from.len()..];
            }
            None => {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// `Storage::url($path)` on the default disk, which `start` checks is local without a
/// prefix: Laravel's `getLocalUrl` (P2R-785).
pub fn storage_url(path: &str) -> String {
    let disk = config_text("filesystems.default").unwrap_or_default();
    match config_text(&format!("filesystems.disks.{disk}.url")) {
        Some(url) => format!(
            "{}/{}",
            url.trim_end_matches('/'),
            path.trim_start_matches('/')
        ),
        None => {
            let path = format!("/storage/{path}");
            if path.contains("/storage/public/") {
                path.replacen("/public/", "/", 1)
            } else {
                path
            }
        }
    }
}

/// `url()->current()`: Laravel's `Request::url()`, the request's root and its path as sent,
/// without the query and without trailing `/` (P2R-767).
pub fn current_url(request: &http::Request) -> String {
    let lookup = |key: &str| header_of(request, key);
    let origin = Origin::of(&lookup, "", request.trusted);
    let path = http::path_info(&request.target);
    format!("{}{}{path}", origin.scheme_and_host(), origin.prefix)
        .trim_end_matches('/')
        .to_owned()
}

/// The class of Eloquent's exception for a missing model (P2R-783).
const MODEL_NOT_FOUND: &str = "Illuminate\\Database\\Eloquent\\ModelNotFoundException";

/// Laravel's answer of `status` inside the web group: `message` as JSON, the site's own
/// error view of that status, or Laravel's page, which also answers where the own view
/// itself fails (P2R-760, P2R-783, P2R-788).
fn status_page(status: u16, message: &str, json: bool, request: &http::Request) -> Response {
    if let Some((_, view)) = routes::OWN_ERRORS.iter().find(|(own, _)| *own == status)
        && !json
        && let Ok(body) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| view(request)))
    {
        return Response {
            status,
            headers: vec![
                ("Cache-Control", b"no-cache, private".to_vec()),
                ("Content-Type", b"text/html; charset=utf-8".to_vec()),
            ],
            body,
        };
    }
    error(status, message, json)
}

/// A route: the methods it serves, the pattern Laravel compiles from its path, and what it
/// answers.
pub struct Route {
    pub methods: &'static [&'static str],
    pub pattern: &'static str,
    pub action: Action,
    /// Whether the response cache holds the route's answers (P2R-770).
    pub cached: bool,
}

/// What the server reads from its config at start (P2R-723, P2R-752).
struct Settings {
    key: Vec<u8>,
    cookie: String,
    app_name: String,
    /// The response cache's config, where the site has the package (P2R-772).
    cache: Option<CacheConfig>,
    /// The `single` channel that `Log` writes to (P2R-910).
    log: LogChannel,
}

/// The `single` log channel: its file, its lowest level, whether it fills placeholders,
/// and the channel's name, `app.env` (P2R-910).
struct LogChannel {
    path: String,
    level: u16,
    placeholders: bool,
    name: String,
}

/// Monolog's number of a level's name, `None` for another word.
fn log_level(name: &str) -> Option<u16> {
    Some(match name {
        "debug" => 100,
        "info" => 200,
        "notice" => 250,
        "warning" => 300,
        "error" => 400,
        "critical" => 500,
        "alert" => 550,
        "emergency" => 600,
        _ => return None,
    })
}

/// A value of a `Log` call's context (P2R-910).
pub enum LogValue {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
}

/// `Log::<level>($message, $context)`: appends the record of Laravel's `single` channel,
/// as Monolog 3.13's `PsrLogMessageProcessor` and `LineFormatter` write it (P2R-910). A
/// file that cannot be written is the exception Laravel answers with 500.
pub fn log(level: &str, message: &str, context: &[(&str, LogValue)]) {
    let channel = &settings().log;
    if log_level(level).is_none_or(|number| number < channel.level) {
        return;
    }
    let record = log_record(
        &crate::php2rust::database::now_text(),
        &channel.name,
        level,
        message,
        context,
        channel.placeholders,
    );
    let path = std::path::Path::new(&channel.path);
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(record.as_bytes()))
        .unwrap_or_else(|error| {
            panic!("The stream or file \"{}\" could not be opened: {error}", channel.path)
        });
}

/// `PsrLogMessageProcessor`: each `{<key>}` of a context key takes the value as `strtr`
/// writes it, the longest match first at each place, never again inside a value.
fn placeholders(message: &str, context: &[(&str, LogValue)]) -> String {
    if !message.contains('{') {
        return message.to_owned();
    }
    let pairs: Vec<(String, String)> = context
        .iter()
        .map(|(key, value)| {
            let text = match value {
                LogValue::Null | LogValue::Bool(false) => String::new(),
                LogValue::Bool(true) => "1".to_owned(),
                LogValue::Int(number) => number.to_string(),
                LogValue::Text(text) => text.clone(),
            };
            (format!("{{{key}}}"), text)
        })
        .filter(|(placeholder, _)| message.contains(placeholder.as_str()))
        .collect();
    let mut out = String::new();
    let mut at = 0;
    while at < message.len() {
        let rest = &message[at..];
        match pairs
            .iter()
            .filter(|(placeholder, _)| rest.starts_with(placeholder.as_str()))
            .max_by_key(|(placeholder, _)| placeholder.len())
        {
            Some((placeholder, text)) => {
                out.push_str(text);
                at += placeholder.len();
            }
            None => {
                let next = rest.chars().next().map_or(1, char::len_utf8);
                out.push_str(&rest[..next]);
                at += next;
            }
        }
    }
    out
}

/// The record of Laravel's `single` channel: `PsrLogMessageProcessor` when `placeholders`,
/// then `LineFormatter`'s parsed template
/// `[%datetime%] %channel%.%level_name%: %message% %context% %extra%\n`, each part written
/// once, so a `%..%` inside a value stays, with an empty context and extra left out.
/// Public for the test that compares it with Monolog.
pub fn log_record(
    time: &str,
    channel: &str,
    level: &str,
    message: &str,
    context: &[(&str, LogValue)],
    placeholders: bool,
) -> String {
    let message = if placeholders {
        self::placeholders(message, context)
    } else {
        message.to_owned()
    };
    let context = if context.is_empty() {
        String::new()
    } else {
        inline_breaks(&log_json(context))
    };
    format!(
        "[{}] {}.{}: {} {context} \n",
        inline_breaks(time),
        inline_breaks(channel),
        level.to_ascii_uppercase(),
        inline_breaks(&message)
    )
}

/// `replaceNewlines` with inline line breaks: in a text that starts with `{` or `[`, each
/// `\r` or `\n` escape not after a backslash becomes a line feed.
fn inline_breaks(text: &str) -> String {
    if !text.starts_with(['{', '[']) {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\'
            && matches!(bytes.get(at + 1), Some(b'r' | b'n'))
            && (at == 0 || bytes[at - 1] != b'\\')
        {
            out.push(b'\n');
            at += 2;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

/// The context's JSON as Monolog writes it: `JSON_UNESCAPED_SLASHES` and
/// `JSON_UNESCAPED_UNICODE`, which still escape U+2028 and U+2029.
fn log_json(context: &[(&str, LogValue)]) -> String {
    let string = |text: &str| {
        let mut out = String::from("\"");
        for c in text.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{2028}' => out.push_str("\\u2028"),
                '\u{2029}' => out.push_str("\\u2029"),
                c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    };
    let pairs: Vec<String> = context
        .iter()
        .map(|(key, value)| {
            let value = match value {
                LogValue::Null => "null".to_owned(),
                LogValue::Bool(flag) => flag.to_string(),
                LogValue::Int(number) => number.to_string(),
                LogValue::Text(text) => string(text),
            };
            format!("{}:{value}", string(key))
        })
        .collect();
    format!("{{{}}}", pairs.join(","))
}

/// What the response cache reads from `config/responsecache.php` (P2R-771, P2R-772).
struct CacheConfig {
    enabled: bool,
    lifetime: u64,
    bypass: Option<(String, String)>,
    excluded: Vec<String>,
    ignored: Vec<String>,
}

/// The mark the package stores in place of the CSRF token (P2R-771).
const TOKEN_MARK: &str = "<laravel-responsecache-csrf-token-here>";

/// The response cache's key of a request to a cached route, or `None` when the package
/// neither reads nor stores an entry for it: an excluded header, the bypass header, or
/// the cache switched off. Only a `GET` is ever stored, so another method's key finds
/// nothing and is left out here (P2R-771).
fn cache_key(
    route: &Route,
    method: &str,
    headers: &[(String, Vec<u8>)],
    origin: &Origin,
    target: &str,
) -> Option<String> {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_slice())
    };
    let config = settings().cache.as_ref()?;
    if !route.cached || !config.enabled || method != "GET" {
        return None;
    }
    if config.excluded.iter().any(|name| header(name).is_some()) {
        return None;
    }
    if let Some((name, value)) = &config.bypass
        && !value.is_empty()
        && value != "0"
        && header(name) == Some(value.as_bytes())
    {
        return None;
    }
    let target = target.split('#').next().unwrap_or_default();
    let query = cache_query(
        target.split_once('?').map_or("", |(_, query)| query),
        &config.ignored,
    );
    // The host, `getBaseUrl()` (the trusted forwarded prefix), `getPathInfo()`, the query
    // and the method.
    let key = format!(
        "{}\n{}{}\n{query}\nGET",
        origin.host,
        origin.prefix,
        http::path_info(target)
    );
    use sha2::Digest;
    Some(
        sha2::Sha256::digest(key.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// The query part of a cache key: `getQueryString()`, then, with ignored keys, `parse_str`
/// of it without those keys. Two queries share an entry when PHP's `http_build_query`
/// gives both the same text, which is when `parse_str` gives both the same list; the text
/// is not PHP's, only its equality is (P2R-771).
pub fn cache_query(query: &str, ignored: &[String]) -> String {
    let normalized = normalized_query(query.as_bytes());
    if ignored.is_empty() || normalized.is_empty() {
        return normalized;
    }
    let kept: Vec<(String, http::Input)> = http::parse_str(normalized.as_bytes())
        .into_iter()
        .filter(|(name, _)| !ignored.contains(name))
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        format!("{kept:?}")
    }
}

/// The file of a cache entry, in the server's working directory (P2R-771).
fn cache_file(key: &str) -> std::path::PathBuf {
    // Inside Laravel's file store, which PHP's `ResponseCache::clear()` empties.
    std::path::Path::new("storage/framework/cache/data/php2rust-responsecache").join(key)
}

/// A stored answer younger than the lifetime, with the session's token in place of the
/// mark (P2R-771).
fn cache_read(key: &str, token: &str) -> Option<Response> {
    let text = std::fs::read_to_string(cache_file(key)).ok()?;
    let (head, body) = text.split_once("\n\n")?;
    let mut lines = head.lines();
    let expires: u64 = lines.next()?.parse().ok()?;
    let status: u16 = lines.next()?.parse().ok()?;
    if now() >= expires {
        return None;
    }
    // The stored headers, without the cookies, which the package removes on a hit. The
    // replay is a new Laravel response, whose header bag gives `Cache-Control: no-cache,
    // private` when the stored answer had none, as a stored redirect has none.
    let mut headers = Vec::new();
    if !head
        .lines()
        .skip(2)
        .any(|line| line.split('\t').next() == Some("Cache-Control"))
    {
        headers.push(("Cache-Control", b"no-cache, private".to_vec()));
    }
    for line in lines {
        let (name, value) = line.split_once('\t')?;
        headers.push((interned(name)?, unhex(value)));
    }
    // The package puts the session's token back only when it has one.
    let body = if token.is_empty() {
        body.to_owned()
    } else {
        body.replace(TOKEN_MARK, token)
    };
    Some(Response {
        status,
        headers,
        body,
    })
}

/// A header name read back from the store as the `&'static str` an answer holds. Only this
/// server writes the store, so the names are the few the site's code gives; each is kept
/// once, and past 256 names an entry is read as a miss.
fn interned(name: &str) -> Option<&'static str> {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().ok()?;
    if let Some(known) = names.iter().find(|known| **known == name) {
        return Some(known);
    }
    if names.len() >= 256 {
        return None;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(leaked);
    Some(leaked)
}

/// An entry that the route's answer qualifies for: its key, the session's token, and the
/// status and media type that the final answer must keep (P2R-771).
struct Pending {
    key: String,
    token: String,
    status: u16,
    media: String,
}

thread_local! {
    /// The entry of the request this thread runs, written once the pipeline has its final
    /// answer, as the package's `terminate()` does.
    static PENDING_CACHE: std::cell::RefCell<Option<Pending>> = const { std::cell::RefCell::new(None) };
}

/// The media type as the package compares it: before `;`, trimmed, in lower case.
fn media_type(answer: &Response) -> String {
    let content_type = answer
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("Content-Type"))
        .map(|(_, value)| String::from_utf8_lossy(value).into_owned())
        .unwrap_or_default();
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// Marks the route's answer for the store when its status is 2xx or 3xx and its type is
/// text or JSON (`shouldCacheResponse`, P2R-771).
fn cache_pending(key: String, answer: &Response, token: &str) {
    let content_type = answer
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("Content-Type"))
        .map(|(_, value)| String::from_utf8_lossy(value).into_owned())
        .unwrap_or_default();
    let typed = content_type.starts_with("text/")
        || content_type.contains("/json")
        || content_type.contains("+json");
    if !(200..400).contains(&answer.status) || !typed {
        return;
    }
    let pending = Pending {
        key,
        token: token.to_owned(),
        status: answer.status,
        media: media_type(answer),
    };
    PENDING_CACHE.with(|slot| *slot.borrow_mut() = Some(pending));
}

/// Stores the final answer, with its headers but not its cookies and with its token
/// replaced by the mark, until the lifetime ends; an answer whose status or media type
/// the appended middleware changed is not stored (P2R-771).
fn cache_write(pending: &Pending, answer: &Response) {
    let Some(config) = settings().cache.as_ref() else {
        return;
    };
    if answer.status != pending.status || media_type(answer) != pending.media {
        return;
    }
    let mut head = format!("{}\n{}\n", now() + config.lifetime, answer.status);
    for (name, value) in &answer.headers {
        if !name.eq_ignore_ascii_case("Set-Cookie") {
            head.push_str(&format!("{name}\t{}\n", hex(value)));
        }
    }
    let body = if pending.token.is_empty() {
        answer.body.clone()
    } else {
        answer.body.replace(&pending.token, TOKEN_MARK)
    };
    let file = cache_file(&pending.key);
    // A store that cannot be written leaves the answer uncached, as a lost cache does. The
    // entry is written beside its place and renamed, so a reader never sees half of it.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = file.with_extension(format!("{}-{count}.partial", std::process::id()));
    if let Some(parent) = file.parent()
        && std::fs::create_dir_all(parent).is_ok()
        && std::fs::write(&partial, format!("{head}\n{body}")).is_ok()
        && std::fs::rename(&partial, &file).is_err()
    {
        let _ = std::fs::remove_file(&partial);
    }
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

/// The values of P2R-752 that a converted site serves, other than the cookie's name.
fn served() -> Vec<(&'static str, setting::Value)> {
    use setting::Value;
    let text = |value: &str| Value::Text(value.to_owned());
    vec![
        ("app.debug", Value::Bool(false)),
        ("app.previous_keys", Value::List(Vec::new())),
        ("app.asset_url", Value::Null),
        // `date()` writes UTC (P2R-754).
        ("app.timezone", text("UTC")),
        ("session.driver", text("database")),
        ("session.lifetime", Value::Int(120)),
        ("session.expire_on_close", Value::Bool(false)),
        ("session.encrypt", Value::Bool(false)),
        ("session.connection", Value::Null),
        ("session.table", text("sessions")),
        ("session.store", Value::Null),
        ("session.lottery", Value::List(vec![Value::Int(2), Value::Int(100)])),
        ("session.path", text("/")),
        ("session.domain", Value::Null),
        ("session.secure", Value::Null),
        ("session.http_only", Value::Bool(true)),
        ("session.same_site", text("lax")),
        ("session.partitioned", Value::Bool(false)),
    ]
}

/// Evaluates the site's app and session config and checks it against what the server
/// serves; the error is the server's one line on stderr (P2R-723, P2R-751, P2R-752).
pub fn start() -> Result<(), String> {
    use setting::Value;
    // With `public/hot`, Laravel's `@vite` serves Vite's development server (P2R-765).
    if std::path::Path::new("public/hot").exists() {
        return Err(
            "public/hot is there, so Laravel's @vite would serve Vite's development server, which a converted site does not (P2R-765)"
                .to_owned(),
        );
    }
    let values = routes::site_config()?;
    let value = |key: &str| {
        values
            .iter()
            .find(|(other, _)| *other == key)
            .map_or(Value::Null, |(_, value)| value.clone())
    };
    let refused = |key: &str, value: &Value| {
        // Previous keys and a DSN are secrets, which the line does not print.
        let shown = if matches!(key, "app.previous_keys" | "sentry.dsn") {
            "a value that is set".to_owned()
        } else {
            value.shown()
        };
        format!("config {key} gives {shown}, which a converted site does not serve (P2R-752)")
    };
    for (key, wanted) in served() {
        let given = value(key);
        if given != wanted {
            return Err(refused(key, &given));
        }
    }
    // `Storage::url()` writes the URL of a local disk without a prefix (P2R-785).
    if values.iter().any(|(key, _)| *key == "filesystems.default") {
        let disk = value("filesystems.default");
        let local = match &disk {
            Value::Text(name) => {
                value(&format!("filesystems.disks.{name}.driver")) == Value::Text("local".to_owned())
                    && value(&format!("filesystems.disks.{name}.prefix")) == Value::Null
            }
            _ => false,
        };
        if !local {
            return Err(refused("filesystems.default", &disk));
        }
    }
    // Mail goes through the `log` mailer only, from an address and a name of atoms between
    // spaces and tabs, which Symfony writes as they are (P2R-918).
    if values.iter().any(|(key, _)| *key == "mail.default") {
        let default = value("mail.default");
        // The `log` mailer (P2R-918), or the `smtp` one with a host and a port (P2R-921).
        let served = ["log", "smtp"].into_iter().any(|name| {
            let text = Value::Text(name.to_owned());
            default == text
                && value(&format!("mail.mailers.{name}.transport")) == text
                && value(&format!("mail.mailers.{name}.url")) == Value::Null
        });
        let smtp_ready = default != Value::Text("smtp".to_owned())
            || (matches!(value("mail.mailers.smtp.host"), Value::Text(host) if !host.is_empty())
                && match value("mail.mailers.smtp.port") {
                    Value::Int(port) => (1..=65535).contains(&port),
                    Value::Text(port) => port.parse::<u16>().is_ok_and(|port| port > 0),
                    _ => false,
                });
        if !served || !smtp_ready {
            return Err(refused("mail.default", &default));
        }
        let address = value("mail.from.address");
        if !matches!(&address, Value::Text(text) if text.contains('@')) {
            return Err(refused("mail.from.address", &address));
        }
        let name = value("mail.from.name");
        let atom = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c);
        let phrase = matches!(&name, Value::Text(text)
            if text.is_empty()
                || (text.trim_matches([' ', '\t']) == text
                    && text.split([' ', '\t']).all(|word| word.is_empty() || word.chars().all(atom))));
        if !phrase {
            return Err(refused("mail.from.name", &name));
        }
    }
    // Sentry reports nothing without a DSN; the converted server reports to none.
    let dsn = value("sentry.dsn");
    if !matches!(&dsn, Value::Null) && dsn != Value::Text(String::new()) {
        return Err(refused("sentry.dsn", &dsn));
    }
    // `Log` writes to the `single` channel only, directly or as a stack's one channel
    // (P2R-910).
    let default = value("logging.default");
    let single = Value::Text("single".to_owned());
    let served_channel = default == single
        || (default == Value::Text("stack".to_owned())
            && value("logging.channels.stack.driver") == Value::Text("stack".to_owned())
            && value("logging.channels.stack.channels") == Value::List(vec![single.clone()]));
    if !served_channel {
        return Err(refused("logging.default", &default));
    }
    let driver = value("logging.channels.single.driver");
    if driver != single {
        return Err(refused("logging.channels.single.driver", &driver));
    }
    let path = match value("logging.channels.single.path") {
        Value::Text(path) => path,
        other => return Err(refused("logging.channels.single.path", &other)),
    };
    let level = match value("logging.channels.single.level") {
        Value::Text(level) if log_level(&level).is_some() => log_level(&level).unwrap_or(100),
        other => return Err(refused("logging.channels.single.level", &other)),
    };
    let placeholders = match value("logging.channels.single.replace_placeholders") {
        Value::Bool(flag) => flag,
        Value::Null => false,
        other => return Err(refused("logging.channels.single.replace_placeholders", &other)),
    };
    let channel_name = match value("app.env") {
        Value::Text(name) => name,
        other => return Err(refused("app.env", &other)),
    };
    let log = LogChannel {
        path,
        level,
        placeholders,
        name: channel_name,
    };
    let cipher = value("app.cipher");
    if !matches!(&cipher, Value::Text(text) if text.eq_ignore_ascii_case("aes-256-cbc")) {
        return Err(refused("app.cipher", &cipher));
    }
    let key = match value("app.key") {
        Value::Text(key) => match key.strip_prefix("base64:") {
            Some(text) => php_base64_decode(text.as_bytes(), true).unwrap_or_default(),
            None => key.into_bytes(),
        },
        _ => Vec::new(),
    };
    if key.len() != 32 {
        return Err("APP_KEY gives no key of 32 bytes for AES-256-CBC (P2R-723)".to_owned());
    }
    let app_name = match value("app.name") {
        Value::Text(name)
            if name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b" -_".contains(&byte)) =>
        {
            name
        }
        _ => {
            return Err(
                "APP_NAME holds more than ASCII letters, digits, spaces, - and _ (P2R-723)"
                    .to_owned(),
            );
        }
    };
    let cookie = match value("session.cookie") {
        Value::Text(name)
            if !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)) =>
        {
            name
        }
        other => return Err(refused("session.cookie", &other)),
    };
    // The response cache's config, where the site has the package (P2R-772).
    let cache = if values.iter().any(|(key, _)| *key == "responsecache.enabled") {
        let texts = |key: &str| -> Result<Vec<String>, String> {
            match value(key) {
                Value::List(items) => items
                    .into_iter()
                    .map(|item| match item {
                        Value::Text(text) => Ok(text),
                        other => Err(refused(key, &other)),
                    })
                    .collect(),
                other => Err(refused(key, &other)),
            }
        };
        let enabled = match value("responsecache.enabled") {
            Value::Bool(enabled) => enabled,
            other => return Err(refused("responsecache.enabled", &other)),
        };
        // The entries live in Laravel's file store, which PHP's clear() empties.
        let store = value("responsecache.cache.store");
        if store != Value::Text("file".to_owned()) {
            return Err(refused("responsecache.cache.store", &store));
        }
        let lifetime = match value("responsecache.cache.lifetime_in_seconds") {
            Value::Int(seconds) if seconds > 0 => seconds.unsigned_abs(),
            other => return Err(refused("responsecache.cache.lifetime_in_seconds", &other)),
        };
        if !matches!(value("responsecache.minimum_requests.count"), Value::Int(count) if count <= 1)
        {
            let count = value("responsecache.minimum_requests.count");
            return Err(refused("responsecache.minimum_requests.count", &count));
        }
        if value("responsecache.debug.enabled") != Value::Bool(false) {
            let debug = value("responsecache.debug.enabled");
            return Err(refused("responsecache.debug.enabled", &debug));
        }
        let bypass = match (
            value("responsecache.bypass.header_name"),
            value("responsecache.bypass.header_value"),
        ) {
            (Value::Text(name), Value::Text(header)) if !name.is_empty() => Some((name, header)),
            (Value::Null | Value::Text(_), _) => None,
            (other, _) => return Err(refused("responsecache.bypass.header_name", &other)),
        };
        Some(CacheConfig {
            enabled,
            lifetime,
            bypass,
            excluded: texts("responsecache.excluded_request_headers")?,
            ignored: texts("responsecache.ignored_query_parameters")?,
        })
    } else {
        None
    };
    let _ = SETTINGS.set(Settings {
        key,
        cookie,
        app_name,
        cache,
        log,
    });
    Ok(())
}

fn settings() -> &'static Settings {
    SETTINGS.get().expect("the server calls start first")
}

/// The answer of the site app to a request, in the order Laravel 13 gives it (P2R-722):
/// the preflight, a malformed path, a body over `post_max_size` (`None`), then the router.
/// `peer` is the client's address and `arrived` the moment the request arrived.
pub fn handle(
    method: &str,
    target: &str,
    headers: &[(String, Vec<u8>)],
    body: Option<&[u8]>,
    peer: &str,
    arrived: Instant,
) -> Response {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_slice())
    };
    let json = expects_json(
        header("Accept"),
        header("X-Requested-With"),
        header("X-PJAX"),
    );
    let content_type = String::from_utf8_lossy(header("Content-Type").unwrap_or_default());
    let request = http::Request::new(method, target, &content_type, body.unwrap_or_default())
        .with_headers(headers, false);
    // Laravel's global pipeline: the prepended middleware first, outermost (P2R-731). A
    // panic of the app's code is Laravel's 500 for an uncaught error, and the server goes
    // on to the next request.
    // An entry that an earlier request left pending, after a panic, is no entry of this one.
    PENDING_CACHE.with(|pending| pending.borrow_mut().take());
    // Before `TrustProxies`, a prepended middleware reads the request as sent (P2R-767).
    CURRENT.with(|current| *current.borrow_mut() = Some(request.clone()));
    let pipeline = || {
        routes::prepended(&request, &|request: &http::Request| {
            let origin = Origin::of(&header, peer, routes::TRUSTED);
            let asked_method = header("Access-Control-Request-Method");
            let asked_headers = header("Access-Control-Request-Headers");
            // `getPort()` reads past an empty forwarded host, a warning that Laravel answers
            // with 500, before its CORS (P2R-732).
            if origin.empty_forwarded_host {
                return error(500, "Server Error", json);
            }
            if http::host_refused(&origin.host_header) {
                return error(400, "Bad request.", json);
            }
            if let Some(answer) = http::preflight(method, target, asked_method, asked_headers) {
                return answer;
            }
            let Some(shown) = http::raw_url_decode(http::shown_path(http::path_info(target)))
            else {
                return error(400, "Malformed URL.", json);
            };
            let answer = match body {
                None => error(413, "The POST data is too large.", json),
                // The appended middleware wrap the router, inside Laravel's CORS (P2R-731).
                // From `TrustProxies` on, the request reads through the trusted proxies.
                Some(body) => {
                    let trusted = request.clone().with_headers(headers, routes::TRUSTED);
                    // `url()` and `asset()` outside a view read it from here on (P2R-767).
                    CURRENT.with(|current| *current.borrow_mut() = Some(trusted.clone()));
                    routes::appended(&trusted, &|request: &http::Request| {
                        routed(request, method, target, headers, body, &origin, arrived, json)
                    })
                }
            };
            let answer = http::with_cors(answer, method, &shown);
            // The package stores the final answer in `terminate()`, after the appended
            // middleware, when its status and media type are still the route's (P2R-771).
            if let Some(pending) = PENDING_CACHE.with(|pending| pending.borrow_mut().take()) {
                cache_write(&pending, &answer);
            }
            answer
        })
    };
    let mut answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(pipeline))
        .unwrap_or_else(|payload| {
            // `getHost()` throws on a host P2R-712 refuses, which Laravel answers 400.
            if payload.is::<BadHost>() {
                error(400, "Bad request.", json)
            } else {
                error(500, "Server Error", json)
            }
        });
    // Laravel answers `HEAD` as `GET` and the server drops the body.
    if method == "HEAD" {
        answer.body.clear();
    }
    answer
}

/// What a request says of where it came from, as Symfony reads it once Laravel's
/// `TrustProxies` has run: through the `X-Forwarded-*` headers when the site trusts its
/// proxies, else from the `Host` header and the peer (P2R-732).
pub struct Origin {
    /// The value whose host P2R-712 checks: the first forwarded host, or the `Host`.
    host_header: Vec<u8>,
    /// Whether a trusted `X-Forwarded-Host` is sent with an empty first value, on which
    /// `getPort()` reads past the end of a string and Laravel answers 500 (P2R-732).
    empty_forwarded_host: bool,
    secure: bool,
    /// The host in lower case, without its port.
    host: String,
    /// The port as PHP's `(int)` reads it.
    port: i64,
    /// The client's address.
    ip: String,
    /// The forwarded prefix, without its trailing `/`.
    prefix: String,
}

impl Origin {
    fn of<'h>(header: &impl Fn(&str) -> Option<&'h [u8]>, peer: &str, trusted: bool) -> Origin {
        // `getTrustedValues()`: a trusted forwarded header that is sent gives its values,
        // split by `,` and trimmed, an empty first value included.
        let first = |name: &str| -> Option<String> {
            let value = header(name).filter(|_| trusted)?;
            let text = String::from_utf8_lossy(value);
            Some(text.split(',').next().unwrap_or_default().trim().to_owned())
        };
        let secure = first("X-Forwarded-Proto").is_some_and(|proto| {
            matches!(
                proto.to_ascii_lowercase().as_str(),
                "https" | "on" | "ssl" | "1"
            )
        });
        let forwarded_host = first("X-Forwarded-Host");
        let host_header = match &forwarded_host {
            Some(host) => host.as_bytes().to_vec(),
            None => header("Host").unwrap_or_default().to_vec(),
        };
        let shown = String::from_utf8_lossy(&host_header)
            .trim()
            .to_ascii_lowercase();
        let host = cut_port(&shown).to_owned();
        let default = if secure { 443 } else { 80 };
        // `getPort()`: what follows the first `:` after the last `]` of an IPv6 host, or
        // the last `:`, read by `(int)` unless PHP takes it as false (`""` or `"0"`).
        let port_of = |text: &str| -> i64 {
            let at = if text.starts_with('[') {
                let after = text.rfind(']').unwrap_or(0);
                text[after..].find(':').map(|at| at + after)
            } else {
                text.rfind(':')
            };
            match at.map(|at| &text[at + 1..]) {
                Some(digits) if !digits.is_empty() && digits != "0" => php_int(digits),
                _ => default,
            }
        };
        let port = match (first("X-Forwarded-Port"), &forwarded_host) {
            // Symfony reads the port as the host `0.0.0.0:<port>`.
            (Some(port), _) => port_of(&format!("0.0.0.0:{port}")),
            (None, Some(forwarded)) => port_of(forwarded),
            (None, None) => port_of(&String::from_utf8_lossy(header("Host").unwrap_or_default())),
        };
        let all = |name: &str| -> Vec<String> {
            header(name)
                .filter(|_| trusted)
                .map(|value| {
                    String::from_utf8_lossy(value)
                        .split(',')
                        .map(|part| part.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default()
        };
        let ip = client_ip(&all("X-Forwarded-For"), peer);
        let prefix = first("X-Forwarded-Prefix")
            .map(|prefix| prefix.trim_end_matches('/').to_owned())
            .unwrap_or_default();
        Origin {
            host_header,
            // `getPort()` reads the host only without a forwarded port.
            empty_forwarded_host: forwarded_host.is_some_and(|host| host.is_empty())
                && first("X-Forwarded-Port").is_none(),
            secure,
            host,
            port,
            ip,
            prefix,
        }
    }

    /// The host, scheme, port, client address and full URL of `target` as Symfony and
    /// Laravel read them, joined by `|`; `refused` for a host that P2R-712 refuses and
    /// `error` for an empty forwarded host, which Laravel answers with 500 (P2R-732). The
    /// tests compare it with PHP.
    pub fn described(
        headers: &[(String, Vec<u8>)],
        peer: &str,
        target: &str,
        trusted: bool,
    ) -> String {
        let header = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_slice())
        };
        let origin = Origin::of(&header, peer, trusted);
        if origin.empty_forwarded_host {
            return "error".to_owned();
        }
        if http::host_refused(&origin.host_header) {
            return "refused".to_owned();
        }
        let scheme = if origin.secure { "https" } else { "http" };
        format!(
            "{}|{scheme}|{}|{}|{}",
            origin.host,
            origin.port,
            origin.ip,
            full_url(&origin, target)
        )
    }

    /// `getSchemeAndHttpHost()`: the scheme, the host and a port that is not the default.
    fn scheme_and_host(&self) -> String {
        let (scheme, default) = if self.secure {
            ("https", 443)
        } else {
            ("http", 80)
        };
        if self.port == default {
            format!("{scheme}://{}", self.host)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
    }
}

/// A host without a last `:` that only digits follow, as `getHost()` cuts it.
fn cut_port(host: &str) -> &str {
    match host.rfind(':') {
        Some(at) if at + 1 < host.len() && host[at + 1..].bytes().all(|b| b.is_ascii_digit()) => {
            &host[..at]
        }
        _ => host,
    }
}

/// PHP's `(int)` of a string: its leading decimal digits after an optional sign, or 0.
fn php_int(text: &str) -> i64 {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().map_or(0, |number| sign * number)
}

/// The client's address as Symfony's `getClientIp()` gives it when every proxy is trusted:
/// the leftmost forwarded address, without the port of an IPv4 address or the brackets and
/// port of an IPv6 one, that `filter_var` reads as an address, else the peer (P2R-732).
fn client_ip(forwarded: &[String], peer: &str) -> String {
    forwarded
        .iter()
        .map(|value| {
            if let Some(rest) = value.strip_prefix('[') {
                // `substr($ip, 1, strpos($ip, ']', 1) - 1)`; without `]` PHP's length is -1.
                match rest.find(']') {
                    Some(end) => rest[..end].to_owned(),
                    // PHP drops the last byte; a text that is not ASCII is no address
                    // either way, so dropping the last character gives the same verdict.
                    None => {
                        let mut cut = rest.to_owned();
                        cut.pop();
                        cut
                    }
                }
            } else if value.find('.').is_some_and(|at| at > 0) && value.matches(':').count() == 1 {
                value.split(':').next().unwrap_or_default().to_owned()
            } else {
                value.clone()
            }
        })
        .find(|address| http::filter_ip(address.as_bytes()))
        .unwrap_or_else(|| peer.to_owned())
}

/// `config('<key>')` in a view: the value the server evaluated at start, as PHP's
/// `(string)` writes it, or `None` for null (P2R-753). The server checked the config at
/// start, so an error here cannot follow a start.
pub fn config_text(key: &str) -> Option<String> {
    let values = routes::site_config().ok()?;
    let (_, value) = values.into_iter().find(|(other, _)| *other == key)?;
    match value {
        setting::Value::Null => None,
        setting::Value::Bool(value) => Some(if value { "1" } else { "" }.to_owned()),
        setting::Value::Int(value) => Some(value.to_string()),
        setting::Value::Text(text) => Some(text),
        // The tool admits no key whose value is an array.
        setting::Value::List(_) => Some("Array".to_owned()),
    }
}

/// `config()->string(key, default)` (P2R-916), as Laravel's `Repository::string` gives it:
/// the text of the key, the default when no config file holds the key, else the message of
/// the `InvalidArgumentException` it throws.
pub fn config_string(key: &str, default: Option<&str>) -> Result<String, String> {
    let values = routes::site_config().unwrap_or_default();
    let kind = match values.into_iter().find(|(other, _)| *other == key) {
        Some((_, setting::Value::Text(text))) => return Ok(text),
        None => match default {
            Some(default) => return Ok(default.to_owned()),
            None => "NULL",
        },
        Some((_, setting::Value::Null)) => "NULL",
        Some((_, setting::Value::Bool(_))) => "boolean",
        Some((_, setting::Value::Int(_))) => "integer",
        Some((_, setting::Value::List(_))) => "array",
    };
    Err(format!(
        "Configuration value for key [{key}] must be a string, {kind} given."
    ))
}

/// `app()->isProduction()`: whether `app.env` is `production` (P2R-734, P2R-752). The
/// server checked the config at start, so an error here cannot follow a start.
pub fn is_production() -> bool {
    routes::site_config().is_ok_and(|values| {
        values.into_iter().any(|(key, value)| {
            key == "app.env" && value == setting::Value::Text("production".to_owned())
        })
    })
}

/// Whether the request expects JSON, as Laravel's `expectsJson()` reads its `Accept`,
/// `X-Requested-With` and `X-PJAX` (P2R-724).
fn expects_json(accept: Option<&[u8]>, requested_with: Option<&[u8]>, pjax: Option<&[u8]>) -> bool {
    let first = accept
        .map(|accept| accepted_first(&String::from_utf8_lossy(accept)))
        .unwrap_or_default();
    let ajax = requested_with == Some(b"XMLHttpRequest".as_slice());
    // `$this->headers->get('X-PJAX') == true`: a missing, empty or `0` value is false.
    let pjax = pjax.is_some_and(|value| !value.is_empty() && value != b"0");
    let any_type = first.is_empty() || first == "*/*" || first == "*";
    let wants = {
        let lower = first.to_ascii_lowercase();
        lower.contains("/json") || lower.contains("+json")
    };
    (ajax && !pjax && any_type) || wants
}

/// The first type of an `Accept` header after Symfony's `AcceptHeader` orders the types by
/// their `q`, highest first, keeping their order on a tie.
fn accepted_first(accept: &str) -> String {
    let mut items: Vec<(f64, usize, String)> = accept
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .enumerate()
        .map(|(index, item)| {
            let mut parts = item.split(';');
            let value = parts.next().unwrap_or_default().trim().to_owned();
            let quality = parts
                .filter_map(|part| part.split_once('='))
                .find(|(name, _)| name.trim() == "q")
                .and_then(|(_, q)| q.trim().parse::<f64>().ok())
                .unwrap_or(1.0);
            (quality, index, value)
        })
        .collect();
    items.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    items
        .into_iter()
        .next()
        .map(|(_, _, value)| value)
        .unwrap_or_default()
}

/// An error answer of a site app: Laravel's JSON when the request expects it, else the page
/// of `errors::<status>` or Symfony's page (P2R-724).
fn error(status: u16, message: &str, json: bool) -> Response {
    if json {
        return http::message(status, message);
    }
    let body = views::error_page(status).unwrap_or_else(|| {
        let text = match status {
            400 => "Bad Request",
            405 => "Method Not Allowed",
            413 => "Content Too Large",
            _ => "Internal Server Error",
        };
        views::symfony_page(status, text)
    });
    Response {
        status,
        headers: vec![
            ("Cache-Control", b"no-cache, private".to_vec()),
            ("Content-Type", b"text/html; charset=utf-8".to_vec()),
        ],
        body,
    }
}

/// The patterns of the routes, compiled once.
fn patterns() -> &'static [::regex::Regex] {
    static PATTERNS: OnceLock<Vec<::regex::Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        routes::ROUTES
            .iter()
            .map(|route| ::regex::Regex::new(route.pattern).expect("php2rust checked the pattern"))
            .collect()
    })
}

/// The route a request takes, or the router's own answer (P2R-722).
#[allow(clippy::too_many_arguments)]
fn routed(
    request: &http::Request,
    method: &str,
    target: &str,
    headers: &[(String, Vec<u8>)],
    body: &[u8],
    origin: &Origin,
    arrived: Instant,
    json: bool,
) -> Response {
    let info = http::path_info(target);
    // Laravel matches `rtrim($pathInfo, '/') ?: '/'` after `rawurldecode`.
    let trimmed = info.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    let decoded = http::raw_url_decode(trimmed).unwrap_or_default();
    let matches = |index: usize| patterns()[index].is_match(&decoded);
    let serves = |index: usize, verb: &str| routes::ROUTES[index].methods.contains(&verb);
    let count = routes::ROUTES.len();
    if let Some(index) = (0..count).find(|&index| serves(index, method) && matches(index)) {
        let route = &routes::ROUTES[index];
        if let Action::Health = route.action {
            let elapsed = arrived.elapsed().as_secs_f64() * 1000.0;
            return Response {
                status: 200,
                headers: vec![
                    ("Cache-Control", b"no-cache, private".to_vec()),
                    ("Content-Type", b"text/html; charset=utf-8".to_vec()),
                ],
                body: views::health_up(&settings().app_name, elapsed.round() as u128),
            };
        }
        // The decoded text of each parameter a controller's path captures (P2R-780).
        let values: Vec<String> = patterns()[index]
            .captures(&decoded)
            .map(|groups| {
                groups
                    .iter()
                    .skip(1)
                    .flatten()
                    .map(|group| group.as_str().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        return std::panic::catch_unwind(|| {
            web(route, method, target, headers, body, origin, json, &values)
        })
        .unwrap_or_else(|_| error(500, "Server Error", json));
    }
    let path = http::shown_path(info);
    let others: Vec<&str> = VERBS
        .into_iter()
        .filter(|verb| {
            *verb != method && (0..count).any(|index| serves(index, verb) && matches(index))
        })
        .collect();
    if others.is_empty() {
        // The site's own 404 view, outside the web group, so without a session (P2R-760).
        if let Some((_, view)) = routes::OWN_ERRORS.iter().find(|(status, _)| *status == 404)
            && !json
        {
            return Response {
                status: 404,
                headers: vec![
                    ("Cache-Control", b"no-cache, private".to_vec()),
                    ("Content-Type", b"text/html; charset=utf-8".to_vec()),
                ],
                body: view(request),
            };
        }
        return error(404, &format!("The route {path} could not be found."), json);
    }
    if method == "OPTIONS" {
        return Response {
            status: 200,
            headers: vec![
                ("Allow", others.join(",").into_bytes()),
                ("Cache-Control", b"no-cache, private".to_vec()),
                ("Content-Type", b"text/html; charset=utf-8".to_vec()),
            ],
            body: String::new(),
        };
    }
    let text = format!(
        "The {method} method is not supported for route {path}. Supported methods: {}.",
        others.join(", ")
    );
    let mut answer = error(405, &text, json);
    answer
        .headers
        .insert(0, ("Allow", others.join(", ").into_bytes()));
    answer
}

/// The answer of a route of `routes/web.php` through the `web` group (P2R-723, P2R-725).
fn web(
    route: &Route,
    method: &str,
    target: &str,
    headers: &[(String, Vec<u8>)],
    body: &[u8],
    origin: &Origin,
    json: bool,
    values: &[String],
) -> Response {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_slice())
    };
    let settings = settings();
    let cookies = request_cookies(header("Cookie").unwrap_or_default(), &settings.key);
    let mut session = Session::start(
        cookies
            .iter()
            .find(|(name, _)| *name == settings.cookie)
            .map(|(_, value)| value.as_str()),
    );
    // Laravel's lottery of 2 in 100 deletes expired sessions.
    if random_below(100) < 2 {
        let oldest = i64::try_from(now() - LIFETIME_MINUTES * 60).unwrap_or(i64::MAX);
        database::connection()
            .execute(
                "delete from \"sessions\" where \"last_activity\" <= ?",
                [oldest],
            )
            .expect("a delete from the sessions table that artisan migrate made");
    }
    let content_type = String::from_utf8_lossy(header("Content-Type").unwrap_or_default());
    let request = http::Request::new(method, target, &content_type, body);
    let reading = matches!(method, "GET" | "HEAD" | "OPTIONS");
    let same_origin = header("Sec-Fetch-Site") == Some(b"same-origin".as_slice());
    // `tokensMatch` needs the session's token to be a string.
    let token = session.text("_token").map(str::to_owned);
    let matched = match (&token, sent_token(&request, &header, &settings.key)) {
        (Some(token), Some(sent)) => hash_equals(token.as_bytes(), sent.as_bytes()),
        _ => false,
    };
    let token = token.unwrap_or_default();
    let mut answer = if reading || same_origin || matched {
        // The response cache answers from its store, or stores the answer (P2R-771).
        let key = cache_key(route, method, headers, origin, target);
        let hit = key.as_deref().and_then(|key| cache_read(key, &token));
        let stored = hit.is_some();
        let mut answer = hit.unwrap_or_else(|| match route.action {
            Action::Redirect(to) => redirect(to),
            // A view's page, which reads the request through the trusted proxies (P2R-761).
            // A controller's page gets the path's parameters too (P2R-780).
            Action::View(_)
            | Action::Page(_)
            | Action::Thrown(_)
            | Action::Text(..)
            | Action::Redirected(_) => {
                let mut request = request.clone().with_headers(headers, routes::TRUSTED);
                request.token.clone_from(&token);
                request.ip = Some(origin.ip.clone());
                session.lend_to(&mut request);
                FLASHED.with(|flashed| flashed.borrow_mut().clear());
                let page = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match route.action {
                        Action::View(view) => Ok(view(&request)),
                        Action::Page(page) => Ok(page(&request, values)),
                        Action::Thrown(page) | Action::Text(page, ..) | Action::Redirected(page) => {
                            page(&request, values)
                        }
                        _ => Ok(String::new()),
                    }
                }));
                match page {
                    // The session takes the flash data, and the answer is Laravel's
                    // `RedirectResponse` (P2R-903).
                    Ok(Ok(to)) if matches!(route.action, Action::Redirected(_)) => {
                        let flashed = FLASHED.with(|flashed| flashed.take());
                        let mut at = 0;
                        while let Some(flash) = flashed.get(at) {
                            at += 1;
                            match flash {
                                Flash::With(key, value) => {
                                    session.flash(key, Value::Text(value.clone()));
                                }
                                Flash::Input => {
                                    let old = request
                                        .inputs()
                                        .iter()
                                        .map(|(key, value)| (array_key(key), session_value(value)))
                                        .collect();
                                    session.flash("_old_input", Value::Array(old));
                                }
                                // One `withErrors` call: its pairs, a later one of a key
                                // in the place of the first, as a PHP array literal keeps it.
                                Flash::Error { key, message, .. } => {
                                    let mut bag = vec![(key.clone(), vec![message.clone()])];
                                    while let Some(Flash::Error {
                                        first: false,
                                        key,
                                        message,
                                    }) = flashed.get(at)
                                    {
                                        at += 1;
                                        match bag.iter_mut().find(|(other, _)| other == key) {
                                            Some(pair) => pair.1 = vec![message.clone()],
                                            None => bag.push((key.clone(), vec![message.clone()])),
                                        }
                                    }
                                    session.flash("errors", error_bag(&bag));
                                }
                            }
                        }
                        let mut answer = redirect_to(to, 302);
                        answer
                            .headers
                            .insert(0, ("Cache-Control", b"no-cache, private".to_vec()));
                        answer
                    }
                    Ok(Ok(body)) => match route.action {
                        // The text's own status and headers, then Laravel's `Cache-Control`
                        // (P2R-792).
                        Action::Text(_, status, given) => {
                            let mut headers: Vec<(&'static str, Vec<u8>)> = given
                                .iter()
                                .map(|(name, value)| (*name, value.as_bytes().to_vec()))
                                .collect();
                            headers.push(("Cache-Control", b"no-cache, private".to_vec()));
                            Response {
                                status,
                                headers,
                                body,
                            }
                        }
                        _ => Response {
                            status: 200,
                            headers: vec![
                                ("Cache-Control", b"no-cache, private".to_vec()),
                                ("Content-Type", b"text/html; charset=utf-8".to_vec()),
                            ],
                            body,
                        },
                    },
                    // A failed validation redirects back with the old input and the errors,
                    // which `ValidationException`'s handler flashes (P2R-905).
                    Ok(Err((VALIDATION, _))) => {
                        let failed = INVALID.with(|invalid| invalid.take());
                        let old = request
                            .inputs()
                            .iter()
                            .filter(|(key, _)| {
                                !["current_password", "password", "password_confirmation"]
                                    .contains(&key.as_str())
                            })
                            .map(|(key, value)| (array_key(key), session_value(value)))
                            .collect();
                        session.flash("_old_input", Value::Array(old));
                        session.flash("errors", error_bag(&failed));
                        let previous = session.previous_url().map(str::to_owned);
                        let mut answer = redirect_to(previous_url(&request, previous.as_deref()), 302);
                        answer
                            .headers
                            .insert(0, ("Cache-Control", b"no-cache, private".to_vec()));
                        answer
                    }
                    // Laravel turns a missing model into its 404 inside the web group, so
                    // the session's cookies follow (P2R-783).
                    Ok(Err((MODEL_NOT_FOUND, message))) => {
                        status_page(404, &message, json, &request)
                    }
                    // Any other exception, and a panic, is Laravel's 500 inside the web
                    // group, which the session's cookies follow too (P2R-788).
                    Ok(Err((class, message))) => {
                        eprintln!("{class}: {message}");
                        status_page(500, "Server Error", json, &request)
                    }
                    Err(_) => status_page(500, "Server Error", json, &request),
                }
            }
            _ => Response {
                status: 410,
                headers: vec![
                    ("Cache-Control", b"no-cache, private".to_vec()),
                    ("Content-Type", b"text/html; charset=utf-8".to_vec()),
                ],
                body: String::new(),
            },
        });
        // An XHR reads the cache but is never stored (`shouldCacheRequest`).
        let xhr = header("X-Requested-With") == Some(b"XMLHttpRequest".as_slice());
        if let Some(key) = key.filter(|_| !stored && !xhr) {
            cache_pending(key, &answer, &token);
        }
        answer.headers.push((
            "Set-Cookie",
            cookie_header("XSRF-TOKEN", &token, false, origin.secure, &settings.key),
        ));
        answer
    } else {
        // The site's own 419 view renders inside the web group, through the trusted
        // proxies and with the session (P2R-788).
        let mut request = request.clone().with_headers(headers, routes::TRUSTED);
        request.token.clone_from(&token);
        session.lend_to(&mut request);
        status_page(419, "CSRF token mismatch.", json, &request)
    };
    let ajax = header("X-Requested-With") == Some(b"XMLHttpRequest".as_slice());
    let prefetch = ["X-Moz", "Purpose", "Sec-Purpose"]
        .iter()
        .any(|name| header(name).is_some_and(|value| value.eq_ignore_ascii_case(b"prefetch")));
    if method == "GET" && !ajax && !prefetch {
        let url = full_url(origin, target);
        session.put("_previous", "url", Value::Text(url));
        session.put("_previous", "route", Value::Null);
    }
    session.save(&origin.ip, header("User-Agent").unwrap_or_default());
    let id = session.id.clone();
    answer.headers.push((
        "Set-Cookie",
        cookie_header(&settings.cookie, &id, true, origin.secure, &settings.key),
    ));
    answer
}

/// The token a request sends: its `_token` input, else `X-CSRF-TOKEN`, else the decrypted
/// `X-XSRF-TOKEN` without its prefix, as `PreventRequestForgery` reads them; `None` when the
/// token is not a string.
fn sent_token<'h>(
    request: &http::Request,
    header: &impl Fn(&str) -> Option<&'h [u8]>,
    key: &[u8],
) -> Option<String> {
    // `?:` takes the header when the input is falsy: missing, null, "", "0" or false.
    let input = request.value("_token");
    let falsy = match input {
        None | Some(Input::Null) | Some(Input::Bool(false)) => true,
        Some(Input::Text(text)) => text.is_empty() || text == "0",
        Some(Input::Int(value)) => *value == 0,
        Some(Input::Float(value)) => *value == 0.0,
        Some(Input::Array(items)) => items.is_empty(),
        Some(Input::Bool(true)) => false,
    };
    if !falsy {
        return match input {
            Some(Input::Text(text)) => Some(text.clone()),
            _ => None,
        };
    }
    if let Some(value) = header("X-CSRF-TOKEN").filter(|value| !value.is_empty() && *value != b"0")
    {
        return String::from_utf8(value.to_vec()).ok();
    }
    let xsrf = header("X-XSRF-TOKEN").filter(|value| !value.is_empty())?;
    // `CookieValuePrefix::remove` drops the first 41 bytes; a failed decryption gives "".
    let plain = decrypt(key, xsrf).unwrap_or_default();
    Some(String::from_utf8_lossy(plain.get(41..).unwrap_or_default()).into_owned())
}

/// The answer of `Route::permanentRedirect` to `to` (P2R-725).
fn redirect(to: &'static str) -> Response {
    redirect_to(to.to_owned(), 301)
}

/// The panic of `host()` on a host that P2R-712 refuses, which the pipeline answers 400.
struct BadHost;

/// The headers of `request` as a lookup by name in any letter case.
fn header_of<'r>(request: &'r http::Request, name: &str) -> Option<&'r [u8]> {
    request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_slice())
}

/// `$request->query->has('<key>')`: the query, read as PHP's `parse_str` reads it into
/// `$_GET`, holds the key (P2R-740).
pub fn query_has(request: &http::Request, key: &str) -> bool {
    request.query.iter().any(|(other, _)| other == key)
}

/// `$request->headers->get('<name>')`: the header's value as sent, or `None` (P2R-740).
pub fn header(request: &http::Request, name: &str) -> Option<String> {
    header_of(request, name).map(|value| String::from_utf8_lossy(value).into_owned())
}

/// `$request->getHost()`: the host of P2R-732, through the proxies when the request is
/// read after `TrustProxies`; a host that P2R-712 refuses throws, as Symfony's does
/// (P2R-740).
pub fn host(request: &http::Request) -> String {
    let lookup = |name: &str| header_of(request, name);
    let origin = Origin::of(&lookup, "", request.trusted);
    if http::host_refused(&origin.host_header) {
        std::panic::panic_any(BadHost);
    }
    origin.host
}

/// `$request->getPathInfo()`: the path as sent, without `/index.php` and not decoded
/// (P2R-740).
pub fn path_info(request: &http::Request) -> String {
    http::path_info(&request.target).to_owned()
}

/// `$request->getQueryString()`: the query as `normalizeQueryString` writes it, or `None`
/// when that is empty (P2R-740).
pub fn query_string(request: &http::Request) -> Option<String> {
    let target = request.target.split('#').next().unwrap_or_default();
    let query = target.split_once('?').map_or("", |(_, query)| query);
    Some(normalized_query(query.as_bytes())).filter(|query| !query.is_empty())
}

/// `$request->getRequestUri()`: the request target as sent, its query included (P2R-740).
pub fn request_uri(request: &http::Request) -> String {
    request.target.clone()
}

/// `response('', <status>)` in a site's middleware: the status, an empty body, Laravel's
/// `Cache-Control` and the `Content-Type` PHP adds to an answer Laravel did not prepare
/// (P2R-742).
pub fn bare(status: u16) -> Response {
    Response {
        status,
        headers: vec![
            ("Cache-Control", b"no-cache, private".to_vec()),
            ("Content-Type", b"text/html; charset=UTF-8".to_vec()),
        ],
        body: String::new(),
    }
}

/// `new RedirectResponse($to, $status)` of Symfony: `Location`, its own `Content-Type`, no
/// `Cache-Control`, and its page for `to` (P2R-725, P2R-742).
pub fn redirect_to(to: String, status: u16) -> Response {
    let shown = to
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    Response {
        status,
        headers: vec![
            ("Location", to.as_bytes().to_vec()),
            ("Content-Type", b"text/html; charset=utf-8".to_vec()),
        ],
        body: format!(
            "<!DOCTYPE html>\n<html>\n    <head>\n        <meta charset=\"UTF-8\" />\n        <meta http-equiv=\"refresh\" content=\"0;url='{shown}'\" />\n\n        <title>Redirecting to {shown}</title>\n    </head>\n    <body>\n        Redirecting to <a href=\"{shown}\">{shown}</a>.\n    </body>\n</html>"
        ),
    }
}

/// The request's full URL as `fullUrl()` writes it: `http://`, the `Host` header as
/// Symfony's `getHttpHost()` gives it (in lower case, without a port of 80), the path
/// without its trailing `/`, and the query string as `normalizeQueryString` writes it
/// (P2R-723).
fn full_url(origin: &Origin, target: &str) -> String {
    let info = http::path_info(target);
    // `url()` trims every `/` at the end of the whole URL, also of `http://` when the host
    // and the path are empty.
    let url = format!("{}{}{info}", origin.scheme_and_host(), origin.prefix);
    let url = url.trim_end_matches('/');
    let query = target
        .split('#')
        .next()
        .unwrap_or_default()
        .split_once('?')
        .map(|(_, query)| query);
    let normalized = query
        .map(|query| normalized_query(query.as_bytes()))
        .unwrap_or_default();
    if normalized.is_empty() {
        url.to_owned()
    } else {
        let question = if format!("{}{info}", origin.prefix) == "/" {
            "/?"
        } else {
            "?"
        };
        format!("{url}{question}{normalized}")
    }
}

/// A key of a PHP array: an int, or the bytes of a string that is no decimal int.
#[derive(Clone, Debug, PartialEq)]
enum ArrayKey {
    Int(i64),
    Text(Vec<u8>),
}

impl ArrayKey {
    /// The key PHP makes of `bytes`: an int for a canonical decimal int, as `$a["5"]` is
    /// `$a[5]`.
    fn of(bytes: Vec<u8>) -> ArrayKey {
        let digits = bytes.strip_prefix(b"-").unwrap_or(&bytes);
        let canonical = !digits.is_empty()
            && digits.iter().all(u8::is_ascii_digit)
            && (digits == b"0" || digits[0] != b'0')
            && bytes != b"-0";
        match std::str::from_utf8(&bytes).ok().filter(|_| canonical) {
            Some(text) => text
                .parse()
                .map_or(ArrayKey::Text(bytes.clone()), ArrayKey::Int),
            None => ArrayKey::Text(bytes),
        }
    }

    /// The key as `http_build_query` writes it with `PHP_QUERY_RFC3986`.
    fn shown(&self) -> String {
        match self {
            ArrayKey::Int(number) => number.to_string(),
            ArrayKey::Text(bytes) => raw_url_encode(bytes),
        }
    }
}

/// Symfony's `Request::normalizeQueryString` of `query` (P2R-723): each key's base name
/// hex-encoded and the rest given to PHP's `parse_str`, the keys decoded, the top level
/// sorted by `ksort`, and the whole written by `http_build_query` with `PHP_QUERY_RFC3986`.
/// A key in brackets that is not UTF-8 is left out, a known difference (P2R-60).
pub fn normalized_query(query: &[u8]) -> String {
    if query.is_empty() {
        return String::new();
    }
    // `HeaderUtils::parseQuery`, which keeps the bytes of a base name that `parse_str`
    // would change.
    let mut encoded: Vec<Vec<u8>> = Vec::new();
    for pair in query.split(|&byte| byte == b'&') {
        let pair = pair.split(|&byte| byte == 0).next().unwrap_or_default();
        let (key, value) = match pair.iter().position(|&byte| byte == b'=') {
            Some(at) => (url_decode(&pair[..at]), &pair[at..]),
            None => (url_decode(pair), &b""[..]),
        };
        let key = key.split(|&byte| byte == 0).next().unwrap_or_default();
        let key = &key[key.iter().take_while(|&&byte| byte == b' ').count()..];
        let mut part = match key.iter().position(|&byte| byte == b'[') {
            Some(at) => format!("{}{}", hex(&key[..at]), raw_url_encode(&key[at..])),
            None => hex(key),
        };
        // The value goes through as hex too, so its bytes need not be UTF-8; `parse_str`
        // decodes a value as `urldecode` does and does nothing else with it.
        if let Some(value) = value.strip_prefix(b"=") {
            part.push('=');
            part.push_str(&hex(&url_decode(value)));
        }
        encoded.push(part.into_bytes());
    }
    let mut items: Vec<(ArrayKey, Input)> = Vec::new();
    for (key, value) in http::parse_str(&encoded.join(&b'&')) {
        // The base name is hex; a `[` that `parse_str` found unclosed became `_`.
        let bytes = match key.find('_') {
            Some(at) => {
                let mut bytes = unhex(&key[..at]);
                bytes.push(b'[');
                bytes.extend_from_slice(key[at + 1..].as_bytes());
                bytes
            }
            None => unhex(&key),
        };
        let key = ArrayKey::of(bytes);
        match items.iter_mut().find(|(other, _)| *other == key) {
            Some(item) => item.1 = value,
            None => items.push((key, value)),
        }
    }
    // `ksort` is stable from PHP 8 and compares two keys as `zend_compare` does: an int
    // with a string as its decimal text with that string, two strings as PHP 8 does.
    let text = |key: &ArrayKey| match key {
        ArrayKey::Int(number) => number.to_string(),
        ArrayKey::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    };
    items.sort_by(|(a, _), (b, _)| match (a, b) {
        (ArrayKey::Int(a), ArrayKey::Int(b)) => a.cmp(b),
        _ => php_compare(&text(a), &text(b)),
    });
    let mut out = Vec::new();
    built_query(&items, None, &mut out);
    out.join("&")
}

/// `http_build_query` of `items` below the encoded key `prefix`, each pair added to `out`.
fn built_query(items: &[(ArrayKey, Input)], prefix: Option<&str>, out: &mut Vec<String>) {
    for (key, value) in items {
        let name = match prefix {
            Some(prefix) => format!("{prefix}%5B{}%5D", key.shown()),
            None => key.shown(),
        };
        match value {
            Input::Text(text) => out.push(format!("{name}={}", raw_url_encode(&unhex(text)))),
            Input::Array(inner) => {
                let inner: Vec<(ArrayKey, Input)> = inner
                    .iter()
                    .map(|(key, value)| (ArrayKey::of(key.clone().into_bytes()), value.clone()))
                    .collect();
                built_query(&inner, Some(&name), out);
            }
            // `parse_str` gives strings and arrays only.
            _ => {}
        }
    }
}

/// PHP's `hex2bin` of hex digits that `bin2hex` wrote.
fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .filter_map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

/// PHP's `urldecode`: `+` as a space and `%XX` as its byte.
fn url_decode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let hex = |byte: u8| char::from(byte).to_digit(16);
        match text[at] {
            b'+' => out.push(b' '),
            b'%' if at + 2 < text.len() => match (hex(text[at + 1]), hex(text[at + 2])) {
                (Some(high), Some(low)) => {
                    out.push(u8::try_from(high * 16 + low).unwrap_or_default());
                    at += 2;
                }
                _ => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        at += 1;
    }
    out
}

/// PHP's `rawurlencode`: every byte but letters, digits and `-_.~` as `%XX`.
fn raw_url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The request's cookies as PHP reads `$_COOKIE` (split by `;`, leading whitespace dropped,
/// the value `urldecode`d, the first of a name kept), each decrypted and checked as
/// `EncryptCookies` does; a cookie that fails is left out (P2R-723).
fn request_cookies(header: &[u8], key: &[u8]) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for pair in header.split(|&byte| byte == b';') {
        let start = pair
            .iter()
            .position(|byte| !b" \t\r\n\x0b\x0c".contains(byte))
            .unwrap_or(pair.len());
        let pair = &pair[start..];
        if pair.is_empty() {
            continue;
        }
        let (name, value) = match pair.iter().position(|&byte| byte == b'=') {
            Some(at) => (&pair[..at], &pair[at + 1..]),
            None => (pair, &b""[..]),
        };
        let name = String::from_utf8_lossy(name).into_owned();
        if found.iter().any(|(other, _)| *other == name) {
            continue;
        }
        let value = url_decode(value);
        let Some(plain) = decrypt(key, &value) else {
            continue;
        };
        let prefix = format!("{}|", hex(&hmac_sha1(key, format!("{name}v2").as_bytes())));
        if let Some(rest) = plain.strip_prefix(prefix.as_bytes()) {
            found.push((name, String::from_utf8_lossy(rest).into_owned()));
        }
    }
    found
}

/// A `Set-Cookie` value as Symfony's `Cookie` writes it, encrypted as `EncryptCookies` does,
/// for the session's lifetime (P2R-723).
fn cookie_header(name: &str, value: &str, http_only: bool, secure: bool, key: &[u8]) -> Vec<u8> {
    let prefix = hex(&hmac_sha1(key, format!("{name}v2").as_bytes()));
    let payload = encrypt(key, format!("{prefix}|{value}").as_bytes());
    let expires = gmdate(now() + LIFETIME_MINUTES * 60);
    let max_age = LIFETIME_MINUTES * 60;
    // A cookie without a `secure` setting takes the request's, as Symfony's `prepare` does
    // (P2R-732).
    let secure = if secure { "; secure" } else { "" };
    let only = if http_only { "; httponly" } else { "" };
    format!(
        "{name}={}; expires={expires}; Max-Age={max_age}; path=/{secure}{only}; samesite=lax",
        raw_url_encode(payload.as_bytes())
    )
    .into_bytes()
}

/// The time in whole seconds since the Unix epoch.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// `gmdate('D, d M Y H:i:s T', $time)`.
fn gmdate(time: u64) -> String {
    let days = time / 86_400;
    let seconds = time % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = i64::try_from(days).unwrap_or_default() + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days % 7) as usize];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{weekday}, {day:02} {} {year} {:02}:{:02}:{:02} GMT",
        months[(month - 1) as usize],
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// A number below `bound` from the system's random source.
fn random_below(bound: u32) -> u32 {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    u32::from_le_bytes(bytes) % bound
}

/// `Str::random($length)`: ASCII letters and digits from random bytes.
fn random_text(length: usize) -> String {
    let mut out = String::new();
    while out.len() < length {
        let size = length - out.len();
        let mut bytes = vec![0u8; size.div_ceil(3) * 3];
        getrandom::fill(&mut bytes).expect("the system gives random bytes");
        let text: String = STANDARD
            .encode(&bytes)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(size)
            .collect();
        out.push_str(&text);
    }
    out
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac =
        <Hmac<sha2::Sha256>>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<sha1::Sha1>>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// PHP's `hash_equals`: false at once for another length, else a comparison whose time does
/// not depend on where the bytes differ, so a guess of a MAC or token learns nothing.
fn hash_equals(known: &[u8], given: &[u8]) -> bool {
    known.len() == given.len()
        && known
            .iter()
            .zip(given)
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

/// Laravel's `Encrypter::encrypt($plain, false)` under AES-256-CBC: the base64 of
/// `{"iv":..,"value":..,"mac":..,"tag":""}` with slashes unescaped.
fn encrypt(key: &[u8], plain: &[u8]) -> String {
    let mut iv = [0u8; 16];
    getrandom::fill(&mut iv).expect("the system gives random bytes");
    let cipher = <cbc::Encryptor<aes::Aes256>>::new_from_slices(key, &iv)
        .expect("a 32-byte key and a 16-byte IV");
    let value = STANDARD.encode(cipher.encrypt_padded_vec_mut::<Pkcs7>(plain));
    let iv = STANDARD.encode(iv);
    let mac = hex(&hmac_sha256(key, format!("{iv}{value}").as_bytes()));
    STANDARD.encode(format!(
        "{{\"iv\":\"{iv}\",\"value\":\"{value}\",\"mac\":\"{mac}\",\"tag\":\"\"}}"
    ))
}

/// Laravel's `Encrypter::decrypt($payload, false)`: `None` where it throws.
fn decrypt(key: &[u8], payload: &[u8]) -> Option<Vec<u8>> {
    let json = String::from_utf8(php_base64_decode(payload, false)?).ok()?;
    let Some(Input::Array(fields)) = http::decode_json(&json) else {
        return None;
    };
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    let text = |name: &str| match field(name) {
        Some(Input::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let (iv, value, mac) = (text("iv")?, text("value")?, text("mac")?);
    // A `tag` other than a string, or one that is not empty, is refused for CBC.
    match field("tag") {
        None | Some(Input::Null) => {}
        Some(Input::Text(tag)) if tag.is_empty() => {}
        _ => return None,
    }
    if php_base64_decode(iv.as_bytes(), true)?.len() != 16 {
        return None;
    }
    let expected = hex(&hmac_sha256(key, format!("{iv}{value}").as_bytes()));
    if !hash_equals(expected.as_bytes(), mac.as_bytes()) {
        return None;
    }
    let iv = php_base64_decode(iv.as_bytes(), false)?;
    let sealed = php_base64_decode(value.as_bytes(), false)?;
    let cipher = <cbc::Decryptor<aes::Aes256>>::new_from_slices(key, &iv).ok()?;
    cipher.decrypt_padded_vec_mut::<Pkcs7>(&sealed).ok()
}

/// PHP's `base64_decode`: in `strict` mode a byte outside the alphabet, other than
/// whitespace, or wrong padding fails; otherwise such bytes are skipped.
fn php_base64_decode(text: &[u8], strict: bool) -> Option<Vec<u8>> {
    let value = |byte: u8| match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::new();
    let (mut index, mut padding, mut pending) = (0usize, 0usize, 0u8);
    for &byte in text {
        if byte == b'=' {
            padding += 1;
            continue;
        }
        let Some(bits) = value(byte) else {
            if strict && !b" \t\r\n".contains(&byte) {
                return None;
            }
            continue;
        };
        if strict && padding > 0 {
            return None;
        }
        match index % 4 {
            0 => pending = bits << 2,
            1 => {
                out.push(pending | bits >> 4);
                pending = (bits & 0x0f) << 4;
            }
            2 => {
                out.push(pending | bits >> 2);
                pending = (bits & 0x03) << 6;
            }
            _ => out.push(pending | bits),
        }
        index += 1;
    }
    if strict && (index % 4 == 1 || (padding > 0 && (padding > 2 || (index + padding) % 4 != 0))) {
        return None;
    }
    Some(out)
}

/// A value of a session attribute, as PHP's `serialize` writes it.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Null,
    Bool(bool),
    Int(i64),
    /// A float of a JSON body's old input (P2R-905).
    Float(f64),
    Text(String),
    Array(Vec<(Key, Value)>),
    /// An object's class and properties, a protected one's name as `\0*\0<name>`, such as
    /// the error bag a failed validation flashes (P2R-905).
    Object(String, Vec<(Key, Value)>),
}

#[derive(Clone, Debug, PartialEq)]
enum Key {
    Int(i64),
    Text(String),
}

/// The session of a request in the database driver (P2R-723).
struct Session {
    id: String,
    attributes: Vec<(String, Value)>,
    /// Whether a row of this id was read, so saving it updates the row.
    exists: bool,
}

impl Session {
    /// The session whose id the session cookie gives, or a new one, with a `_token`.
    fn start(cookie: Option<&str>) -> Session {
        let valid = cookie
            .filter(|id| id.len() == 40 && id.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        let mut session = Session {
            id: valid.map_or_else(|| random_text(40), str::to_owned),
            attributes: Vec::new(),
            exists: false,
        };
        if valid.is_some() {
            let row: Option<(Option<String>, Option<i64>)> = database::connection()
                .query_row(
                    "select * from \"sessions\" where \"id\" = ? limit 1",
                    [&session.id],
                    |row| Ok((row.get("payload")?, row.get("last_activity")?)),
                )
                .ok();
            if let Some((payload, last_activity)) = row {
                session.exists = true;
                let oldest = now().saturating_sub(LIFETIME_MINUTES * 60);
                let expired = last_activity
                    .is_some_and(|last| last < i64::try_from(oldest).unwrap_or(i64::MAX));
                if !expired {
                    let bytes = payload
                        .map(|payload| {
                            php_base64_decode(payload.as_bytes(), false).unwrap_or_default()
                        })
                        .unwrap_or_default();
                    if let Some(Value::Array(items)) = unserialize(&bytes) {
                        for (key, value) in items {
                            let key = match key {
                                Key::Int(number) => number.to_string(),
                                Key::Text(text) => text,
                            };
                            session.attributes.push((key, value));
                        }
                    }
                }
            }
        }
        // `has('_token')` is false for a missing or null value, and `regenerateToken` puts a
        // new one in its place.
        let token = Value::Text(random_text(40));
        match session
            .attributes
            .iter_mut()
            .find(|(key, _)| key == "_token")
        {
            Some((_, value @ Value::Null)) => *value = token,
            Some(_) => {}
            None => session.attributes.push(("_token".to_owned(), token)),
        }
        session
    }

    /// Gives a view's request the session's strings and the flashed old input (P2R-763).
    fn lend_to(&self, request: &mut http::Request) {
        for (key, value) in &self.attributes {
            match value {
                Value::Text(text) => request.session.push((key.clone(), text.clone())),
                Value::Array(items) if key == "_old_input" => {
                    for (item, value) in items {
                        match (item, value) {
                            (Key::Text(item), Value::Text(text)) => {
                                request.old.push((item.clone(), Some(text.clone())));
                            }
                            (Key::Text(item), Value::Array(_)) => {
                                request.old.push((item.clone(), None));
                            }
                            _ => {}
                        }
                    }
                }
                // The default bag of a `ViewErrorBag`, which `@error` reads (P2R-905).
                Value::Object(class, bags) if key == "errors" && class == VIEW_ERROR_BAG => {
                    request.errors = error_messages(bags);
                }
                _ => {}
            }
        }
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(other, _)| other == key)
            .and_then(|(_, value)| match value {
                Value::Text(text) => Some(text.as_str()),
                _ => None,
            })
    }

    /// `$session->put('<outer>.<inner>', $value)`.
    fn put(&mut self, outer: &str, inner: &str, value: Value) {
        let entry = match self.attributes.iter().position(|(key, _)| key == outer) {
            Some(at) => &mut self.attributes[at].1,
            None => {
                self.attributes
                    .push((outer.to_owned(), Value::Array(Vec::new())));
                &mut self.attributes.last_mut().expect("just pushed").1
            }
        };
        if !matches!(entry, Value::Array(_)) {
            *entry = Value::Array(Vec::new());
        }
        if let Value::Array(items) = entry {
            let key = Key::Text(inner.to_owned());
            match items.iter_mut().find(|(other, _)| *other == key) {
                Some(item) => item.1 = value,
                None => items.push((key, value)),
            }
        }
    }

    /// The session's `_previous.url`, which the last `GET` put (P2R-723, P2R-905).
    fn previous_url(&self) -> Option<&str> {
        match self.attributes.iter().find(|(key, _)| key == "_previous") {
            Some((_, Value::Array(items))) => items.iter().find_map(|(key, value)| match (key, value) {
                (Key::Text(key), Value::Text(url)) if key == "url" => Some(url.as_str()),
                _ => None,
            }),
            _ => None,
        }
    }

    /// `$session->flash('<key>', $value)`: the value, the key added to `_flash.new` once and
    /// taken out of `_flash.old` (P2R-903).
    fn flash(&mut self, key: &str, value: Value) {
        self.attributes.retain(|(other, _)| other != key);
        self.attributes.push((key.to_owned(), value));
        let list = |inner: &str, attributes: &[(String, Value)]| -> Vec<Value> {
            match attributes.iter().find(|(other, _)| other == "_flash") {
                Some((_, Value::Array(flash))) => match flash
                    .iter()
                    .find(|(other, _)| *other == Key::Text(inner.to_owned()))
                {
                    Some((_, Value::Array(items))) => {
                        items.iter().map(|(_, value)| value.clone()).collect()
                    }
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        };
        let listed = |values: Vec<Value>| {
            Value::Array(
                values
                    .into_iter()
                    .enumerate()
                    .map(|(at, value)| (Key::Int(i64::try_from(at).unwrap_or(i64::MAX)), value))
                    .collect(),
            )
        };
        let mut new = list("new", &self.attributes);
        if !new.contains(&Value::Text(key.to_owned())) {
            new.push(Value::Text(key.to_owned()));
        }
        let mut old = list("old", &self.attributes);
        old.retain(|value| *value != Value::Text(key.to_owned()));
        self.put("_flash", "new", listed(new));
        self.put("_flash", "old", listed(old));
    }

    /// Ages the flash data and writes the row, as `Store::save` and the database handler do.
    fn save(&mut self, peer: &str, user_agent: &[u8]) {
        let old: Vec<String> = match self.attributes.iter().find(|(key, _)| key == "_flash") {
            Some((_, Value::Array(flash))) => match flash
                .iter()
                .find(|(key, _)| *key == Key::Text("old".to_owned()))
            {
                Some((_, Value::Array(items))) => items
                    .iter()
                    .filter_map(|(_, value)| match value {
                        Value::Text(text) => Some(text.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        self.attributes.retain(|(key, _)| !old.contains(key));
        let new = match self.attributes.iter().find(|(key, _)| key == "_flash") {
            Some((_, Value::Array(flash))) => flash
                .iter()
                .find(|(key, _)| *key == Key::Text("new".to_owned()))
                .map_or(Value::Array(Vec::new()), |(_, value)| value.clone()),
            _ => Value::Array(Vec::new()),
        };
        self.put("_flash", "old", new);
        self.put("_flash", "new", Value::Array(Vec::new()));
        let payload = STANDARD.encode(serialize(&Value::Array(
            self.attributes
                .iter()
                .map(|(key, value)| (Key::Text(key.clone()), value.clone()))
                .collect(),
        )));
        let agent: Vec<u8> = user_agent.iter().copied().take(500).collect();
        let agent = String::from_utf8_lossy(&agent).into_owned();
        let time = i64::try_from(now()).unwrap_or(i64::MAX);
        let connection = database::connection();
        let parameters =
            ::rusqlite::params![payload, time, Option::<i64>::None, peer, agent, self.id];
        let sql = if self.exists {
            "update \"sessions\" set \"payload\" = ?1, \"last_activity\" = ?2, \"user_id\" = ?3, \"ip_address\" = ?4, \"user_agent\" = ?5 where \"id\" = ?6"
        } else {
            "insert into \"sessions\" (\"payload\", \"last_activity\", \"user_id\", \"ip_address\", \"user_agent\", \"id\") values (?1, ?2, ?3, ?4, ?5, ?6)"
        };
        connection
            .execute(sql, parameters)
            .expect("a write to the sessions table that artisan migrate made");
    }
}

/// Laravel's error bags and its bag of messages, as a session stores them (P2R-905).
const VIEW_ERROR_BAG: &str = "Illuminate\\Support\\ViewErrorBag";
const MESSAGE_BAG: &str = "Illuminate\\Support\\MessageBag";

/// The name of a protected property in `serialize`.
fn protected(name: &str) -> Key {
    Key::Text(format!("\0*\0{name}"))
}

/// The messages of each key in the `default` bag of a `ViewErrorBag`'s properties.
fn error_messages(bags: &[(Key, Value)]) -> Vec<(String, Vec<String>)> {
    let Some((_, Value::Array(bags))) = bags.iter().find(|(key, _)| *key == protected("bags"))
    else {
        return Vec::new();
    };
    let Some((_, Value::Object(class, bag))) = bags
        .iter()
        .find(|(key, _)| *key == Key::Text("default".to_owned()))
    else {
        return Vec::new();
    };
    if class != MESSAGE_BAG {
        return Vec::new();
    }
    let Some((_, Value::Array(messages))) =
        bag.iter().find(|(key, _)| *key == protected("messages"))
    else {
        return Vec::new();
    };
    messages
        .iter()
        .filter_map(|(key, list)| {
            let key = match key {
                Key::Text(text) => text.clone(),
                Key::Int(number) => number.to_string(),
            };
            let Value::Array(list) = list else {
                return None;
            };
            let texts = list
                .iter()
                .filter_map(|(_, value)| match value {
                    Value::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
            Some((key, texts))
        })
        .collect()
}

/// The `ViewErrorBag` that `withErrors` flashes: the failed keys' messages in the
/// `default` bag, with the bag's format `:message` (P2R-905).
fn error_bag(failed: &[(String, Vec<String>)]) -> Value {
    let messages = failed
        .iter()
        .map(|(key, list)| {
            let list = list
                .iter()
                .enumerate()
                .map(|(at, text)| {
                    (
                        Key::Int(i64::try_from(at).unwrap_or(i64::MAX)),
                        Value::Text(text.clone()),
                    )
                })
                .collect();
            (Key::Text(key.clone()), Value::Array(list))
        })
        .collect();
    let bag = Value::Object(
        MESSAGE_BAG.to_owned(),
        vec![
            (protected("messages"), Value::Array(messages)),
            (protected("format"), Value::Text(":message".to_owned())),
        ],
    );
    Value::Object(
        VIEW_ERROR_BAG.to_owned(),
        vec![(
            protected("bags"),
            Value::Array(vec![(Key::Text("default".to_owned()), bag)]),
        )],
    )
}

/// A request's input as the session keeps old input: PHP's array keys, a decimal one as an
/// int (P2R-905).
fn session_value(input: &http::Input) -> Value {
    match input {
        http::Input::Null => Value::Null,
        http::Input::Bool(flag) => Value::Bool(*flag),
        http::Input::Int(number) => Value::Int(*number),
        http::Input::Float(number) => Value::Float(*number),
        http::Input::Text(text) => Value::Text(text.clone()),
        http::Input::Array(items) => Value::Array(
            items
                .iter()
                .map(|(key, value)| (array_key(key), session_value(value)))
                .collect(),
        ),
    }
}

/// PHP's key of an array: a decimal int without a leading zero or sign `+` is an int.
fn array_key(key: &str) -> Key {
    let digits = key.strip_prefix('-').unwrap_or(key);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && key != "-0";
    match key.parse::<i64>() {
        Ok(number) if canonical => Key::Int(number),
        _ => Key::Text(key.to_owned()),
    }
}

/// PHP's `serialize` of a value of a session.
fn serialize(value: &Value) -> String {
    match value {
        Value::Null => "N;".to_owned(),
        Value::Bool(flag) => format!("b:{};", u8::from(*flag)),
        Value::Int(number) => format!("i:{number};"),
        Value::Float(number) => format!("d:{};", serialized_float(*number)),
        Value::Text(text) => format!("s:{}:\"{text}\";", text.len()),
        Value::Array(items) => format!("a:{}:{{{}}}", items.len(), serialized_items(items)),
        Value::Object(class, items) => format!(
            "O:{}:\"{class}\":{}:{{{}}}",
            class.len(),
            items.len(),
            serialized_items(items)
        ),
    }
}

/// The keys and values of an array or an object, as `serialize` writes them inside `{}`.
fn serialized_items(items: &[(Key, Value)]) -> String {
    items
        .iter()
        .map(|(key, value)| {
            let key = match key {
                Key::Int(number) => format!("i:{number};"),
                Key::Text(text) => format!("s:{}:\"{text}\";", text.len()),
            };
            format!("{key}{}", serialize(value))
        })
        .collect()
}

/// A float as `serialize` writes it under `serialize_precision` -1: the shortest digits
/// that read back the same, in the form `1.0E+20` when the point would stand more than 17
/// digits in or more than 3 zeros out, and without `.0` otherwise.
fn serialized_float(number: f64) -> String {
    if number.is_nan() {
        return "NAN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 { "INF" } else { "-INF" }.to_owned();
    }
    if number == 0.0 {
        return if number.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let sign = if number < 0.0 { "-" } else { "" };
    let scientific = format!("{:e}", number.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let point = exponent.parse::<i64>().unwrap_or(0) + 1;
    let length = i64::try_from(digits.len()).unwrap_or(i64::MAX);
    if point < -3 || point > 17 {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent = point - 1;
        let shown = if exponent < 0 {
            format!("-{}", -exponent)
        } else {
            format!("+{exponent}")
        };
        format!("{sign}{first}.{rest}E{shown}")
    } else if point <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat(usize::try_from(-point).unwrap_or(0)))
    } else if point >= length {
        format!(
            "{sign}{digits}{}",
            "0".repeat(usize::try_from(point - length).unwrap_or(0))
        )
    } else {
        let (whole, fraction) = digits.split_at(usize::try_from(point).unwrap_or(0));
        format!("{sign}{whole}.{fraction}")
    }
}

/// PHP's `unserialize` of the values `serialize` writes for a session; `None` for any other
/// text, as `@unserialize` gives `false` and Laravel then keeps no attributes.
fn unserialize(bytes: &[u8]) -> Option<Value> {
    let mut at = 0;
    let value = unserialized(bytes, &mut at)?;
    Some(value)
}

fn unserialized(bytes: &[u8], at: &mut usize) -> Option<Value> {
    let rest = bytes.get(*at..)?;
    let until = |stop: u8, from: usize| -> Option<(usize, &[u8])> {
        let end = bytes.get(from..)?.iter().position(|&byte| byte == stop)? + from;
        Some((end, &bytes[from..end]))
    };
    let number = |text: &[u8]| std::str::from_utf8(text).ok()?.parse::<i64>().ok();
    match rest.first()? {
        b'N' if rest.starts_with(b"N;") => {
            *at += 2;
            Some(Value::Null)
        }
        b'b' if rest.starts_with(b"b:") => {
            let (end, digits) = until(b';', *at + 2)?;
            *at = end + 1;
            match digits {
                b"0" => Some(Value::Bool(false)),
                b"1" => Some(Value::Bool(true)),
                _ => None,
            }
        }
        b'i' if rest.starts_with(b"i:") => {
            let (end, digits) = until(b';', *at + 2)?;
            *at = end + 1;
            number(digits).map(Value::Int)
        }
        b's' if rest.starts_with(b"s:") => {
            let (end, digits) = until(b':', *at + 2)?;
            let length = usize::try_from(number(digits)?).ok()?;
            let start = end + 2;
            let text = bytes.get(start..start + length)?;
            if bytes.get(end + 1) != Some(&b'"')
                || bytes.get(start + length..start + length + 2) != Some(b"\";")
            {
                return None;
            }
            *at = start + length + 2;
            Some(Value::Text(String::from_utf8(text.to_vec()).ok()?))
        }
        b'a' if rest.starts_with(b"a:") => {
            let (end, digits) = until(b':', *at + 2)?;
            let count = usize::try_from(number(digits)?).ok()?;
            if bytes.get(end + 1) != Some(&b'{') {
                return None;
            }
            *at = end + 2;
            let mut items = Vec::with_capacity(count.min(1024));
            for _ in 0..count {
                let key = match unserialized(bytes, at)? {
                    Value::Int(number) => Key::Int(number),
                    Value::Text(text) => Key::Text(text),
                    _ => return None,
                };
                let value = unserialized(bytes, at)?;
                items.push((key, value));
            }
            if bytes.get(*at) != Some(&b'}') {
                return None;
            }
            *at += 1;
            Some(Value::Array(items))
        }
        b'd' if rest.starts_with(b"d:") => {
            let (end, digits) = until(b';', *at + 2)?;
            *at = end + 1;
            let text = std::str::from_utf8(digits).ok()?;
            match text {
                "NAN" => Some(Value::Float(f64::NAN)),
                "INF" => Some(Value::Float(f64::INFINITY)),
                "-INF" => Some(Value::Float(f64::NEG_INFINITY)),
                _ => text.parse::<f64>().ok().map(Value::Float),
            }
        }
        // `O:<length>:"<class>":<count>:{..}`, an object's class and properties.
        b'O' if rest.starts_with(b"O:") => {
            let (end, digits) = until(b':', *at + 2)?;
            let length = usize::try_from(number(digits)?).ok()?;
            let start = end + 2;
            let class = String::from_utf8(bytes.get(start..start + length)?.to_vec()).ok()?;
            if bytes.get(end + 1) != Some(&b'"') || bytes.get(start + length) != Some(&b'"') {
                return None;
            }
            let (end, digits) = until(b':', start + length + 2)?;
            let count = usize::try_from(number(digits)?).ok()?;
            if bytes.get(start + length + 1) != Some(&b':') || bytes.get(end + 1) != Some(&b'{') {
                return None;
            }
            *at = end + 2;
            let mut items = Vec::with_capacity(count.min(1024));
            for _ in 0..count {
                let key = match unserialized(bytes, at)? {
                    Value::Int(number) => Key::Int(number),
                    Value::Text(text) => Key::Text(text),
                    _ => return None,
                };
                let value = unserialized(bytes, at)?;
                items.push((key, value));
            }
            if bytes.get(*at) != Some(&b'}') {
                return None;
            }
            *at += 1;
            Some(Value::Object(class, items))
        }
        _ => None,
    }
}
