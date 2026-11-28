//! Laravel's routing over the table of `routes`, and the answers its router gives itself,
//! as measured on Laravel 13 under `php -S` (P2R-707).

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
    let raw = target.split('?').next().unwrap_or_default();
    let trimmed = raw.trim_matches('/');
    let path = if trimmed.is_empty() { "/" } else { trimmed };
    let Some(decoded) = raw_url_decode(path) else {
        let mut answer = message(400, "Malformed URL.");
        answer
            .headers
            .retain(|(name, _)| *name != "Access-Control-Allow-Origin");
        return Routed::Answer(answer);
    };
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
        return Routed::Answer(message(
            404,
            &format!("The route {path} could not be found."),
        ));
    }
    if method == "OPTIONS" {
        return Routed::Answer(Response {
            status: 200,
            headers: vec![
                ("Allow", others.join(",")),
                ("Cache-Control", "no-cache, private".to_owned()),
                ("Content-Type", "text/html; charset=utf-8".to_owned()),
                ("Vary", "Access-Control-Request-Method".to_owned()),
                ("Access-Control-Allow-Origin", "*".to_owned()),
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
    Routed::Answer(answer)
}

/// The answer `{"message": ..}` of Laravel's exception handler, with `status`.
pub fn message(status: u16, text: &str) -> Response {
    Response {
        status,
        headers: vec![
            ("Cache-Control", "no-cache, private".to_owned()),
            ("Content-Type", "application/json".to_owned()),
            ("Access-Control-Allow-Origin", "*".to_owned()),
        ],
        body: format!("{{\n    \"message\": {}\n}}", json_string(text)),
    }
}

/// `text` as PHP's `json_encode` writes a string with `JSON_UNESCAPED_SLASHES`: every
/// character that is not ASCII as `\u` and four lower-case hex digits, a pair of them past
/// `U+FFFF`.
pub fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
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
