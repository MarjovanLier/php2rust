/// The SMTP transport of P2R-921, as Symfony's `EsmtpTransport` speaks it: the greeting,
/// `EHLO`, `STARTTLS` when the server offers it, `LOGIN` and `PLAIN` in that order, the
/// envelope, the message with its lines dot-stuffed, and `QUIT`.
mod smtp {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;

    use super::Refused;

    const TRANSPORT: &str = "Symfony\\Component\\Mailer\\Exception\\TransportException";
    const UNEXPECTED: &str = "Symfony\\Component\\Mailer\\Exception\\UnexpectedResponseException";

    /// A plain or TLS connection to the server.
    enum Link {
        Plain(TcpStream),
        Tls(Box<::rustls::StreamOwned<::rustls::ClientConnection, TcpStream>>),
    }

    impl Read for Link {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            match self {
                Link::Plain(stream) => stream.read(buffer),
                Link::Tls(stream) => stream.read(buffer),
            }
        }
    }

    impl Write for Link {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            match self {
                Link::Plain(stream) => stream.write(bytes),
                Link::Tls(stream) => stream.write(bytes),
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            match self {
                Link::Plain(stream) => stream.flush(),
                Link::Tls(stream) => stream.flush(),
            }
        }
    }

    /// The settings of the `smtp` mailer that P2R-921 reads.
    pub struct Settings {
        pub host: String,
        pub port: u16,
        pub username: Option<String>,
        pub password: String,
        pub implicit_tls: bool,
        /// Symfony's `require_tls`: no login and no message over a link without TLS.
        pub require_tls: bool,
        pub timeout: u64,
        pub local_domain: String,
    }

    struct Session {
        reader: BufReader<Link>,
        host: String,
    }

    /// A TLS client for `host` over `stream` that trusts the Mozilla roots of `webpki-roots`
    /// and the certificates of the PEM file `SSL_CERT_FILE` names, as PHP's OpenSSL reads
    /// that file when php.ini sets no `openssl.cafile` (P2R-921).
    fn tls(host: &str, stream: TcpStream) -> Result<Link, String> {
        use ::rustls::pki_types::pem::PemObject;
        let mut roots = ::rustls::RootCertStore::empty();
        roots.extend(::webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // OpenSSL skips a file it cannot read, and so does this.
        if let Some(file) = std::env::var_os("SSL_CERT_FILE").filter(|file| !file.is_empty())
            && let Ok(certificates) = ::rustls::pki_types::CertificateDer::pem_file_iter(file)
        {
            roots.add_parsable_certificates(certificates.flatten());
        }
        let config = ::rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
            ::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|error| error.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let name = ::rustls::pki_types::ServerName::try_from(host.to_string())
            .map_err(|error| error.to_string())?;
        let mut connection = ::rustls::ClientConnection::new(std::sync::Arc::new(config), name)
            .map_err(|error| error.to_string())?;
        // The handshake ends here, as PHP's does, so a refused certificate fails the TLS step
        // and not the command after it.
        let mut stream = stream;
        while connection.is_handshaking() {
            connection
                .complete_io(&mut stream)
                .map_err(|error| error.to_string())?;
        }
        Ok(Link::Tls(Box::new(::rustls::StreamOwned::new(connection, stream))))
    }

    impl Session {
        fn link(&mut self) -> &mut Link {
            self.reader.get_mut()
        }

        /// One reply: its code and its lines, as Symfony's `getFullResponse` reads them.
        fn reply(&mut self) -> Result<(u16, String), Refused> {
            let mut text = String::new();
            loop {
                let mut line = String::new();
                let read = self
                    .reader
                    .read_line(&mut line)
                    .map_err(|error| (TRANSPORT, format!("Connection to \"{}\" has been closed unexpectedly: {error}.", self.host)))?;
                if read == 0 {
                    return Err((TRANSPORT, format!("Connection to \"{}\" has been closed unexpectedly.", self.host)));
                }
                text.push_str(&line);
                if line.as_bytes().get(3) != Some(&b'-') {
                    break;
                }
            }
            let code = text.get(..3).and_then(|code| code.parse().ok()).unwrap_or(0);
            Ok((code, text.trim().to_string()))
        }

        /// `executeCommand($command, $codes)`.
        fn command(&mut self, command: &str, codes: &[u16]) -> Result<String, Refused> {
            self.link()
                .write_all(command.as_bytes())
                .map_err(|error| (TRANSPORT, error.to_string()))?;
            self.expect(codes)
        }

        /// `assertResponseCode`.
        fn expect(&mut self, codes: &[u16]) -> Result<String, Refused> {
            let (code, text) = self.reply()?;
            if codes.contains(&code) {
                return Ok(text);
            }
            let wanted: Vec<String> = codes.iter().map(u16::to_string).collect();
            Err((
                UNEXPECTED,
                format!(
                    "Expected response code \"{}\" but got code \"{code}\", with message \"{text}\".",
                    wanted.join("/")
                ),
            ))
        }
    }

    /// Sends `message` from `from` to `to` (P2R-921).
    pub fn send(settings: &Settings, from: &str, to: &str, message: &[u8]) -> Result<(), Refused> {
        let url = format!(
            "{}{}:{}",
            if settings.implicit_tls { "ssl://" } else { "" },
            settings.host,
            settings.port
        );
        let refused = |reason: &str| {
            (
                TRANSPORT,
                format!(
                    "Connection could not be established with host \"{url}\": stream_socket_client(): Unable to connect to {url} ({reason})"
                ),
            )
        };
        let timeout = Duration::from_secs(settings.timeout);
        let address = (settings.host.as_str(), settings.port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut found| found.next())
            .ok_or_else(|| refused("Name or service not known"))?;
        let stream = TcpStream::connect_timeout(&address, timeout).map_err(|error| {
            refused(match error.kind() {
                std::io::ErrorKind::ConnectionRefused => "Connection refused",
                std::io::ErrorKind::TimedOut => "Operation timed out",
                _ => "Connection refused",
            })
        })?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let link = if settings.implicit_tls {
            tls(&settings.host, stream).map_err(|reason| {
                (
                    TRANSPORT,
                    format!("Connection could not be established with host \"{url}\": stream_socket_client(): {reason}"),
                )
            })?
        } else {
            Link::Plain(stream)
        };
        let mut session = Session {
            reader: BufReader::new(link),
            host: settings.host.clone(),
        };
        session.expect(&[220])?;
        let ehlo = format!("EHLO {}\r\n", settings.local_domain);
        let mut offers = session.command(&ehlo, &[250])?;
        let starttls = offers
            .lines()
            .skip(1)
            .any(|line| line.get(4..).is_some_and(|offer| offer.trim().eq_ignore_ascii_case("STARTTLS")));
        if !settings.implicit_tls && starttls {
            session.command("STARTTLS\r\n", &[220])?;
            let Link::Plain(stream) = session.reader.into_inner() else {
                return Err((TRANSPORT, "TLS is already running.".to_string()));
            };
            let link = tls(&settings.host, stream).map_err(|reason| (TRANSPORT, format!("Unable to connect with STARTTLS: stream_socket_enable_crypto(): {reason}")))?;
            session = Session {
                reader: BufReader::new(link),
                host: settings.host.clone(),
            };
            offers = session.command(&ehlo, &[250])?;
        }
        // A plain link sends the login in clear text, as Symfony does unless `require_tls`
        // is set, which then fails before any login or message.
        if settings.require_tls && matches!(session.reader.get_ref(), Link::Plain(_)) {
            return Err((
                TRANSPORT,
                "TLS required but neither TLS or STARTTLS are in use.".to_string(),
            ));
        }
        if let Some(username) = &settings.username {
            authenticate(&mut session, &offers, username, &settings.password)?;
        }
        let deliver = |session: &mut Session| -> Result<(), Refused> {
            session.command(&format!("MAIL FROM:<{from}>\r\n"), &[250])?;
            session.command(&format!("RCPT TO:<{to}>\r\n"), &[250, 251, 252])?;
            session.command("DATA\r\n", &[354])?;
            let mut stuffed = Vec::with_capacity(message.len());
            for (at, &byte) in message.iter().enumerate() {
                stuffed.push(byte);
                if byte == b'\n' && message.get(at + 1) == Some(&b'.') {
                    stuffed.push(b'.');
                }
            }
            session
                .link()
                .write_all(&stuffed)
                .map_err(|error| (TRANSPORT, error.to_string()))?;
            session.command("\r\n.\r\n", &[250])?;
            Ok(())
        };
        match deliver(&mut session) {
            Ok(()) => {
                let _ = session.command("QUIT\r\n", &[221]);
                Ok(())
            }
            Err(refused) => {
                let _ = session.command("RSET\r\n", &[250]);
                let _ = session.command("QUIT\r\n", &[221]);
                Err(refused)
            }
        }
    }

    /// `EsmtpTransport::handleAuth`: `LOGIN`, then `PLAIN`, of those the server offers.
    fn authenticate(session: &mut Session, offers: &str, username: &str, password: &str) -> Result<(), Refused> {
        use ::base64::Engine;
        let base64 = |text: &str| ::base64::engine::general_purpose::STANDARD.encode(text);
        let offered: Vec<String> = offers
            .lines()
            .skip(1)
            .filter_map(|line| line.get(4..))
            .filter_map(|line| line.strip_prefix("AUTH ").or_else(|| line.strip_prefix("AUTH=")))
            .flat_map(|names| names.split_whitespace().map(str::to_ascii_uppercase).collect::<Vec<_>>())
            .collect();
        let mut tried: Vec<(&str, String)> = Vec::new();
        for name in ["LOGIN", "PLAIN"] {
            if !offered.iter().any(|offer| offer == name) {
                continue;
            }
            let attempt = if name == "LOGIN" {
                session
                    .command("AUTH LOGIN\r\n", &[334])
                    .and_then(|_| session.command(&format!("{}\r\n", base64(username)), &[334]))
                    .and_then(|_| session.command(&format!("{}\r\n", base64(password)), &[235]))
            } else {
                session.command(
                    &format!("AUTH PLAIN {}\r\n", base64(&format!("{username}\0{username}\0{password}"))),
                    &[235],
                )
            };
            match attempt {
                Ok(_) => return Ok(()),
                Err((_, message)) => {
                    tried.push((name, message));
                    let _ = session.command("RSET\r\n", &[250]);
                }
            }
        }
        let names: Vec<String> = tried.iter().map(|(name, _)| format!("\"{name}\"")).collect();
        let returned: Vec<String> = tried
            .iter()
            .map(|(name, message)| format!("Authenticator \"{name}\" returned \"{message}\"."))
            .collect();
        Err((
            TRANSPORT,
            format!(
                "Failed to authenticate on SMTP server with username \"{username}\" using the following authenticators: {}. {}",
                names.join(", "),
                returned.join(" ")
            ),
        ))
    }
}
