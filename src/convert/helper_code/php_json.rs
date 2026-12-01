/// A PHP array that a function builds only for `json_encode()`: a list, or a map of literal
/// string keys in the order PHP keeps them, with the scalars that go into it (P2R-890). A
/// module builds only the kinds its documents hold, so the rest may stay unused.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq)]
enum PhpJson {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
    List(Vec<PhpJson>),
    Map(Vec<(String, PhpJson)>),
}

#[allow(dead_code)]
impl PhpJson {
    /// `$a['<key>'] = $v` on a map: the value takes the key's place, or goes last.
    fn set(&mut self, key: &str, value: PhpJson) {
        if let PhpJson::Map(entries) = self {
            match entries.iter_mut().find(|(other, _)| other == key) {
                Some((_, slot)) => *slot = value,
                None => entries.push((key.to_owned(), value)),
            }
        }
    }

    /// `$a[] = $v` on a list.
    fn push(&mut self, value: PhpJson) {
        if let PhpJson::List(items) = self {
            items.push(value);
        }
    }

    /// `$a['<key>']` of a map; Laravel turns PHP's warning for a missing key into an
    /// exception, which the server answers as any uncaught error.
    fn get(&self, key: &str) -> PhpJson {
        match self {
            PhpJson::Map(entries) => entries
                .iter()
                .find(|(other, _)| other == key)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("Undefined array key \"{key}\"")),
            _ => panic!("Undefined array key \"{key}\""),
        }
    }

    /// The items of a list, which `...$a` spreads into another list.
    fn items(&self) -> Vec<PhpJson> {
        match self {
            PhpJson::List(items) => items.clone(),
            _ => Vec::new(),
        }
    }
}

/// `json_encode($value, $flags)`, where `flags` holds 1 for `JSON_UNESCAPED_SLASHES`, 2 for
/// `JSON_PRETTY_PRINT` and 4 for `JSON_UNESCAPED_UNICODE`: an empty array is `[]`, a map an
/// object, a string escaped as PHP escapes it (P2R-890).
fn php_json_encode(value: &PhpJson, flags: u8) -> String {
    fn text(value: &str, flags: u8, out: &mut String) {
        out.push('"');
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '/' if flags & 1 == 0 => out.push_str("\\/"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
                // PHP keeps U+2028 and U+2029 escaped also under `JSON_UNESCAPED_UNICODE`.
                c if !c.is_ascii() && (flags & 4 == 0 || matches!(c, '\u{2028}' | '\u{2029}')) => {
                    let mut units = [0u16; 2];
                    for unit in c.encode_utf16(&mut units) {
                        out.push_str(&format!("\\u{unit:04x}"));
                    }
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
    fn write(value: &PhpJson, flags: u8, depth: usize, out: &mut String) {
        let pretty = flags & 2 != 0;
        let indent = |out: &mut String, depth: usize| {
            if pretty {
                out.push('\n');
                out.push_str(&"    ".repeat(depth));
            }
        };
        match value {
            PhpJson::Null => out.push_str("null"),
            PhpJson::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            PhpJson::Int(value) => out.push_str(&value.to_string()),
            PhpJson::Text(value) => text(value, flags, out),
            PhpJson::List(items) if items.is_empty() => out.push_str("[]"),
            PhpJson::Map(entries) if entries.is_empty() => out.push_str("[]"),
            PhpJson::List(items) => {
                out.push('[');
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        out.push(',');
                    }
                    indent(out, depth + 1);
                    write(item, flags, depth + 1, out);
                }
                indent(out, depth);
                out.push(']');
            }
            PhpJson::Map(entries) => {
                out.push('{');
                for (at, (key, item)) in entries.iter().enumerate() {
                    if at > 0 {
                        out.push(',');
                    }
                    indent(out, depth + 1);
                    text(key, flags, out);
                    out.push_str(if pretty { ": " } else { ":" });
                    write(item, flags, depth + 1, out);
                }
                indent(out, depth);
                out.push('}');
            }
        }
    }
    let mut out = String::new();
    write(value, flags, 0, &mut out);
    out
}
