/// `$answer->json('<key>') === true` (P2R-914): true when `json_decode($body, true)` reads
/// the body, its top is an object, and its last member named `key` is `true`. The parser
/// checks what PHP's own checks: the grammar of RFC 8259, UTF-8, `\u` surrogate pairs and at
/// most 511 nested arrays and objects.
pub fn json_true(body: &[u8], key: &str) -> bool {
    let mut reader = JsonReader { bytes: body, at: 0 };
    reader.space();
    if reader.peek() != Some(b'{') {
        return false;
    }
    let Some(found) = reader.object(1, Some(key)) else {
        return false;
    };
    reader.space();
    reader.at == body.len() && found == Some(true)
}

struct JsonReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

/// `json_decode()`'s default depth: PHP counts the values inside the deepest array or object
/// as a level too, so 512 nested containers fail and 511 pass (measured on PHP 8.3 and 8.6).
const JSON_DEPTH: usize = 512;

impl JsonReader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> Option<()> {
        (self.peek() == Some(byte)).then(|| self.at += 1)
    }

    /// One value at `depth`; `Some(true)` when it is the literal `true`.
    fn value(&mut self, depth: usize) -> Option<bool> {
        self.space();
        match self.peek()? {
            b'{' => self.object(depth + 1, None).map(|_| false),
            b'[' => self.array(depth + 1).map(|()| false),
            b'"' => self.string().map(|_| false),
            b't' => self.word(b"true").map(|()| true),
            b'f' => self.word(b"false").map(|()| false),
            b'n' => self.word(b"null").map(|()| false),
            _ => self.number().map(|()| false),
        }
    }

    fn word(&mut self, word: &[u8]) -> Option<()> {
        self.bytes[self.at..].starts_with(word).then(|| self.at += word.len())
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Option<()> {
        let _ = self.eat(b'-');
        match self.peek()? {
            b'0' => self.at += 1,
            b'1'..=b'9' => {
                self.digits();
            }
            _ => return None,
        }
        if self.eat(b'.').is_some() && self.digits() == 0 {
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return None;
            }
        }
        Some(())
    }

    /// An object whose `{` is next; with `wanted`, `Some(found)` tells whether the last
    /// member of that name is `true`.
    fn object(&mut self, depth: usize, wanted: Option<&str>) -> Option<Option<bool>> {
        if depth >= JSON_DEPTH {
            return None;
        }
        self.eat(b'{')?;
        self.space();
        let mut found = None;
        if self.eat(b'}').is_some() {
            return Some(found);
        }
        loop {
            self.space();
            let name = self.string()?;
            self.space();
            self.eat(b':')?;
            let is_true = self.value(depth)?;
            if wanted.is_some_and(|wanted| wanted.as_bytes() == name.as_slice()) {
                found = Some(is_true);
            }
            self.space();
            if self.eat(b',').is_some() {
                continue;
            }
            self.eat(b'}')?;
            return Some(found);
        }
    }

    fn array(&mut self, depth: usize) -> Option<()> {
        if depth >= JSON_DEPTH {
            return None;
        }
        self.eat(b'[')?;
        self.space();
        if self.eat(b']').is_some() {
            return Some(());
        }
        loop {
            self.value(depth)?;
            self.space();
            if self.eat(b',').is_some() {
                continue;
            }
            return self.eat(b']');
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.bytes.get(self.at..self.at + 4)?;
        let text = std::str::from_utf8(digits).ok()?;
        if !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        self.at += 4;
        u32::from_str_radix(text, 16).ok()
    }

    /// A string whose `"` is next, decoded to its UTF-8 bytes.
    fn string(&mut self) -> Option<Vec<u8>> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let byte = self.peek()?;
            match byte {
                b'"' => {
                    self.at += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.at += 1;
                    let escaped = self.peek()?;
                    self.at += 1;
                    let simple = match escaped {
                        b'"' => Some(b'"'),
                        b'\\' => Some(b'\\'),
                        b'/' => Some(b'/'),
                        b'b' => Some(8),
                        b'f' => Some(12),
                        b'n' => Some(b'\n'),
                        b'r' => Some(b'\r'),
                        b't' => Some(b'\t'),
                        b'u' => None,
                        _ => return None,
                    };
                    if let Some(simple) = simple {
                        out.push(simple);
                        continue;
                    }
                    let first = self.hex4()?;
                    let code = match first {
                        0xD800..=0xDBFF => {
                            self.word(b"\\u")?;
                            let second = self.hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&second) {
                                return None;
                            }
                            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                        }
                        0xDC00..=0xDFFF => return None,
                        _ => first,
                    };
                    let mut buffer = [0; 4];
                    out.extend_from_slice(char::from_u32(code)?.encode_utf8(&mut buffer).as_bytes());
                }
                0..=0x1F => return None,
                0x20..=0x7F => {
                    out.push(byte);
                    self.at += 1;
                }
                _ => {
                    let length = match byte {
                        0xC2..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF4 => 4,
                        _ => return None,
                    };
                    let sequence = self.bytes.get(self.at..self.at + length)?;
                    std::str::from_utf8(sequence).ok()?;
                    out.extend_from_slice(sequence);
                    self.at += length;
                }
            }
        }
    }
}
