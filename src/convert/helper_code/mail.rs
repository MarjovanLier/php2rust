//! Laravel 13's mail through symfony/mime 7.4.24 or 8.1.10 (P2R-918): the message Symfony's
//! header classes write, Laravel's and Symfony's address checks, and the `log` transport.
//! The header and body writing follows, from `mail_header.rs`.

/// PHP's `trim()`: spaces, tabs, line feeds, returns, NUL and vertical tabs at both ends.
fn php_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\0', '\u{b}'])
}

/// The exception of a mail that Symfony refuses: its class and message.
pub type Refused = (&'static str, String);

/// `new Address($address)`: the address as the header writes it, its domain in ICU's
/// ASCII form when it has one above ASCII.
pub fn address(given: &str) -> Result<String, Refused> {
    let trimmed = php_trim(given);
    if trimmed.bytes().any(|byte| byte < 0x20 || byte == 0x7F) {
        return Err((
            "Symfony\\Component\\Mime\\Exception\\InvalidArgumentException",
            "Email address contains control characters.".to_string(),
        ));
    }
    // `Address::isValidAddrSpec`.
    let valid = super::email::message_id_valid(trimmed)
        && (trimmed.matches('@').count() < 2
            || super::email::rfc_valid(trimmed)
            || super::email::rfc_valid(&format!(
                "{}@example.com",
                &trimmed[..trimmed.rfind('@').unwrap_or_default()]
            )));
    if !valid {
        return Err((
            "Symfony\\Component\\Mime\\Exception\\RfcComplianceException",
            format!("Email \"{given}\" does not comply with addr-spec of RFC 2822."),
        ));
    }
    // `IdnAddressEncoder::encodeString`: ICU's `idn_to_ascii` gives false on an error,
    // which `sprintf` writes as nothing.
    match trimmed.rsplit_once('@') {
        Some((local, domain)) if !domain.is_ascii() => {
            Ok(format!("{local}@{}", icu_ascii(domain).unwrap_or_default()))
        }
        _ => Ok(trimmed.to_string()),
    }
}

/// ICU's `idn_to_ascii` with Symfony's options, `None` where ICU reports an error: the
/// `idna` crate's mapping, then ICU's checks of the result, an empty label other than the
/// last, a label over 63 bytes, a name over 253 bytes without its final dot, and a hyphen
/// at a label's start or end or in its third and fourth place.
fn icu_ascii(domain: &str) -> Option<String> {
    let ascii = ::idna::domain_to_ascii_cow(domain.as_bytes(), ::idna::AsciiDenyList::STD3)
        .ok()?
        .into_owned();
    let labels: Vec<&str> = ascii.split('.').collect();
    let last = labels.len() - 1;
    let named = ascii.strip_suffix('.').unwrap_or(&ascii);
    let fine = named.len() <= 253
        && labels.iter().enumerate().all(|(at, label)| {
            (!label.is_empty() || at == last)
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && !(label.get(2..4) == Some("--") && !label.starts_with("xn"))
        });
    fine.then_some(ascii)
}

/// The parts of a message that a mailable gives (P2R-917).
pub struct Mail<'a> {
    pub to: &'a str,
    pub subject: &'a str,
    pub reply_to: &'a [String],
    pub html: &'a str,
}

/// `Mail::to($to)->send(new <Mailable>(..))` on the `log` mailer (P2R-918): the message as
/// one debug record, or the exception Symfony throws. The server checked `mail.from` at
/// start: an address, and a name of atoms between spaces and tabs, or none.
pub fn send(mail: Mail<'_>) -> Result<(), Refused> {
    let from_name = crate::php2rust::web::config_text("mail.from.name").unwrap_or_default();
    let from_address = crate::php2rust::web::config_text("mail.from.address").unwrap_or_default();
    let (from_name, from_address) = (from_name.as_str(), from_address.as_str());
    // Laravel leaves out an address that PHP reads as false.
    let to = if truthy(mail.to) {
        Some(address(mail.to)?)
    } else {
        None
    };
    let mut reply_to = Vec::new();
    for given in mail.reply_to.iter().filter(|given| truthy(given)) {
        reply_to.push(address(given)?);
    }
    let Some(to) = to else {
        return Err((
            "Symfony\\Component\\Mime\\Exception\\LogicException",
            "An email must have a \"To\", \"Cc\", or \"Bcc\" header.".to_string(),
        ));
    };
    let mut random = [0u8; 16];
    ::getrandom::fill(&mut random).expect("the system gives random bytes");
    let id: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let domain = from_address
        .find('@')
        .map_or("", |at| &from_address[at..]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let from = if from_name.is_empty() {
        from_address.to_string()
    } else {
        format!("{from_name} <{from_address}>")
    };
    let smtp = matches!(setting("mail.default"), Value::Text(name) if name == "smtp");
    let mut head: Vec<Vec<u8>> = vec![
        header_line("From", from.as_bytes()),
        header_line("To", to.as_bytes()),
    ];
    if !reply_to.is_empty() {
        head.push(header_line("Reply-To", reply_to.join(", ").as_bytes()));
    }
    head.push(header_line(
        "Subject",
        &encode_words("Subject", mail.subject.as_bytes()),
    ));
    let message_id = header_line("Message-ID", format!("<{id}{domain}>").as_bytes());
    // The SMTP transport sets the `Message-ID` before Symfony adds the rest (P2R-921).
    if smtp {
        head.push(message_id.clone());
    }
    head.push(header_line("MIME-Version", b"1.0"));
    head.push(header_line("Date", rfc2822(now).as_bytes()));
    if !smtp {
        head.push(message_id);
    }
    head.push(header_line("Content-Type", b"text/html; charset=utf-8"));
    head.push(header_line("Content-Transfer-Encoding", b"quoted-printable"));
    let mut message = Vec::new();
    for line in head {
        message.extend_from_slice(&line);
        message.extend_from_slice(b"\r\n");
    }
    message.extend_from_slice(b"\r\n");
    if !smtp {
        message.extend_from_slice(canonical_lines(mail.html).as_bytes());
        crate::php2rust::web::log("debug", &String::from_utf8_lossy(&message), &[]);
        return Ok(());
    }
    message.extend_from_slice(&qp_body(mail.html.as_bytes()));
    smtp::send(&smtp_settings(), from_address, &to, &message)
}

use crate::php2rust::web::setting::Value;

/// The value the server evaluated at start for `key`, null where no config file holds it.
fn setting(key: &str) -> Value {
    crate::php2rust::routes::site_config()
        .unwrap_or_default()
        .into_iter()
        .find(|(other, _)| *other == key)
        .map_or(Value::Null, |(_, value)| value)
}

/// A setting as PHP's `(string)` writes it, `None` for null.
fn setting_text(key: &str) -> Option<String> {
    match setting(key) {
        Value::Text(text) => Some(text),
        Value::Int(number) => Some(number.to_string()),
        Value::Bool(true) => Some("1".to_string()),
        _ => None,
    }
}

/// The `smtp` mailer's settings, as Laravel hands them to Symfony (P2R-921).
fn smtp_settings() -> smtp::Settings {
    let port = setting_text("mail.mailers.smtp.port")
        .and_then(|port| port.parse().ok())
        .unwrap_or(25);
    let scheme = setting_text("mail.mailers.smtp.scheme").unwrap_or_default();
    smtp::Settings {
        host: setting_text("mail.mailers.smtp.host").unwrap_or_else(|| "localhost".to_string()),
        port,
        username: setting_text("mail.mailers.smtp.username").filter(|name| !name.is_empty()),
        password: setting_text("mail.mailers.smtp.password").unwrap_or_default(),
        implicit_tls: scheme == "smtps" || (scheme.is_empty() && port == 465),
        // `filter_var(.., FILTER_VALIDATE_BOOL)` of Symfony's `require_tls` option.
        require_tls: setting_text("mail.mailers.smtp.require_tls").is_some_and(|flag| {
            matches!(flag.to_ascii_lowercase().trim(), "1" | "true" | "on" | "yes")
        }),
        timeout: setting_text("mail.mailers.smtp.timeout")
            .and_then(|seconds| seconds.parse().ok())
            .unwrap_or(60),
        local_domain: setting_text("mail.mailers.smtp.local_domain")
            .unwrap_or_else(|| "[127.0.0.1]".to_string()),
    }
}
