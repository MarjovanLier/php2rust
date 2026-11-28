//! Laravel's routing over the table of `routes`, the answers its router gives itself, and
//! the JSON of the answers an app's code builds, as measured on Laravel 13 under `php -S`
//! (P2R-707, P2R-709).

/// An answer: its status code, its headers in order, and its body.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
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
    let answered = |mut answer: Response| {
        if has_cors(&shown) {
            if method == "OPTIONS" {
                let vary = "Access-Control-Request-Method".to_owned();
                answer.headers.push(("Vary", vary));
            }
            let origin = "*".to_owned();
            answer.headers.push(("Access-Control-Allow-Origin", origin));
        }
        Routed::Answer(answer)
    };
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
                ("Allow", others.join(",")),
                ("Cache-Control", "no-cache, private".to_owned()),
                ("Content-Type", "text/html; charset=utf-8".to_owned()),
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
    answer.headers.insert(0, ("Allow", others.join(", ")));
    answered(answer)
}

/// The answer to a CORS preflight, which Laravel gives before it routes: `asked_method` and
/// `asked_headers` are the request's `Access-Control-Request-Method` and
/// `Access-Control-Request-Headers`. `None` for any other request.
pub fn preflight(
    method: &str,
    target: &str,
    asked_method: Option<&str>,
    asked_headers: Option<&str>,
) -> Option<Response> {
    let asked_method = asked_method.filter(|_| method == "OPTIONS")?;
    raw_url_decode(shown_path(path_info(target))).filter(|shown| has_cors(shown))?;
    let vary = "Access-Control-Request-Method, Access-Control-Request-Headers";
    let headers = [
        ("Cache-Control", "no-cache, private"),
        ("Access-Control-Allow-Origin", "*"),
        ("Vary", vary),
        (
            "Access-Control-Allow-Methods",
            &asked_method.to_ascii_uppercase(),
        ),
        (
            "Access-Control-Allow-Headers",
            asked_headers.unwrap_or_default(),
        ),
        ("Access-Control-Max-Age", "0"),
        ("Content-Type", "text/html; charset=UTF-8"),
    ];
    Some(Response {
        status: 204,
        headers: headers.map(|(name, value)| (name, value.to_owned())).into(),
        body: String::new(),
    })
}

/// The path of the request target `target` as Symfony's `getPathInfo()` gives it: without
/// a scheme and host, the query, the fragment, and the front controller `/index.php`.
fn path_info(target: &str) -> &str {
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
fn shown_path(info: &str) -> &str {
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
            ("Cache-Control", "no-cache, private".to_owned()),
            ("Content-Type", "application/json".to_owned()),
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
            ("Cache-Control", "no-cache, private".to_owned()),
            ("Content-Type", "application/json".to_owned()),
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
