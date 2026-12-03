//! Laravel 13's HTTP client through Guzzle 8, for `Http::asForm()->post(..)` (P2R-913):
//! the request Guzzle writes, its redirects, and libcurl's messages for a failure. The JSON
//! check of P2R-914 follows.

use std::io::ErrorKind;
use std::time::{Duration, Instant};

/// An answer of the check service: its status and its body.
pub struct Answer {
    pub status: i64,
    pub body: Vec<u8>,
}

impl Answer {
    /// `->serverError()`: a status from 500 to 599.
    pub fn server_error(&self) -> bool {
        (500..600).contains(&self.status)
    }

    /// `->json('<key>') === true` (P2R-914).
    pub fn json_is_true(&self, key: &str) -> bool {
        json_true(&self.body, key)
    }
}

/// `urlencode()`: letters, digits and `-_.` as they are, a space as `+`, every other byte
/// as `%XX`.
fn urlencode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `http_build_query()` of the form: each pair in order, a null value left out.
fn form_body(form: &[(&str, Option<String>)]) -> String {
    form.iter()
        .filter_map(|(key, value)| {
            value
                .as_ref()
                .map(|value| format!("{}={}", urlencode(key), urlencode(value)))
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// The scheme and authority of `url` (`http://host:port`), when it has both.
fn origin(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (!scheme.is_empty() && !authority.is_empty()).then_some((scheme, authority))
}

/// `location` resolved against `base`: as it is with a scheme, else joined as text
/// (P2R-60).
fn resolved(base: &str, location: &str) -> String {
    // A scheme is letters, digits, `+`, `-` and `.` after a letter, then `:` (RFC 3986); a
    // `://` later in a query does not make the location absolute.
    let scheme = location.split_once(':').map(|(scheme, _)| scheme);
    let absolute = scheme.is_some_and(|scheme| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    if absolute {
        return location.to_string();
    }
    let Some((scheme, authority)) = origin(base) else {
        return location.to_string();
    };
    if let Some(rest) = location.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if location.starts_with('/') {
        return format!("{scheme}://{authority}{location}");
    }
    let path_start = scheme.len() + 3 + authority.len();
    let path = base[path_start..].split(['?', '#']).next().unwrap_or_default();
    let directory = path.rfind('/').map_or("/", |end| &path[..=end]);
    format!("{scheme}://{authority}{directory}{location}")
}

/// libcurl's message of a failure, as Guzzle's `CurlFactory` writes it.
fn curl(number: u32, text: &str, url: &str) -> String {
    format!("cURL error {number}: {text} (see https://curl.se/libcurl/c/libcurl-errors.html) for {url}")
}

/// `url` as Guzzle writes it after `for`: the scheme and host in lower case, the user info
/// as `***`, no query or fragment (P2R-913).
fn shown(url: &str) -> String {
    let Some((scheme, authority)) = origin(url) else {
        return url.to_string();
    };
    let after = &url[scheme.len() + 3 + authority.len()..];
    let path = after.split(['?', '#']).next().unwrap_or_default();
    let (user, host) = authority
        .rsplit_once('@')
        .map_or(("", authority), |(_, host)| ("***@", host));
    format!(
        "{}://{user}{}{path}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    )
}

/// The host name and the port of `url` as curl names them: no IPv6 brackets, and the
/// scheme's port when the URL names none (P2R-913).
fn host_port(url: &str) -> (String, String) {
    let (scheme, authority) = origin(url).unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .to_ascii_lowercase();
    let (name, port) = match host.strip_prefix('[') {
        Some(inner) => {
            let (name, rest) = inner.split_once(']').unwrap_or((inner, ""));
            (name.to_string(), rest.strip_prefix(':').map(str::to_string))
        }
        None => match host.rsplit_once(':') {
            Some((name, port)) => (name.to_string(), Some(port.to_string())),
            None => (host.clone(), None),
        },
    };
    let https = scheme.eq_ignore_ascii_case("https");
    let port = port.unwrap_or_else(|| if https { "443" } else { "80" }.to_string());
    (name, port)
}

/// The message of a `ConnectionException` for ureq's `error` on `url`.
fn failure(error: &ureq::Error, url: &str, started: Instant) -> String {
    let millis = started.elapsed().as_millis();
    let (host_name, port) = host_port(url);
    let host = format!("{host_name}:{port}");
    let url = shown(url);
    let url = url.as_str();
    match error {
        ureq::Error::HostNotFound => curl(6, &format!("Could not resolve host: {host_name}"), url),
        ureq::Error::ConnectionFailed => curl(
            7,
            &format!("Failed to connect to {host} after {millis} ms: Could not connect to server"),
            url,
        ),
        ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => curl(
            28,
            &format!("Connection timed out after {millis} milliseconds"),
            url,
        ),
        ureq::Error::Timeout(_) => curl(
            28,
            &format!("Operation timed out after {millis} milliseconds with 0 bytes received"),
            url,
        ),
        // Each of these comes only from `connect()`, which curl reports as error 7 whatever
        // the reason; a firewall that drops outgoing traffic gives `PermissionDenied`.
        ureq::Error::Io(io)
            if matches!(
                io.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::PermissionDenied
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::AddrNotAvailable
            ) =>
        {
            curl(
                7,
                &format!("Failed to connect to {host} after {millis} ms: Could not connect to server"),
                url,
            )
        }
        ureq::Error::Io(io) if io.kind() == ErrorKind::UnexpectedEof => {
            curl(52, "Empty reply from server", url)
        }
        ureq::Error::Io(io) if io.kind() == ErrorKind::TimedOut => curl(
            28,
            &format!("Operation timed out after {millis} milliseconds with 0 bytes received"),
            url,
        ),
        other => curl(56, &format!("Failure when receiving data from the peer: {other}"), url),
    }
}

/// `Http::asForm()->connectTimeout(connect)->timeout(total)->post(url, form)` (P2R-913):
/// the answer, or the message of the `ConnectionException` Laravel throws.
pub fn post_form(
    url: &str,
    form: &[(&str, Option<String>)],
    connect: u64,
    total: u64,
) -> Result<Answer, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("GuzzleHttp/8")
        .accept("")
        .accept_encoding("")
        .proxy(None)
        .timeout_resolve(Some(Duration::from_secs(connect)))
        .timeout_connect(Some(Duration::from_secs(connect)))
        .timeout_global(Some(Duration::from_secs(total)))
        .build()
        .into();
    let mut url = url.to_string();
    let mut body = Some(form_body(form));
    let mut redirects = 0;
    loop {
        if origin(&url).is_none() {
            return Err("URI must include a scheme and host. Use an absolute URI, a network-path reference starting with //, or configure a base_uri.".to_string());
        }
        let started = Instant::now();
        let content_type = "application/x-www-form-urlencoded";
        let sent = match &body {
            Some(body) => agent
                .post(&url)
                .header("Content-Type", content_type)
                .send(body.as_bytes()),
            None => agent.get(&url).header("Content-Type", content_type).call(),
        };
        let mut response = sent.map_err(|error| failure(&error, &url, started))?;
        let status = i64::from(response.status().as_u16());
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        if let (300..=399, Some(location)) = (status, location) {
            if redirects == 5 {
                return Err("Will not follow more than 5 redirects".to_string());
            }
            redirects += 1;
            if status == 303 || status <= 302 {
                body = None;
            }
            url = resolved(&url, &location);
            continue;
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()
            .map_err(|error| failure(&error, &url, started))?;
        return Ok(Answer { status, body });
    }
}
