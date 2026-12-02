//! Laravel's routing over the table of `routes`, the answers its router gives itself, a
//! request's input with its typed reads, and the JSON of the answers an app's code builds,
//! as measured on Laravel 13 under `php -S` (P2R-707 to P2R-709).

/// An answer: its status code, its headers in order, and its body. A header's value is
/// bytes, because a preflight's answer repeats a request header byte for byte (P2R-712).
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(&'static str, Vec<u8>)>,
    pub body: String,
}

impl Response {
    /// `$response->headers->set('<name>', <value>)`: the header of that name, in any letter
    /// case, takes the name and value in its place, or the header is added last, as
    /// Symfony's `HeaderBag` does (P2R-717).
    pub fn set(&mut self, name: &'static str, value: Vec<u8>) {
        match self
            .headers
            .iter_mut()
            .find(|(other, _)| other.eq_ignore_ascii_case(name))
        {
            Some(header) => *header = (name, value),
            None => self.headers.push((name, value)),
        }
    }

    /// `$response->headers->remove('<name>')`: the header of that name, in any letter case,
    /// is gone (P2R-734).
    pub fn remove(&mut self, name: &str) {
        self.headers
            .retain(|(other, _)| !other.eq_ignore_ascii_case(name));
    }
}

/// Where a request goes: the index of its route in the table with each parameter decoded,
/// or the answer the router gives itself.
#[derive(Debug, PartialEq)]
pub enum Routed {
    Found {
        route: usize,
        parameters: Vec<String>,
    },
    Answer(Response),
}

/// The methods in the order Laravel's router tries the others of a path.
const VERBS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];

/// Routes `method` and the request target `target` over `routes`, whose entries are a
/// method, a path, a controller class and a controller method.
pub fn route(routes: &[(&str, &str, &str, &str)], method: &str, target: &str) -> Routed {
    let info = path_info(target);
    let path = shown_path(info);
    let Some(shown) = raw_url_decode(path) else {
        return Routed::Answer(message(400, "Malformed URL."));
    };
    let answered = |answer: Response| Routed::Answer(with_cors(answer, method, &shown));
    // The route matches with one leading `/` removed, so `//api` matches none.
    let matchable = info.strip_prefix('/').unwrap_or(info);
    let decoded = raw_url_decode(matchable.trim_end_matches('/')).unwrap_or_default();
    let segments: Vec<&str> = decoded.split('/').collect();
    let matched = |pattern: &str| -> Option<Vec<String>> {
        let parts: Vec<&str> = pattern.split('/').collect();
        if parts.len() != segments.len() {
            return None;
        }
        let mut parameters = Vec::new();
        for (part, segment) in parts.iter().zip(&segments) {
            if part.starts_with('{') {
                if segment.is_empty() {
                    return None;
                }
                parameters.push((*segment).to_owned());
            } else if part != segment {
                return None;
            }
        }
        Some(parameters)
    };
    // A `GET` route also answers `HEAD`.
    let serves = |verb: &str, wanted: &str| verb == wanted || (verb == "GET" && wanted == "HEAD");
    for (index, (verb, pattern, _, _)) in routes.iter().enumerate() {
        if serves(verb, method)
            && let Some(parameters) = matched(pattern)
        {
            return Routed::Found {
                route: index,
                parameters,
            };
        }
    }
    let others: Vec<&str> = VERBS
        .into_iter()
        .filter(|other| {
            *other != method
                && routes
                    .iter()
                    .any(|(verb, pattern, _, _)| serves(verb, other) && matched(pattern).is_some())
        })
        .collect();
    if others.is_empty() {
        let text = format!("The route {path} could not be found.");
        return answered(message(404, &text));
    }
    if method == "OPTIONS" {
        return answered(Response {
            status: 200,
            headers: vec![
                ("Allow", others.join(",").into_bytes()),
                ("Cache-Control", b"no-cache, private".to_vec()),
                ("Content-Type", b"text/html; charset=utf-8".to_vec()),
            ],
            body: String::new(),
        });
    }
    let mut answer = message(
        405,
        &format!(
            "The {method} method is not supported for route {path}. Supported methods: {}.",
            others.join(", ")
        ),
    );
    answer
        .headers
        .insert(0, ("Allow", others.join(", ").into_bytes()));
    answered(answer)
}

/// The answer to a request, in the order Laravel 13 gives it (P2R-712): a preflight, a
/// malformed path, a body over `post_max_size`, then the router of `routes` or, for a
/// route it finds, `dispatch` of that route's index, the request's input (P2R-713) and the
/// path's decoded parameters (P2R-714), whose panic answers 500. `headers` are the request's, of any letter case; `body` is
/// `None` when the request's body is longer than 8388608 bytes.
pub fn handle(
    routes: &[(&str, &str, &str, &str)],
    dispatch: fn(usize, &Request, &[String]) -> Response,
    method: &str,
    target: &str,
    headers: &[(String, Vec<u8>)],
    body: Option<&[u8]>,
) -> Response {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_slice())
    };
    let asked_method = header("Access-Control-Request-Method");
    let asked_headers = header("Access-Control-Request-Headers");
    let mut answer = if host_refused(header("Host").unwrap_or_default()) {
        message(400, "Bad request.")
    } else if let Some(answer) = preflight(method, target, asked_method, asked_headers) {
        answer
    } else if let Some(shown) = raw_url_decode(shown_path(path_info(target))) {
        match (body, route(routes, method, target)) {
            (None, _) => with_cors(message(413, "The POST data is too large."), method, &shown),
            (Some(body), Routed::Found { route, parameters }) => {
                // A `Content-Type` that is not UTF-8 is a known difference (P2R-60).
                let content_type =
                    String::from_utf8_lossy(header("Content-Type").unwrap_or_default());
                let request = Request::new(method, target, &content_type, body);
                // A panic of the app's code (a broken database) is Laravel's 500 for an
                // uncaught error, and the server goes on to the next request.
                let answered = std::panic::catch_unwind(|| dispatch(route, &request, &parameters));
                let answer = answered.unwrap_or_else(|_| message(500, "Server Error"));
                with_cors(answer, method, &shown)
            }
            (Some(_), Routed::Answer(answer)) => answer,
        }
    } else {
        message(400, "Malformed URL.")
    };
    // Laravel answers `HEAD` as `GET` and the server drops the body.
    if method == "HEAD" {
        answer.body.clear();
    }
    // PHP's `header()` drops a value's trailing whitespace; hyper sends no control byte
    // other than a tab, a known difference (P2R-60, P2R-717).
    for (_, value) in &mut answer.headers {
        while value
            .last()
            .is_some_and(|byte| b" \t\n\x0b\x0c\r".contains(byte))
        {
            value.pop();
        }
    }
    answer.headers.retain(|(_, value)| {
        value
            .iter()
            .all(|&byte| byte == b'\t' || (byte >= 0x20 && byte != 0x7f))
    });
    answer
}

/// Whether Symfony's `getHost()` refuses the `Host` header `host`, which Laravel answers with
/// 400 (P2R-712). The value, trimmed and without a last `:` and digits, is refused when it
/// is not empty and is not one of: `[`, an IPv6 address and `]`; an IPv4 address, when it
/// ends in `.` and digits (and an optional `.`); runs of ASCII letters, digits, `-` and `_`,
/// each followed by at most one `.`. The addresses are read as PHP's `filter_var` reads
/// them, as Symfony's `isHostValid` does.
pub fn host_refused(host: &[u8]) -> bool {
    let host = host.trim_ascii();
    // `preg_replace('/:\d+$/', '', ..)`: a last `:` that only digits follow.
    let host = match host.iter().rposition(|&byte| byte == b':') {
        Some(at) if at + 1 < host.len() && host[at + 1..].iter().all(u8::is_ascii_digit) => {
            &host[..at]
        }
        _ => host,
    };
    if host.is_empty() {
        return false;
    }
    if host[0] == b'[' {
        return !(host.len() >= 2 && host.ends_with(b"]") && ipv6(&host[1..host.len() - 1]));
    }
    // `/\.[0-9]++\.?$/D`: a last label of digits makes the host an IPv4 address.
    let bare = host.strip_suffix(b".").unwrap_or(host);
    let digits = bare
        .iter()
        .rev()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0 && bare.len() > digits && bare[bare.len() - digits - 1] == b'.' {
        return !ipv4(host);
    }
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    let mut at = 0;
    while at < host.len() {
        if !allowed(host[at]) {
            return true;
        }
        while at < host.len() && allowed(host[at]) {
            at += 1;
        }
        if host.get(at) == Some(&b'.') {
            at += 1;
        }
    }
    false
}

/// `filter_var($text, FILTER_VALIDATE_IP) !== false`: an IPv4 or an IPv6 address.
pub fn filter_ip(text: &[u8]) -> bool {
    ipv4(text) || ipv6(text)
}

/// PHP's `_php_filter_validate_ipv4`: four decimal parts of 0 to 255, split by `.`, without
/// a leading zero.
fn ipv4(text: &[u8]) -> bool {
    let mut parts = 0;
    let mut at = 0;
    while at < text.len() {
        if !text[at].is_ascii_digit() {
            return false;
        }
        let leading_zero = text[at] == b'0';
        let mut length = 1;
        let mut number = u32::from(text[at] - b'0');
        at += 1;
        while at < text.len() && text[at].is_ascii_digit() {
            number = number * 10 + u32::from(text[at] - b'0');
            length += 1;
            if number > 255 || length > 3 {
                return false;
            }
            at += 1;
        }
        if leading_zero && (number != 0 || length > 1) {
            return false;
        }
        parts += 1;
        if parts == 4 {
            return at == text.len();
        }
        if at >= text.len() || text[at] != b'.' {
            return false;
        }
        at += 1;
    }
    false
}

/// PHP's `_php_filter_validate_ipv6`: blocks of one to four hex digits split by `:`, one
/// `::` at most, and an IPv4 address at the end in place of the last two blocks.
fn ipv6(text: &[u8]) -> bool {
    if !text.contains(&b':') {
        return false;
    }
    let mut end = text.len();
    let mut blocks = 0;
    if let Some(dot) = text.iter().position(|&byte| byte == b'.') {
        let start = text[..dot]
            .iter()
            .rposition(|&byte| byte == b':')
            .map_or(0, |at| at + 1);
        if !ipv4(&text[start..]) || start < 2 {
            return false;
        }
        // The `:` before the IPv4 address belongs to it unless it is half of a `::`.
        end = if text[start - 2] == b':' {
            start
        } else {
            start - 1
        };
        blocks = 2;
    }
    let mut compressed = false;
    let mut at = 0;
    while at < end {
        if text[at] == b':' {
            at += 1;
            if at >= end {
                return false;
            }
            if text[at] == b':' {
                if compressed {
                    return false;
                }
                compressed = true;
                blocks += 1;
                at += 1;
                if at == end {
                    return blocks <= 8;
                }
            } else if at - 1 == 0 {
                return false;
            }
        }
        let digits = text[at..end]
            .iter()
            .take_while(|byte| byte.is_ascii_hexdigit())
            .count();
        if !(1..=4).contains(&digits) {
            return false;
        }
        at += digits;
        blocks += 1;
        if blocks > 8 {
            return false;
        }
    }
    (compressed && blocks <= 8) || blocks == 8
}

/// `answer` with the CORS headers of Laravel's default `cors` config for the decoded path
/// `shown`, after its own (P2R-707).
pub(crate) fn with_cors(mut answer: Response, method: &str, shown: &str) -> Response {
    if has_cors(shown) {
        if method == "OPTIONS" {
            let vary = b"Access-Control-Request-Method".to_vec();
            answer.headers.push(("Vary", vary));
        }
        answer
            .headers
            .push(("Access-Control-Allow-Origin", b"*".to_vec()));
    }
    answer
}

/// The answer to a CORS preflight, which Laravel gives before it routes: `asked_method` and
/// `asked_headers` are the request's `Access-Control-Request-Method` and
/// `Access-Control-Request-Headers`. `None` for any other request.
pub fn preflight(
    method: &str,
    target: &str,
    asked_method: Option<&[u8]>,
    asked_headers: Option<&[u8]>,
) -> Option<Response> {
    let asked_method = asked_method.filter(|_| method == "OPTIONS")?;
    raw_url_decode(shown_path(path_info(target))).filter(|shown| has_cors(shown))?;
    let vary = b"Access-Control-Request-Method, Access-Control-Request-Headers";
    let headers: [(&'static str, &[u8]); 7] = [
        ("Cache-Control", b"no-cache, private"),
        ("Access-Control-Allow-Origin", b"*"),
        ("Vary", vary),
        (
            "Access-Control-Allow-Methods",
            &asked_method.to_ascii_uppercase(),
        ),
        (
            "Access-Control-Allow-Headers",
            asked_headers.unwrap_or_default(),
        ),
        ("Access-Control-Max-Age", b"0"),
        ("Content-Type", b"text/html; charset=UTF-8"),
    ];
    Some(Response {
        status: 204,
        headers: headers.map(|(name, value)| (name, value.to_vec())).into(),
        body: String::new(),
    })
}

/// The path of the request target `target` as Symfony's `getPathInfo()` gives it: without
/// a scheme and host, the query, the fragment, and the front controller `/index.php`.
pub(crate) fn path_info(target: &str) -> &str {
    let from_path = match target.split_once("://") {
        Some((_, rest)) if !target.starts_with('/') && !rest.starts_with('/') => {
            rest.find(['/', '?', '#']).map_or("", |at| &rest[at..])
        }
        _ => target,
    };
    let path = from_path.split(['#', '?']).next().unwrap_or_default();
    let mut rest = path;
    for expected in "/index.php".chars() {
        let escaped = rest
            .strip_prefix('%')
            .and_then(|hex| u8::from_str_radix(hex.get(..2)?, 16).ok())
            .is_some_and(|byte| char::from(byte) == expected);
        match rest.strip_prefix(expected) {
            Some(after) => rest = after,
            None if escaped => rest = &rest[3..],
            None => return path,
        }
    }
    if rest.is_empty() || rest.starts_with('/') {
        rest
    } else {
        path
    }
}

/// `info` as `Request::path()` shows it: without the `/` at both ends, `/` for nothing.
pub(crate) fn shown_path(info: &str) -> &str {
    let trimmed = info.trim_matches('/');
    if trimmed.is_empty() { "/" } else { trimmed }
}

/// True for a decoded path of Laravel's default `cors.paths`.
fn has_cors(shown: &str) -> bool {
    shown.starts_with("api/") || shown == "sanctum/csrf-cookie"
}

/// The answer `{"message": ..}` of Laravel's exception handler, with `status`, before the
/// CORS headers.
pub fn message(status: u16, text: &str) -> Response {
    Response {
        status,
        headers: vec![
            ("Cache-Control", b"no-cache, private".to_vec()),
            ("Content-Type", b"application/json".to_vec()),
        ],
        body: format!("{{\n    \"message\": {}\n}}", json_string(text)),
    }
}

/// `text` as PHP's `json_encode` writes a string with `JSON_UNESCAPED_SLASHES`: every
/// character that is not ASCII as `\u` and four lower-case hex digits, a pair of them past
/// `U+FFFF`.
pub fn json_string(text: &str) -> String {
    escaped(text, false)
}

/// A JSON value of an answer that an app's code builds (P2R-709).
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl From<i64> for Json {
    fn from(value: i64) -> Json {
        Json::Int(value)
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Json {
        Json::Bool(value)
    }
}

impl From<String> for Json {
    fn from(value: String) -> Json {
        Json::Text(value)
    }
}

impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(value: Option<T>) -> Json {
        value.map_or(Json::Null, Into::into)
    }
}

/// `new JsonResponse([..], <status>)` with the array's `entries` in order (P2R-710).
pub fn json_object<const N: usize>(status: u16, entries: [(&str, Json); N]) -> Response {
    let entries = entries.map(|(key, value)| (key.to_owned(), value));
    json_response(status, &Json::Object(entries.into()))
}

/// `value` as PHP's `json_encode` writes it with no flags, as Laravel's `JsonResponse`
/// and its JSON resources do: `/` as `\/`, every character that is not ASCII as `\u`.
pub fn encode(value: &Json) -> String {
    match value {
        Json::Null => "null".to_owned(),
        Json::Bool(value) => value.to_string(),
        Json::Int(value) => value.to_string(),
        Json::Text(text) => escaped(text, true),
        Json::List(items) => {
            let items: Vec<String> = items.iter().map(encode).collect();
            format!("[{}]", items.join(","))
        }
        Json::Object(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|(key, value)| format!("{}:{}", escaped(key, true), encode(value)))
                .collect();
            format!("{{{}}}", items.join(","))
        }
    }
}

/// An answer of `status` with `value` as its body, as Laravel's `JsonResponse` sends it,
/// before the CORS headers of P2R-707.
pub fn json_response(status: u16, value: &Json) -> Response {
    Response {
        status,
        headers: vec![
            ("Cache-Control", b"no-cache, private".to_vec()),
            ("Content-Type", b"application/json".to_vec()),
        ],
        body: encode(value),
    }
}

/// A JSON string of `text`, with `/` as `\/` when `slashes` is set.
fn escaped(text: &str, slashes: bool) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if slashes => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='\u{7f}' => out.push(character),
            _ => {
                let mut units = [0u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// PHP's `rawurldecode`: each `%` and two hex digits as that byte, everything else as it
/// stands; `None` when the bytes are not UTF-8.
pub fn raw_url_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |byte: u8| char::from(byte).to_digit(16);
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (
                bytes.get(at + 1).copied().and_then(hex),
                bytes.get(at + 2).copied().and_then(hex),
            )
        {
            out.push(u8::try_from(high * 16 + low).unwrap_or_default());
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A value of a request's input, as PHP holds it after `json_decode(.., true)` or
/// `parse_str`; an array keeps its keys in order, an int key in decimal (P2R-708).
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Array(Vec<(String, Input)>),
}

/// A typed read that Laravel answers with 500 `Server Error` (P2R-708).
#[derive(Debug, PartialEq)]
pub struct ServerError;

/// A request as an app's code reads it: its input after Laravel's `TrimStrings` and
/// `ConvertEmptyStringsToNull` (P2R-708).
#[derive(Clone, Debug)]
pub struct Request {
    input: Vec<(String, Input)>,
    /// The top-level names of a multipart body's file parts.
    files: Vec<String>,
    /// The request target as sent, which a site's middleware reads (P2R-740).
    pub target: String,
    /// The query string as PHP's `parse_str` reads it into `$_GET`, before Laravel trims
    /// it (P2R-740).
    pub query: Vec<(String, Input)>,
    /// The request's headers, of any letter case, empty for an API app's request.
    pub headers: Vec<(String, Vec<u8>)>,
    /// Whether Laravel's `TrustProxies` has trusted the proxies for this read (P2R-732).
    pub trusted: bool,
    /// The session's token, which a view's `@csrf` writes (P2R-763).
    pub token: String,
    /// The session's string attributes, which a view's `session()` reads (P2R-763).
    pub session: Vec<(String, String)>,
    /// The flashed old input's strings, which a view's `old()` reads (P2R-763), and `None`
    /// for an array (P2R-909).
    pub old: Vec<(String, Option<String>)>,
    /// The flashed error bag's messages of each key, which a view's `@error` reads
    /// (P2R-905).
    pub errors: Vec<(String, Vec<String>)>,
    /// The client's address through the trusted proxies, which `$request->ip()` reads
    /// (P2R-912).
    pub ip: Option<String>,
}

impl Request {
    /// The input of a request with `method`, the request target `target`, its
    /// `Content-Type` (empty when it has none) and its `body`.
    pub fn new(method: &str, target: &str, content_type: &str, body: &[u8]) -> Request {
        let sent = target.to_owned();
        let target = target.split('#').next().unwrap_or_default();
        let query = target.split_once('?').map_or("", |(_, query)| query);
        let raw_query = parse_str(query.as_bytes());
        let query = cleaned(raw_query.clone());
        let kind = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let mut files = Vec::new();
        let source = if content_type.contains("/json") || content_type.contains("+json") {
            json_input(body)
        } else if method == "GET" || method == "HEAD" {
            Vec::new()
        } else if kind == "application/x-www-form-urlencoded" {
            parse_str(body)
        } else if kind == "multipart/form-data" {
            let (fields, uploads) = multipart(body, content_type);
            files = uploads;
            fields
        } else {
            Vec::new()
        };
        // PHP's `+`: the body's keys first, then each query key the body lacks.
        let mut input = cleaned(source);
        for (key, value) in query {
            if !input.iter().any(|(other, _)| *other == key) {
                input.push((key, value));
            }
        }
        Request {
            input,
            files,
            target: sent,
            query: raw_query,
            headers: Vec::new(),
            trusted: false,
            token: String::new(),
            session: Vec::new(),
            old: Vec::new(),
            errors: Vec::new(),
            ip: None,
        }
    }

    /// The request with its headers and whether its proxies are trusted, for the reads of
    /// a site's middleware (P2R-740).
    pub fn with_headers(mut self, headers: &[(String, Vec<u8>)], trusted: bool) -> Request {
        self.headers = headers.to_vec();
        self.trusted = trusted;
        self
    }

    pub(crate) fn value(&self, key: &str) -> Option<&Input> {
        self.input
            .iter()
            .find(|(other, _)| other == key)
            .map(|(_, value)| value)
    }

    /// `$request->has('<key>')`: the key is there, also with a null value, or is the name
    /// of a file part, which the other reads do not see.
    pub fn has(&self, key: &str) -> bool {
        self.value(key).is_some() || self.files.iter().any(|file| file == key)
    }

    /// `$request->input()`: every key and value after the middleware, which a failed
    /// validation flashes as old input (P2R-905).
    pub fn inputs(&self) -> &[(String, Input)] {
        &self.input
    }

    /// `$request->filled('<key>')`: Laravel's `isEmptyString` is false, so the value is a
    /// bool, a number, an array, or a string that PHP's `trim()` leaves not empty (P2R-904).
    pub fn filled(&self, key: &str) -> bool {
        match self.value(key) {
            None | Some(Input::Null) => false,
            Some(Input::Text(text)) => !text
                .trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
                .is_empty(),
            Some(_) => true,
        }
    }

    /// `$request->string('<key>')->toString()`: the value as PHP's `(string)` writes it.
    pub fn string(&self, key: &str) -> Result<String, ServerError> {
        Ok(match self.value(key) {
            None | Some(Input::Null) | Some(Input::Bool(false)) => String::new(),
            Some(Input::Bool(true)) => "1".to_owned(),
            Some(Input::Int(value)) => value.to_string(),
            Some(Input::Float(value)) => float_string(*value),
            Some(Input::Text(text)) => text.clone(),
            // "Array to string conversion", which Laravel turns into a 500.
            Some(Input::Array(_)) => return Err(ServerError),
        })
    }

    /// `$request->integer('<key>')`: the value as PHP's `(int)` gives it. A float outside
    /// the int range wraps before PHP 8.5 and is an error from PHP 8.5 on, which
    /// `fails_on_overflow` says.
    pub fn integer(&self, key: &str, fails_on_overflow: bool) -> Result<i64, ServerError> {
        Ok(match self.value(key) {
            None | Some(Input::Null) | Some(Input::Bool(false)) => 0,
            Some(Input::Bool(true)) => 1,
            Some(Input::Int(value)) => *value,
            Some(Input::Float(value)) => float_int(*value, fails_on_overflow)?,
            Some(Input::Text(text)) => text_int(text, fails_on_overflow)?,
            Some(Input::Array(items)) => i64::from(!items.is_empty()),
        })
    }

    /// `$request->boolean('<key>')`: `filter_var(.., FILTER_VALIDATE_BOOLEAN)`.
    pub fn boolean(&self, key: &str) -> bool {
        match self.value(key) {
            Some(Input::Bool(value)) => *value,
            Some(Input::Int(value)) => *value == 1,
            Some(Input::Float(value)) => *value == 1.0,
            Some(Input::Text(text)) => matches!(
                text.trim_matches([' ', '\t', '\n', '\r', '\u{b}', '\0'])
                    .to_ascii_lowercase()
                    .as_str(),
                "1" | "true" | "on" | "yes"
            ),
            None | Some(Input::Null) | Some(Input::Array(_)) => false,
        }
    }
}

/// A rule of a form request's `rules()` (P2R-715).
#[derive(Clone, Copy, Debug)]
pub enum Rule {
    Required,
    Nullable,
    String,
    Integer,
    Min(u64),
    Max(u64),
    /// `in:<a>,<b>,..`, of a site's form (P2R-905).
    In(&'static [&'static str]),
    /// `email`, of a site's form, with the check of the module `email`, which a crate has
    /// only where a rule names it (P2R-906).
    Email(fn(&str) -> bool),
}

/// Validates `request` by `rules`, each key's rules in their order, as Laravel 13's
/// validator does; `Err` is the 422 with every message (P2R-715).
pub fn validate(request: &Request, rules: &[(&str, &[Rule])]) -> Result<(), Response> {
    let failed = failures(request, rules);
    let errors: Vec<(String, Json)> = failed
        .iter()
        .map(|(key, messages)| {
            let list = messages.iter().cloned().map(Json::Text).collect();
            (key.clone(), Json::List(list))
        })
        .collect();
    let Some(message) = summary(&failed) else {
        return Ok(());
    };
    let body = Json::Object(vec![
        ("message".to_owned(), Json::Text(message)),
        ("errors".to_owned(), Json::Object(errors)),
    ]);
    Err(json_response(422, &body))
}

/// `ValidationException::summarize`: the first message, then how many more there are;
/// `None` when no key failed.
pub fn summary(failed: &[(String, Vec<String>)]) -> Option<String> {
    let all: Vec<&String> = failed.iter().flat_map(|(_, messages)| messages).collect();
    let (first, rest) = all.split_first()?;
    Some(match rest.len() {
        0 => (*first).clone(),
        1 => format!("{first} (and 1 more error)"),
        more => format!("{first} (and {more} more errors)"),
    })
}

/// The messages of each key that fails its rules, in the rules' order, as Laravel 13's
/// validator writes them in English (P2R-715, P2R-905).
pub fn failures(request: &Request, rules: &[(&str, &[Rule])]) -> Vec<(String, Vec<String>)> {
    let mut errors: Vec<(String, Vec<String>)> = Vec::new();
    for (key, key_rules) in rules {
        let value = request.value(key);
        let numeric = key_rules.iter().any(|rule| matches!(rule, Rule::Integer));
        let nullable = key_rules.iter().any(|rule| matches!(rule, Rule::Nullable));
        let shown = key.replace('_', " ");
        let mut messages = Vec::new();
        for rule in key_rules.iter() {
            let implicit = matches!(rule, Rule::Required);
            // Laravel runs a rule other than `required` only on a present, non-blank value,
            // and not on `null` when the key is nullable.
            let skipped = match value {
                None => !implicit,
                Some(Input::Text(text)) if php_trim(text).is_empty() => !implicit,
                Some(Input::Null) => !implicit && nullable,
                Some(_) => false,
            };
            if skipped || matches!(rule, Rule::Nullable) {
                continue;
            }
            let size = || size(value, numeric);
            let unit = if numeric { "" } else { " characters" };
            let (passes, message) = match rule {
                Rule::Required => (required(value), format!("The {shown} field is required.")),
                Rule::String => (
                    matches!(value, Some(Input::Text(_))),
                    format!("The {shown} field must be a string."),
                ),
                Rule::Integer => (
                    integer(value),
                    format!("The {shown} field must be an integer."),
                ),
                Rule::Min(least) => (
                    size() >= *least as f64,
                    format!("The {shown} field must be at least {least}{unit}."),
                ),
                Rule::Max(most) => (
                    size() <= *most as f64,
                    format!("The {shown} field must not be greater than {most}{unit}."),
                ),
                // `in_array((string) $value, $values)`, which no array passes.
                Rule::In(allowed) => (
                    match value {
                        Some(Input::Text(text)) => allowed.contains(&text.as_str()),
                        Some(Input::Int(number)) => allowed.contains(&number.to_string().as_str()),
                        Some(Input::Bool(true)) => allowed.contains(&"1"),
                        Some(Input::Bool(false) | Input::Null) => allowed.contains(&""),
                        Some(Input::Float(number)) => {
                            allowed.contains(&float_string(*number).as_str())
                        }
                        Some(Input::Array(_)) | None => false,
                    },
                    format!("The selected {shown} is invalid."),
                ),
                // `is_string($value)` first, which no other input passes.
                Rule::Email(check) => (
                    matches!(value, Some(Input::Text(text)) if check(text)),
                    format!("The {shown} field must be a valid email address."),
                ),
                Rule::Nullable => continue,
            };
            if !passes {
                messages.push(message);
                // The key's other rules have nothing to check once `required` fails.
                if implicit {
                    break;
                }
            }
        }
        if !messages.is_empty() {
            errors.push(((*key).to_owned(), messages));
        }
    }
    errors
}

/// PHP's `trim` without a mask.
fn php_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{b}', '\0'])
}

/// Laravel's `required`: not missing, `null`, blank or an empty array.
fn required(value: Option<&Input>) -> bool {
    match value {
        None | Some(Input::Null) => false,
        Some(Input::Text(text)) => !php_trim(text).is_empty(),
        Some(Input::Array(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

/// `filter_var($value, FILTER_VALIDATE_INT) !== false`, which Laravel's `integer` is.
fn integer(value: Option<&Input>) -> bool {
    match value {
        Some(Input::Int(_) | Input::Bool(true)) => true,
        Some(Input::Float(number)) => filter_int(&float_string(*number)),
        Some(Input::Text(text)) => filter_int(text),
        _ => false,
    }
}

/// PHP's integer filter of a string: its default trim, an optional sign, then `0` or
/// digits without a leading zero, inside the int range.
fn filter_int(text: &str) -> bool {
    let text = text.trim_matches([' ', '\t', '\r', '\u{b}', '\n']);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.strip_prefix('+').unwrap_or(text)),
    };
    !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && format!("{sign}{digits}").parse::<i64>().is_ok()
}

/// PHP 8's `is_numeric` of a string: whitespace, an optional sign, a decimal number with an
/// optional exponent, whitespace.
fn is_numeric(text: &str) -> bool {
    let space = [' ', '\t', '\n', '\r', '\u{b}', '\u{c}'];
    let text = text.trim_matches(space);
    let bytes = text.strip_prefix(['+', '-']).unwrap_or(text).as_bytes();
    let digits = |from: usize| {
        bytes[from.min(bytes.len())..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let whole = digits(0);
    let mut at = whole;
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        fraction = digits(at + 1);
        at += 1 + fraction;
    }
    if whole + fraction == 0 {
        return false;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let mut exponent = at + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let count = digits(exponent);
        if count == 0 {
            return false;
        }
        at = exponent + count;
    }
    at == bytes.len()
}

/// The size that `min` and `max` compare: the number of a numeric value when the key's
/// rules hold `integer`, the count of an array, else the characters of `(string)`.
fn size(value: Option<&Input>, numeric: bool) -> f64 {
    let characters = |text: &str| text.chars().count() as f64;
    match value {
        Some(Input::Int(number)) if numeric => *number as f64,
        Some(Input::Float(number)) if numeric => *number,
        Some(Input::Text(text)) if numeric && is_numeric(text) => text
            .trim_matches([' ', '\t', '\n', '\r', '\u{b}', '\u{c}'])
            .parse()
            .unwrap_or(0.0),
        Some(Input::Array(items)) => items.len() as f64,
        Some(Input::Int(number)) => characters(&number.to_string()),
        Some(Input::Float(number)) => characters(&float_string(*number)),
        Some(Input::Bool(true)) => 1.0,
        Some(Input::Text(text)) => characters(text),
        None | Some(Input::Null | Input::Bool(false)) => 0.0,
    }
}

/// `(string)` of a float: 14 significant digits without trailing zeros, in the form
/// `1.2345678901234E+14` when the decimal exponent is 14 or more or below -4.
pub fn float_string(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let written = format!("{value:.13e}");
    let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let sign = if negative { "-" } else { "" };
    if !(-4..14).contains(&exponent) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let direction = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{first}.{rest}E{direction}{}", exponent.abs());
    }
    let point = exponent + 1;
    let text = if point <= 0 {
        format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
    } else {
        let point = point as usize;
        if digits.len() <= point {
            format!("{digits}{}", "0".repeat(point - digits.len()))
        } else {
            format!("{}.{}", &digits[..point], &digits[point..])
        }
    };
    format!("{sign}{text}")
}

/// `(int)` of a float: cut towards zero; outside the int range modulo 2^64 before PHP 8.5,
/// an error from PHP 8.5 on.
fn float_int(value: f64, fails_on_overflow: bool) -> Result<i64, ServerError> {
    let cut = value.trunc();
    if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&cut) {
        return Ok(cut as i64);
    }
    if fails_on_overflow || !cut.is_finite() {
        return Err(ServerError);
    }
    let modulus = 18_446_744_073_709_551_616.0;
    let mut wrapped = cut % modulus;
    if wrapped < 0.0 {
        wrapped += modulus;
    }
    Ok(wrapped as u64 as i64)
}

/// `(int)` of a string: its leading number after whitespace, an int prefix saturating at
/// the int range, one with a fraction or an exponent read as a float; 0 without one.
fn text_int(text: &str, fails_on_overflow: bool) -> Result<i64, ServerError> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\u{b}', '\u{c}']);
    let bytes = trimmed.as_bytes();
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let mut float_end = end;
    if bytes.get(float_end) == Some(&b'.') {
        float_end += 1;
        while bytes.get(float_end).is_some_and(u8::is_ascii_digit) {
            float_end += 1;
        }
    }
    let whole = end > digits_start || float_end > end + 1;
    if whole && matches!(bytes.get(float_end), Some(b'e' | b'E')) {
        let mut at = float_end + 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        if bytes.get(at).is_some_and(u8::is_ascii_digit) {
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            float_end = at;
        }
    }
    if float_end > end && whole {
        let value: f64 = trimmed[..float_end].parse().unwrap_or(0.0);
        return float_int(value, fails_on_overflow);
    }
    if end == digits_start {
        return Ok(0);
    }
    Ok(trimmed[..end]
        .parse::<i64>()
        .unwrap_or(if bytes[0] == b'-' { i64::MIN } else { i64::MAX }))
}

/// The input of a JSON body: `(array) json_decode($body, true)`, with a blank body as `[]`.
fn json_input(body: &[u8]) -> Vec<(String, Input)> {
    let Ok(text) = std::str::from_utf8(body) else {
        return Vec::new();
    };
    if text
        .trim_matches([' ', '\t', '\n', '\r', '\0', '\u{b}'])
        .is_empty()
    {
        return Vec::new();
    }
    match decode_json(text) {
        Some(Input::Array(items)) => items,
        Some(Input::Null) | None => Vec::new(),
        Some(scalar) => vec![("0".to_owned(), scalar)],
    }
}

/// `json_decode($text, true)`: `None` for text that is not JSON, nests deeper than 512, or
/// holds an unpaired surrogate.
pub fn decode_json(text: &str) -> Option<Input> {
    let mut parser = JsonParser {
        text,
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = parser.value(0)?;
    parser.space();
    (parser.at == parser.bytes.len()).then_some(value)
}

struct JsonParser<'t> {
    text: &'t str,
    bytes: &'t [u8],
    at: usize,
}

impl JsonParser<'_> {
    fn space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, text: &[u8]) -> bool {
        let found = self.bytes[self.at..].starts_with(text);
        if found {
            self.at += text.len();
        }
        found
    }

    fn value(&mut self, depth: usize) -> Option<Input> {
        // PHP's default depth of 512 counts each array or object.
        if depth >= 512 {
            return None;
        }
        self.space();
        match self.bytes.get(self.at)? {
            b'{' => {
                self.at += 1;
                let mut items: Vec<(String, Input)> = Vec::new();
                let mut places: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();
                self.space();
                if self.eat(b"}") {
                    return Some(Input::Array(items));
                }
                loop {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    if !self.eat(b":") {
                        return None;
                    }
                    let value = self.value(depth + 1)?;
                    // A repeated key keeps its first place and takes the last value.
                    match places.get(&key) {
                        Some(&at) => items[at].1 = value,
                        None => {
                            places.insert(key.clone(), items.len());
                            items.push((key, value));
                        }
                    }
                    self.space();
                    if self.eat(b"}") {
                        return Some(Input::Array(items));
                    }
                    if !self.eat(b",") {
                        return None;
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.eat(b"]") {
                    return Some(Input::Array(items));
                }
                loop {
                    let value = self.value(depth + 1)?;
                    items.push((items.len().to_string(), value));
                    self.space();
                    if self.eat(b"]") {
                        return Some(Input::Array(items));
                    }
                    if !self.eat(b",") {
                        return None;
                    }
                }
            }
            b'"' => self.string().map(Input::Text),
            b't' => self.eat(b"true").then_some(Input::Bool(true)),
            b'f' => self.eat(b"false").then_some(Input::Bool(false)),
            b'n' => self.eat(b"null").then_some(Input::Null),
            _ => self.number(),
        }
    }

    fn number(&mut self) -> Option<Input> {
        let start = self.at;
        self.eat(b"-");
        match self.bytes.get(self.at)? {
            b'0' => self.at += 1,
            b'1'..=b'9' => {
                while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                    self.at += 1;
                }
            }
            _ => return None,
        }
        let mut float = false;
        if self.eat(b".") {
            float = true;
            let digits = self.at;
            while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                self.at += 1;
            }
            if self.at == digits {
                return None;
            }
        }
        if matches!(self.bytes.get(self.at), Some(b'e' | b'E')) {
            float = true;
            self.at += 1;
            if matches!(self.bytes.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            let digits = self.at;
            while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                self.at += 1;
            }
            if self.at == digits {
                return None;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        // An int that does not fit the int range becomes a float, as PHP decodes it.
        if !float && let Ok(value) = text.parse::<i64>() {
            return Some(Input::Int(value));
        }
        text.parse().ok().map(Input::Float)
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat(b"\"") {
            return None;
        }
        let mut out = String::new();
        loop {
            let byte = *self.bytes.get(self.at)?;
            match byte {
                b'"' => {
                    self.at += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.at += 1;
                    let escape = *self.bytes.get(self.at)?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let unit = self.hex4()?;
                            let character = if (0xD800..0xDC00).contains(&unit) {
                                if !self.eat(b"\\u") {
                                    return None;
                                }
                                let low = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return None;
                                }
                                char::from_u32(0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00))?
                            } else {
                                char::from_u32(unit)?
                            };
                            out.push(character);
                        }
                        _ => return None,
                    }
                }
                0..0x20 => return None,
                _ => {
                    // Up to the next quote, backslash or control byte, in one piece; `at`
                    // stays on a character boundary, as each of those is one ASCII byte.
                    let end = self.bytes[self.at..]
                        .iter()
                        .position(|byte| matches!(byte, b'"' | b'\\' | 0..0x20))
                        .map_or(self.bytes.len(), |length| self.at + length);
                    out.push_str(&self.text[self.at..end]);
                    self.at = end;
                }
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.bytes.get(self.at..self.at + 4)?;
        let text = std::str::from_utf8(digits).ok()?;
        let value = u32::from_str_radix(text, 16).ok()?;
        self.at += 4;
        Some(value)
    }
}

/// `parse_str` of a query string or a form body: `&` between pairs, `+` and `%XX` decoded,
/// a leading space dropped from a key, `.` and a space in its base name as `_`, and
/// `[x]` and `[]` as nested keys (P2R-708).
pub fn parse_str(text: &[u8]) -> Vec<(String, Input)> {
    // PHP's `max_input_vars` at its default: the pairs after the first 1000 are dropped.
    const MAX_VARS: usize = 1000;
    let mut input: Vec<(String, Input)> = Vec::new();
    for pair in text
        .split(|byte| *byte == b'&')
        .filter(|pair| !pair.is_empty())
        .take(MAX_VARS)
    {
        let (key, value) = match pair.iter().position(|byte| *byte == b'=') {
            Some(at) => (&pair[..at], &pair[at + 1..]),
            None => (pair, &b""[..]),
        };
        let (Some(key), Some(value)) = (form_decode(key), form_decode(value)) else {
            continue;
        };
        register(&mut input, &key, value);
    }
    input
}

/// The base name and the nested path of a variable's `key`, as PHP's
/// `php_register_variable_ex` reads them: a leading space dropped, `.` and a space in the
/// base name as `_`, `[x]` and `[]` as nested keys.
fn variable_name(key: &str) -> (String, Vec<Option<String>>) {
    let key = key.trim_start_matches(' ');
    let (base, mut rest) = match key.find('[') {
        Some(at) => (&key[..at], &key[at..]),
        None => (key, ""),
    };
    let mut path: Vec<Option<String>> = Vec::new();
    let mut base = base.replace(['.', ' '], "_");
    while let Some(inner) = rest.strip_prefix('[') {
        match inner.find(']') {
            Some(close) => {
                let index = &inner[..close];
                path.push((!index.is_empty()).then(|| index.to_owned()));
                rest = &inner[close + 1..];
            }
            None => {
                // An unclosed `[` turns into `_` and the rest of the key stays as it is.
                if path.is_empty() {
                    base = format!("{base}_{}", inner.replace(['.', ' '], "_"));
                }
                break;
            }
        }
    }
    (base, path)
}

/// Writes `value` under the variable `key` of a form, a query string or a multipart body.
fn register(input: &mut Vec<(String, Input)>, key: &str, value: String) {
    let (base, path) = variable_name(key);
    // PHP's `max_input_nesting_level` at its default of 64 drops a deeper key.
    if !base.is_empty() && path.len() <= 64 {
        put(input, &base, &path, Input::Text(value));
    }
}

/// The fields of a `multipart/form-data` body, read as `parse_str` reads them, and the
/// top-level names of its file parts, as PHP and Laravel take them (P2R-708).
fn multipart(body: &[u8], content_type: &str) -> (Vec<(String, Input)>, Vec<String>) {
    let mut input = Vec::new();
    let mut files: Vec<String> = Vec::new();
    // The first `boundary=`, in double quotes or up to `,` or `;`.
    let boundary = content_type
        .to_ascii_lowercase()
        .find("boundary")
        .and_then(|at| content_type[at..].split_once('='))
        .and_then(|(_, value)| match value.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').map(|(value, _)| value),
            None => value.split([',', ';']).next(),
        });
    let Some(boundary) = boundary.filter(|boundary| !boundary.is_empty()) else {
        return (input, files);
    };
    let delimiter = format!("--{boundary}");
    // The next line at `at`, without its line ending, and the place after it.
    let line = |at: usize| -> Option<(&[u8], usize)> {
        if at >= body.len() {
            return None;
        }
        let end = body[at..].iter().position(|byte| *byte == b'\n');
        let (stop, next) = match end {
            Some(end) => (at + end, at + end + 1),
            None => (body.len(), body.len()),
        };
        let text = body[at..stop]
            .strip_suffix(b"\r")
            .unwrap_or(&body[at..stop]);
        Some((text, next))
    };
    // A part starts at a line that is exactly the delimiter; what PHP skips before it and
    // between parts is not read.
    let mut at = 0;
    let boundary_line = |at: &mut usize| -> bool {
        while let Some((text, next)) = line(*at) {
            *at = next;
            if text == delimiter.as_bytes() {
                return true;
            }
        }
        false
    };
    if !boundary_line(&mut at) {
        return (input, files);
    }
    let ends_part = format!("\n{delimiter}");
    let (mut parts, mut vars, mut uploads, mut nameless) = (0, 0, 0, 0);
    loop {
        let mut headers: Vec<(String, String)> = Vec::new();
        while let Some((text, next)) = line(at) {
            at = next;
            if text.is_empty() {
                break;
            }
            let text = String::from_utf8_lossy(text);
            let continued = text.starts_with(|first: char| first.is_ascii_whitespace());
            match (
                text.split_once(':').filter(|_| !continued),
                headers.last_mut(),
            ) {
                (Some((name, value)), _) => headers.push((name.to_owned(), value.to_owned())),
                (None, Some((_, value))) => value.push_str(&text),
                (None, None) => {}
            }
        }
        let disposition = headers
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-disposition"));
        // The content ends at the next delimiter at a line start, or at the end of the
        // body, where an unclosed part still counts.
        let (content, after) = match find(&body[at..], ends_part.as_bytes()) {
            Some(end) => {
                let content = &body[at..at + end];
                (content.strip_suffix(b"\r").unwrap_or(content), at + end + 1)
            }
            None => (&body[at..], body.len()),
        };
        at = after;
        if let Some((_, disposition)) = disposition {
            // PHP's `max_multipart_body_parts` at its default: `max_input_vars` plus
            // `max_file_uploads`.
            parts += 1;
            if parts > 1020 {
                break;
            }
            let mut parameters = parameters(&disposition);
            match (parameters.remove("name"), parameters.remove("filename")) {
                (None, None) => break,
                (Some(name), None) => {
                    // PHP's `max_input_vars` counts the fields of a multipart body too.
                    vars += 1;
                    if vars <= 1000
                        && let Ok(value) = String::from_utf8(content.to_vec())
                    {
                        register(&mut input, &name, value);
                    }
                }
                (name, Some(file)) => {
                    let name = name.unwrap_or_else(|| {
                        nameless += 1;
                        (nameless - 1).to_string()
                    });
                    // An empty file name is no upload; PHP's `max_file_uploads` is 20.
                    if !file.is_empty() {
                        uploads += 1;
                        let (base, _) = variable_name(&name);
                        if uploads <= 20 && !base.is_empty() && !files.contains(&base) {
                            files.push(base);
                        }
                    }
                }
            }
        }
        if at >= body.len() || !boundary_line(&mut at) {
            break;
        }
    }
    (input, files)
}

/// The parameters of a `Content-Disposition` such as `form-data; name="a"`: each
/// `name=value` split at `;` outside quotes, the name in lower case, and the last of two
/// parameters of one name, as PHP reads them.
fn parameters(header: &str) -> std::collections::HashMap<String, String> {
    let mut found = std::collections::HashMap::new();
    let bytes = header.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        while at < bytes.len() && bytes[at] != b';' {
            let quote = bytes[at];
            at += 1;
            if matches!(quote, b'"' | b'\'') {
                while at < bytes.len() && bytes[at] != quote {
                    let escaped = bytes[at] == b'\\' && bytes.get(at + 1) == Some(&quote);
                    at += if escaped { 2 } else { 1 };
                }
                at += 1;
            }
        }
        let pair = &header[start..at.min(bytes.len())];
        at += 1;
        if let Some((name, value)) = pair.split_once('=') {
            let name = name.trim_ascii_start().to_ascii_lowercase();
            found.insert(name, parameter_value(value.trim_ascii_start()));
        }
    }
    found
}

/// A parameter's value: in single or double quotes, or up to a space, with `\\` and the
/// escaped quote unescaped.
fn parameter_value(text: &str) -> String {
    let quote = text
        .chars()
        .next()
        .filter(|first| matches!(first, '"' | '\''));
    let mut characters = text.chars().skip(usize::from(quote.is_some())).peekable();
    let mut value = String::new();
    while let Some(character) = characters.next() {
        let next = characters.peek().copied();
        if character == '\\' && next.is_some() && (next == Some('\\') || next == quote) {
            value.extend(characters.next());
        } else if quote.map_or(character.is_ascii_whitespace(), |quote| character == quote) {
            break;
        } else {
            value.push(character);
        }
    }
    value
}

/// The first place of `needle` in `bytes`.
fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    bytes
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Writes `value` under `key` and the nested `path` (`None` appends), as PHP's
/// `php_register_variable_ex` does.
fn put(items: &mut Vec<(String, Input)>, key: &str, path: &[Option<String>], value: Input) {
    let Some((first, rest)) = path.split_first() else {
        match items.iter_mut().find(|(other, _)| other == key) {
            Some(item) => item.1 = value,
            None => items.push((key.to_owned(), value)),
        }
        return;
    };
    let at = match items.iter().position(|(other, _)| other == key) {
        Some(at) => at,
        None => {
            items.push((key.to_owned(), Input::Array(Vec::new())));
            items.len() - 1
        }
    };
    if !matches!(items[at].1, Input::Array(_)) {
        items[at].1 = Input::Array(Vec::new());
    }
    let Input::Array(inner) = &mut items[at].1 else {
        return;
    };
    let next = match first {
        Some(index) => index.clone(),
        None => {
            let largest = inner
                .iter()
                .filter_map(|(other, _)| other.parse::<i64>().ok())
                .max();
            // PHP drops an append whose next index would pass the int range.
            match largest.map_or(Some(0), |largest| largest.checked_add(1)) {
                Some(next) => next.to_string(),
                None => return,
            }
        }
    };
    put(inner, &next, rest, value);
}

/// `urldecode`: `+` as a space and `%XX` as its byte; `None` when the bytes are not UTF-8.
fn form_decode(bytes: &[u8]) -> Option<String> {
    let spaced: Vec<u8> = bytes
        .iter()
        .map(|byte| if *byte == b'+' { b' ' } else { *byte })
        .collect();
    raw_url_decode(std::str::from_utf8(&spaced).ok()?)
}

/// The keys whose values `TrimStrings` leaves as they are.
const UNTRIMMED: [&str; 3] = ["current_password", "password", "password_confirmation"];

/// The input after `TrimStrings` and then `ConvertEmptyStringsToNull`.
fn cleaned(items: Vec<(String, Input)>) -> Vec<(String, Input)> {
    items
        .into_iter()
        .map(|(key, value)| {
            let untrimmed = UNTRIMMED.contains(&key.as_str());
            let value = clean(value, untrimmed);
            (key, value)
        })
        .collect()
}

fn clean(value: Input, untrimmed: bool) -> Input {
    match value {
        Input::Text(text) => {
            let text = if untrimmed {
                text
            } else {
                trimmed(&text).to_owned()
            };
            if text.is_empty() {
                Input::Null
            } else {
                Input::Text(text)
            }
        }
        // A nested key is never one of `UNTRIMMED`, which names top-level keys.
        Input::Array(items) => Input::Array(
            items
                .into_iter()
                .map(|(key, value)| (key, clean(value, false)))
                .collect(),
        ),
        other => other,
    }
}

/// `Str::trim`: PHP's `\s` with `u` (which also matches Unicode's spaces), Laravel's
/// `INVISIBLE_CHARACTERS` and ` \n\r\t\v\0`, from both ends.
fn trimmed(text: &str) -> &str {
    const INVISIBLE: [u32; 56] = [
        0x0009, 0x0020, 0x00A0, 0x00AD, 0x034F, 0x061C, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x180E,
        0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200A,
        0x200B, 0x200C, 0x200D, 0x200E, 0x200F, 0x202F, 0x205F, 0x2060, 0x2061, 0x2062, 0x2063,
        0x2064, 0x2065, 0x206A, 0x206B, 0x206C, 0x206D, 0x206E, 0x206F, 0x3000, 0x2800, 0x3164,
        0xFEFF, 0xFFA0, 0x1D159, 0x1D173, 0x1D174, 0x1D175, 0x1D176, 0x1D177, 0x1D178, 0x1D179,
        0x1D17A, 0xE0020,
    ];
    let space = |c: char| {
        c.is_whitespace() || c == '\0' || c == '\u{b}' || INVISIBLE.contains(&u32::from(c))
    };
    text.trim_matches(space)
}
