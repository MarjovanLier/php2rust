/// `CharacterStream::UTF8_LENGTH_MAP`: the bytes of a UTF-8 character by its first byte,
/// 0 for a byte that starts none (P2R-918).
fn utf8_length(byte: u8) -> usize {
    match byte {
        0x00..=0x7F => 1,
        0x80..=0xBF => 0,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        0xF8..=0xFB => 5,
        0xFC..=0xFD => 6,
        _ => 0,
    }
}

/// PHP's `substr($text, $start, $length)`, a negative length included.
fn php_substr(text: &[u8], start: usize, length: isize) -> &[u8] {
    if start >= text.len() {
        return &[];
    }
    let end = if length < 0 {
        let end = text.len() as isize + length;
        if end < start as isize {
            return &[];
        }
        end as usize
    } else {
        (start + length as usize).min(text.len())
    };
    &text[start..end]
}

/// Symfony's `CharacterStream` over UTF-8: each character's end, and whether it marks an
/// invalid run, which a read writes as `?`.
struct CharacterStream<'a> {
    data: &'a [u8],
    ends: Vec<usize>,
    invalid: Vec<bool>,
    at: usize,
}

impl<'a> CharacterStream<'a> {
    /// `getUtf8CharPositions`: a run of bytes that start no character is one invalid
    /// character before the next valid one; a run at the end, and a character cut short
    /// at the end, are no characters.
    fn new(data: &'a [u8]) -> CharacterStream<'a> {
        let (mut ends, mut invalid) = (Vec::new(), Vec::new());
        let mut in_invalid = false;
        let mut i = 0;
        while i < data.len() {
            let size = utf8_length(data[i]);
            if size == 0 {
                in_invalid = true;
                i += 1;
                continue;
            }
            if in_invalid {
                ends.push(i);
                invalid.push(true);
                in_invalid = false;
            }
            if i + size > data.len() {
                break;
            }
            if (1..size).any(|j| !(0x80..0xC0).contains(&data[i + j])) {
                in_invalid = true;
                i += 1;
                continue;
            }
            ends.push(i + size);
            invalid.push(false);
            i += size;
        }
        CharacterStream {
            data,
            ends,
            invalid,
            at: 0,
        }
    }

    /// `readBytes($length)`.
    fn read_bytes(&mut self, length: usize) -> Option<Vec<u8>> {
        let count = self.ends.len();
        if self.at >= count {
            return None;
        }
        let end = (self.at + length).min(count);
        let mut out = Vec::new();
        let mut start = if self.at > 0 { self.ends[self.at - 1] } else { 0 };
        let mut to = start;
        while self.at < end {
            if self.invalid[self.at] {
                out.extend_from_slice(php_substr(self.data, start, to as isize - start as isize));
                out.push(b'?');
                start = self.ends[self.at];
            } else {
                to = self.ends[self.at];
            }
            self.at += 1;
        }
        out.extend_from_slice(php_substr(self.data, start, to as isize - start as isize));
        Some(out)
    }
}

/// `QpMimeHeaderEncoder`'s safe bytes: letters, digits, space and `!*+-/`.
fn header_safe(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'!' | b'*' | b'+' | b'-' | b'/')
}

/// PHP's truth of a string: neither empty nor `0`.
fn truthy(text: &str) -> bool {
    !text.is_empty() && text != "0"
}

/// `QpEncoder::encodeString` with `QpMimeHeaderEncoder`'s safe bytes and its final swaps
/// of a space and `=20` for `_`.
fn qp_header(text: &[u8], first_line_offset: usize, max_line_length: usize) -> String {
    let max = if max_line_length > 76 || max_line_length == 0 {
        76
    } else {
        max_line_length
    };
    let mut this_line_length = max as isize - first_line_offset as isize;
    let mut lines: Vec<String> = vec![String::new()];
    let mut line_length: isize = 0;
    let mut stream = CharacterStream::new(text);
    while let Some(bytes) = stream.read_bytes(4) {
        let mut encoded = String::new();
        let mut size: isize = 0;
        for byte in bytes {
            if header_safe(byte) {
                encoded.push(byte as char);
                size += 1;
            } else {
                encoded.push_str(&format!("={byte:02X}"));
                size += 3;
            }
        }
        let crlf = encoded.find("=0D=0A");
        let new_length = line_length + crlf.map_or(size, |at| at as isize);
        let current = lines.last().map(String::as_str).unwrap_or_default();
        if truthy(current) && new_length >= this_line_length {
            lines.push(String::new());
            this_line_length = max as isize;
            line_length = 0;
        }
        if let Some(line) = lines.last_mut() {
            line.push_str(&encoded);
        }
        match crlf {
            None => line_length += size,
            Some(_) => {
                let last = encoded.rfind("=0D=0A").unwrap_or_default();
                line_length = size - last as isize - 6;
            }
        }
    }
    let joined = lines.join("=\r\n");
    // `QpEncoder::standardize`.
    let mut text = joined
        .replace("\t=0D=0A", "=09\r\n")
        .replace(" =0D=0A", "=20\r\n")
        .replace("=0D=0A", "\r\n");
    match text.as_bytes().last() {
        Some(b'\t') => {
            text.pop();
            text.push_str("=09");
        }
        Some(b' ') => {
            text.pop();
            text.push_str("=20");
        }
        _ => {}
    }
    text.replace(' ', "_").replace("=20", "_").replace("=\r\n", "\r\n")
}

/// `AbstractHeader::tokenNeedsEncoding`.
fn needs_encoding(token: &[u8]) -> bool {
    token
        .iter()
        .any(|&byte| matches!(byte, 0x00..=0x08 | 0x0A..=0x1F | 0x7F..=0xFF))
}

/// `preg_split('~(?=[\t ])~', $text)`: pieces that each start at a space or tab, but the
/// first, which is empty when the text starts with one.
fn split_before_space(text: &[u8]) -> Vec<&[u8]> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (at, &byte) in text.iter().enumerate() {
        if byte == b' ' || byte == b'\t' {
            pieces.push(&text[start..at]);
            start = at;
        }
    }
    pieces.push(&text[start..]);
    pieces
}

/// `AbstractHeader::getEncodableWordTokens`.
fn encodable_word_tokens(text: &[u8]) -> Vec<Vec<u8>> {
    let mut tokens: Vec<Vec<u8>> = Vec::new();
    let mut encoded: Vec<u8> = Vec::new();
    for token in split_before_space(text) {
        if needs_encoding(token) {
            encoded.extend_from_slice(token);
        } else {
            if !encoded.is_empty() {
                tokens.push(std::mem::take(&mut encoded));
            }
            tokens.push(token.to_vec());
        }
    }
    if !encoded.is_empty() {
        tokens.push(encoded);
    }
    // `~^[\t ]+$~`: PCRE's `$` also matches before a final line feed.
    let blank = |token: &[u8]| {
        let token = token.strip_suffix(b"\n").unwrap_or(token);
        !token.is_empty() && token.iter().all(|&b| b == b' ' || b == b'\t')
    };
    let mut i = 1;
    while i + 1 < tokens.len() {
        let mut j = i;
        while j < tokens.len() && blank(&tokens[j]) {
            j += 1;
        }
        if j > i && j < tokens.len() && needs_encoding(&tokens[i - 1]) && needs_encoding(&tokens[j]) {
            let joined: Vec<u8> = tokens[i..=j].concat();
            tokens[i - 1].extend_from_slice(&joined);
            tokens.drain(i..=j);
        } else {
            i += 1;
        }
    }
    tokens
}

/// `AbstractHeader::getTokenAsEncodedWord` with the charset `utf-8` and the encoder `Q`.
fn encoded_word(token: &[u8], first_line_offset: usize) -> String {
    let wrapper = "=?utf-8?Q??=".len();
    let offset = if first_line_offset >= 75 {
        0
    } else {
        first_line_offset
    };
    qp_header(token, offset, 75 - wrapper)
        .split("\r\n")
        .map(|line| format!("=?utf-8?Q?{line}?="))
        .collect::<Vec<_>>()
        .join("\r\n ")
}

/// `AbstractHeader::encodeWords` of the header `name` with `$usedLength` -1.
fn encode_words(name: &str, input: &[u8]) -> Vec<u8> {
    let mut value: Vec<u8> = Vec::new();
    let mut used: Option<usize> = None;
    for mut token in encodable_word_tokens(input) {
        if needs_encoding(&token) {
            if matches!(token.first(), Some(b' ' | b'\t')) {
                value.push(token[0]);
                token.remove(0);
            }
            let used_length = *used.get_or_insert(name.len() + 2 + value.len());
            value.extend_from_slice(encoded_word(&token, used_length).as_bytes());
        } else {
            value.extend_from_slice(&token);
        }
    }
    value
}

/// `AbstractHeader::toString`: the body split into tokens before each space or tab and at
/// each CRLF, built back into lines of at most 76 bytes, joined with CRLF.
fn header_line(name: &str, body: &[u8]) -> Vec<u8> {
    let mut tokens: Vec<Vec<u8>> = Vec::new();
    for piece in split_before_space(body) {
        // `preg_split('~(\r\n)~', $token, -1, PREG_SPLIT_DELIM_CAPTURE)`.
        let mut start = 0;
        let mut at = 0;
        while at + 1 < piece.len() {
            if &piece[at..at + 2] == b"\r\n" {
                tokens.push(piece[start..at].to_vec());
                tokens.push(b"\r\n".to_vec());
                at += 2;
                start = at;
            } else {
                at += 1;
            }
        }
        tokens.push(piece[start..].to_vec());
    }
    let mut lines: Vec<Vec<u8>> = vec![format!("{name}: ").into_bytes()];
    for (i, token) in tokens.iter().enumerate() {
        let current = lines.last().map(Vec::as_slice).unwrap_or_default();
        let newline = token.as_slice() == b"\r\n";
        let too_long = i > 0 && current.len() + token.len() > 76;
        if newline || (too_long && !current.is_empty()) {
            lines.push(Vec::new());
        }
        if !newline && let Some(line) = lines.last_mut() {
            line.extend_from_slice(token);
        }
    }
    lines.join(&b"\r\n"[..])
}

/// `D, d M Y H:i:s +0000` of the Unix time `seconds`, as `DateHeader` writes it in UTC.
fn rfc2822(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{weekday}, {day:02} {} {year} {:02}:{:02}:{:02} +0000",
        months[(month - 1) as usize],
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// PHP's `quoted_printable_encode()` (`php_quot_print_encode`): lines of at most 75 bytes
/// with a soft break `=\r\n`, a CRLF kept, every control byte, `=`, a byte above ASCII and a
/// space before a CR as `=XX`, and a byte above ASCII kept with the rest of its UTF-8
/// sequence on its line (P2R-921).
fn php_quoted_printable(text: &[u8]) -> Vec<u8> {
    const MAX: usize = 75;
    let hex = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(text.len() * 3);
    let mut lp: usize = 0;
    let mut at = 0;
    while at < text.len() {
        let c = text[at];
        // The byte after `c`, or the NUL that ends a PHP string.
        let next = text.get(at + 1).copied().unwrap_or(0);
        if c == b'\r' && next == b'\n' && at + 1 < text.len() {
            out.extend_from_slice(b"\r\n");
            at += 2;
            lp = 0;
            continue;
        }
        let control = c < 0x20 || c == 0x7f;
        if control || c & 0x80 != 0 || c == b'=' || (c == b' ' && next == b'\r') {
            lp += 3;
            let wrap = (lp > MAX && c <= 0x7f)
                || (c > 0x7f && c <= 0xdf && lp + 3 > MAX)
                || (c > 0xdf && c <= 0xef && lp + 6 > MAX)
                || (c > 0xef && c <= 0xf4 && lp + 9 > MAX);
            if wrap {
                out.extend_from_slice(b"=\r\n");
                lp = 3;
            }
            out.extend_from_slice(&[b'=', hex[usize::from(c >> 4)], hex[usize::from(c & 0xf)]]);
        } else {
            lp += 1;
            if lp > MAX {
                out.extend_from_slice(b"=\r\n");
                lp = 1;
            }
            out.push(c);
        }
        at += 1;
    }
    out
}

/// `QpContentEncoder::encodeString`: PHP's quoted-printable, each lone `=0D` or `=0A` made
/// `=0D=0A`, each encoded line break a CRLF, a space or tab before it and at the end
/// encoded (P2R-921).
fn qp_body(body: &[u8]) -> Vec<u8> {
    let encoded = php_quoted_printable(body);
    // `preg_replace('~=0D(?!=0A)|(?<!=0D)=0A~', '=0D=0A', ..)`, on the encoded text.
    let mut paired = Vec::with_capacity(encoded.len());
    let mut at = 0;
    while at < encoded.len() {
        let rest = &encoded[at..];
        let lone_cr = rest.starts_with(b"=0D") && !rest[3..].starts_with(b"=0A");
        let lone_lf = rest.starts_with(b"=0A") && !(at >= 3 && &encoded[at - 3..at] == b"=0D");
        if lone_cr || lone_lf {
            paired.extend_from_slice(b"=0D=0A");
            at += 3;
        } else {
            paired.push(encoded[at]);
            at += 1;
        }
    }
    let replace = |text: Vec<u8>, from: &[u8], to: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len());
        let mut at = 0;
        while at < text.len() {
            if text[at..].starts_with(from) {
                out.extend_from_slice(to);
                at += from.len();
            } else {
                out.push(text[at]);
                at += 1;
            }
        }
        out
    };
    let mut text = replace(paired, b"\t=0D=0A", b"=09\r\n");
    text = replace(text, b" =0D=0A", b"=20\r\n");
    text = replace(text, b"=0D=0A", b"\r\n");
    match text.last() {
        Some(b'\t') => {
            text.pop();
            text.extend_from_slice(b"=09");
        }
        Some(b' ') => {
            text.pop();
            text.extend_from_slice(b"=20");
        }
        _ => {}
    }
    text
}

/// The body as Laravel's `log` transport writes it: Symfony's quoted-printable of it,
/// decoded again, which turns each lone CR and LF into CRLF and keeps the rest.
fn canonical_lines(body: &str) -> String {
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\r' if bytes.get(at + 1) == Some(&b'\n') => {
                out.push_str("\r\n");
                at += 2;
            }
            b'\r' | b'\n' => {
                out.push_str("\r\n");
                at += 1;
            }
            _ => {
                let next = body[at..]
                    .find(['\r', '\n'])
                    .map_or(body.len(), |found| at + found);
                out.push_str(&body[at..next]);
                at = next;
            }
        }
    }
    out
}
