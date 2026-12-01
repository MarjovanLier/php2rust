//! The private helper functions the output holds where PHP's rules differ from Rust's
//! standard library: a cast reads a leading number, `substr` clamps its offsets (P2R-160).

use super::Converter;
use crate::printer::RExpr;

/// A helper, in the order the output holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Helper {
    CtypeDigit,
    PhpInt,
    PhpOffset,
    PhpSubstr,
    PhpTrim,
    PhpLtrim,
    PhpRtrim,
    PhpUcfirst,
    PhpLcfirst,
    PhpReplace,
    PhpExplode,
    PhpPregReplace,
    PhpPregMatch,
    PhpStrtr,
    PhpCharmask,
    PhpTrimChars,
    PhpLtrimChars,
    PhpRtrimChars,
    PhpCheckdate,
    PhpUcwords,
    PhpPregReplaceCallback,
    PhpStrReplace,
    PhpDateCreateFromFormat,
    PhpDateFormat,
    PhpPregReplaceAround,
    PhpPregSplit,
    PhpStrrev,
    PhpCompare,
    PhpJsonEncode,
    PhpCarbon,
}

impl Helper {
    const ALL: [Helper; 30] = [
        Helper::CtypeDigit,
        Helper::PhpInt,
        Helper::PhpOffset,
        Helper::PhpSubstr,
        Helper::PhpTrim,
        Helper::PhpLtrim,
        Helper::PhpRtrim,
        Helper::PhpUcfirst,
        Helper::PhpLcfirst,
        Helper::PhpReplace,
        Helper::PhpExplode,
        Helper::PhpPregReplace,
        Helper::PhpPregMatch,
        Helper::PhpStrtr,
        Helper::PhpCharmask,
        Helper::PhpTrimChars,
        Helper::PhpLtrimChars,
        Helper::PhpRtrimChars,
        Helper::PhpCheckdate,
        Helper::PhpUcwords,
        Helper::PhpPregReplaceCallback,
        Helper::PhpStrReplace,
        Helper::PhpDateCreateFromFormat,
        Helper::PhpDateFormat,
        Helper::PhpPregReplaceAround,
        Helper::PhpPregSplit,
        Helper::PhpStrrev,
        Helper::PhpCompare,
        Helper::PhpJsonEncode,
        Helper::PhpCarbon,
    ];

    fn name(self) -> &'static str {
        match self {
            Helper::CtypeDigit => "ctype_digit",
            Helper::PhpInt => "php_int",
            Helper::PhpOffset => "php_offset",
            Helper::PhpSubstr => "php_substr",
            Helper::PhpTrim => "php_trim",
            Helper::PhpLtrim => "php_ltrim",
            Helper::PhpRtrim => "php_rtrim",
            Helper::PhpUcfirst => "php_ucfirst",
            Helper::PhpLcfirst => "php_lcfirst",
            Helper::PhpReplace => "php_replace",
            Helper::PhpExplode => "php_explode",
            Helper::PhpPregReplace => "php_preg_replace",
            Helper::PhpPregMatch => "php_preg_match",
            Helper::PhpStrtr => "php_strtr",
            Helper::PhpCharmask => "php_charmask",
            Helper::PhpTrimChars => "php_trim_chars",
            Helper::PhpLtrimChars => "php_ltrim_chars",
            Helper::PhpRtrimChars => "php_rtrim_chars",
            Helper::PhpCheckdate => "php_checkdate",
            Helper::PhpUcwords => "php_ucwords",
            Helper::PhpPregReplaceCallback => "php_preg_replace_callback",
            Helper::PhpStrReplace => "php_str_replace",
            Helper::PhpDateCreateFromFormat => "php_date_create_from_format",
            Helper::PhpDateFormat => "php_date_format",
            Helper::PhpPregReplaceAround => "php_preg_replace_around",
            Helper::PhpPregSplit => "php_preg_split",
            Helper::PhpStrrev => "php_strrev",
            Helper::PhpCompare => "php_compare",
            Helper::PhpJsonEncode => "php_json_encode",
            Helper::PhpCarbon => "php_carbon",
        }
    }

    /// True for a helper that names the struct of `DateTime`, which the crate root holds
    /// (P2R-330).
    pub(super) fn names_date_time(self) -> bool {
        matches!(
            self,
            Helper::PhpDateCreateFromFormat | Helper::PhpDateFormat | Helper::PhpCarbon
        )
    }

    /// The function in rustfmt's layout.
    fn text(self) -> &'static str {
        match self {
            Helper::CtypeDigit => CTYPE_DIGIT,
            Helper::PhpInt => PHP_INT,
            Helper::PhpOffset => PHP_OFFSET,
            Helper::PhpSubstr => PHP_SUBSTR,
            Helper::PhpTrim => PHP_TRIM,
            Helper::PhpLtrim => PHP_LTRIM,
            Helper::PhpRtrim => PHP_RTRIM,
            Helper::PhpUcfirst => PHP_UCFIRST,
            Helper::PhpLcfirst => PHP_LCFIRST,
            Helper::PhpReplace => PHP_REPLACE,
            Helper::PhpExplode => PHP_EXPLODE,
            Helper::PhpPregReplace => PHP_PREG_REPLACE,
            Helper::PhpPregMatch => PHP_PREG_MATCH,
            Helper::PhpStrtr => PHP_STRTR,
            Helper::PhpCharmask => PHP_CHARMASK,
            Helper::PhpTrimChars => PHP_TRIM_CHARS,
            Helper::PhpLtrimChars => PHP_LTRIM_CHARS,
            Helper::PhpRtrimChars => PHP_RTRIM_CHARS,
            Helper::PhpCheckdate => PHP_CHECKDATE,
            Helper::PhpUcwords => PHP_UCWORDS,
            Helper::PhpPregReplaceCallback => PHP_PREG_REPLACE_CALLBACK,
            Helper::PhpStrReplace => PHP_STR_REPLACE,
            Helper::PhpDateCreateFromFormat => PHP_DATE_CREATE_FROM_FORMAT,
            Helper::PhpDateFormat => PHP_DATE_FORMAT,
            Helper::PhpPregReplaceAround => PHP_PREG_REPLACE_AROUND,
            Helper::PhpPregSplit => PHP_PREG_SPLIT,
            Helper::PhpStrrev => PHP_STRREV,
            Helper::PhpCompare => PHP_COMPARE,
            Helper::PhpJsonEncode => PHP_JSON_ENCODE,
            Helper::PhpCarbon => PHP_CARBON,
        }
    }

    /// The lines of the function, one output item.
    pub(super) fn lines(self) -> Vec<String> {
        self.text().lines().map(str::to_owned).collect()
    }
}

/// True when `name` is the Rust name of a helper, which a function, variable or parameter
/// of that name would hide (P2R-31).
pub(super) fn is_helper(name: &str) -> bool {
    Helper::ALL.iter().any(|helper| helper.name() == name)
}

/// The problem of such a name (P2R-31).
pub(super) const HELPER_NAME: &str =
    "this name is the Rust name of a helper the output may hold, which it would hide (P2R-31)";

impl Converter<'_> {
    /// A call of `helper`, which the module that converts then holds.
    pub(super) fn helper_call(&mut self, helper: Helper, arguments: Vec<RExpr>) -> RExpr {
        self.helpers.insert((self.current_module, helper));
        RExpr::Call(helper.name().to_owned(), arguments)
    }
}

/// `ctype_digit()`: true when the string is not empty and every byte is an ASCII digit.
const CTYPE_DIGIT: &str = r"fn ctype_digit(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}";

/// `(int)` of a string: the number at its start, as PHP reads it (P2R-166).
const PHP_INT: &str = r"fn php_int(text: &str) -> i64 {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
    let bytes = text.as_bytes();
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let whole = end;
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    if end == digits || (end == digits + 1 && whole == digits) {
        return 0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            end = exponent;
            while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
        }
    }
    if end == whole {
        if let Ok(value) = text[..end].parse::<i64>() {
            return value;
        }
    }
    let value: f64 = text[..end].parse().unwrap_or(0.0);
    if value.is_finite() { value as i64 } else { 0 }
}";

/// `$s[$i]`: the one byte at the offset, which counts from the end when negative
/// (P2R-165).
const PHP_OFFSET: &str = r"fn php_offset(text: &str, index: i64) -> String {
    let at = if index < 0 {
        text.len() as i64 + index
    } else {
        index
    } as usize;
    String::from_utf8_lossy(&text.as_bytes()[at..at + 1]).into_owned()
}";

/// `substr()` with PHP 8's rules for a start or length past either end (P2R-164).
const PHP_SUBSTR: &str = r"fn php_substr(text: &str, start: i64, length: Option<i64>) -> String {
    let size = text.len() as i64;
    if start > size {
        return String::new();
    }
    let start = if start < 0 {
        (size + start).max(0)
    } else {
        start
    };
    let rest = size - start;
    let length = match length {
        Some(length) if length < 0 => (rest + length).max(0),
        Some(length) => length.min(rest),
        None => rest,
    };
    let (from, to) = (start as usize, (start + length) as usize);
    String::from_utf8_lossy(&text.as_bytes()[from..to]).into_owned()
}";

/// `trim()`, `ltrim()` and `rtrim()` with PHP's default bytes, which leave `\x0C` and
/// Unicode spaces where Rust's `trim` removes them (P2R-182).
const PHP_TRIM: &str = r"fn php_trim(text: &str) -> String {
    text.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
        .to_string()
}";

const PHP_LTRIM: &str = r"fn php_ltrim(text: &str) -> String {
    text.trim_start_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
        .to_string()
}";

const PHP_RTRIM: &str = r"fn php_rtrim(text: &str) -> String {
    text.trim_end_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
        .to_string()
}";

/// `ucfirst()` and `lcfirst()`: the first byte when it is an ASCII letter (P2R-183).
const PHP_UCFIRST: &str = r"fn php_ucfirst(text: &str) -> String {
    let mut text = text.to_string();
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}";

const PHP_LCFIRST: &str = r"fn php_lcfirst(text: &str) -> String {
    let mut text = text.to_string();
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_lowercase();
    }
    text
}";

/// `strrev()`, which reverses bytes: a reversed character of more than one byte is not
/// UTF-8 and becomes U+FFFD (P2R-800). The file is also the code the tests and proofs run.
const PHP_STRREV: &str = include_str!("helper_code/php_strrev.rs");

#[cfg(any(test, kani))]
include!("helper_code/php_strrev.rs");

/// `<`, `>`, `<=` and `>=` on two strings, as PHP 8's `zendi_smart_str_compare` orders
/// them: numeric strings as numbers, with its overflow rules, other strings by their bytes
/// (P2R-810). The file is also the code the tests and proofs run; a seeded fuzz of four
/// million pairs matched PHP 8.3 to 8.6 on 30 Nov 2026.
const PHP_COMPARE: &str = include_str!("helper_code/php_compare.rs");

#[cfg(any(test, kani))]
include!("helper_code/php_compare.rs");

/// A date Laravel reads from the text the database stores (`Model::asDateTime`): the model's
/// `Y-m-d H:i:s`, or `Y-m-d` at the start of the day where the text matches
/// `^\d{4}-\d{1,2}-\d{1,2}$`; any other text, which Laravel reads as a Unix time or hands to
/// `Carbon::parse`, panics (P2R-405, P2R-60).
const PHP_CARBON: &str = r#"fn php_carbon(text: &str) -> PhpDateTime {
    let parts: Vec<&str> = text.split('-').collect();
    let digits = |part: &str, low: usize, high: usize| {
        (low..=high).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    let day = parts.len() == 3
        && digits(parts[0], 4, 4)
        && digits(parts[1], 1, 2)
        && digits(parts[2], 1, 2);
    let read = if day {
        php_date_create_from_format("!Y-m-d", text)
    } else {
        php_date_create_from_format("Y-m-d H:i:s", text)
    };
    read.unwrap_or_else(|| panic!("Laravel reads the stored date {text:?} with Carbon::parse, which php2rust does not"))
}"#;

/// `json_encode()` of a document of P2R-890, with the type it reads; the file is also the
/// code the tests run.
const PHP_JSON_ENCODE: &str = include_str!("helper_code/php_json.rs");

#[cfg(test)]
include!("helper_code/php_json.rs");

/// `str_replace()`, which gives the subject unchanged for an empty search, where Rust's
/// `replace` inserts the replacement between every character (P2R-185).
const PHP_REPLACE: &str = r"fn php_replace(search: &str, replace: &str, subject: &str) -> String {
    if search.is_empty() {
        subject.to_string()
    } else {
        subject.replace(search, replace)
    }
}";

/// `explode()`, which PHP stops with a `ValueError` on an empty separator (P2R-186).
const PHP_EXPLODE: &str = r#"fn php_explode(separator: &str, text: &str) -> Vec<String> {
    assert!(
        !separator.is_empty(),
        "explode(): separator must not be empty"
    );
    text.split(separator).map(str::to_owned).collect()
}"#;

/// `preg_replace()` of a pattern without `u`, which PCRE matches on bytes with ASCII
/// classes, as `regex::bytes` does in `(?-u)` mode; the replacement holds no group
/// reference (P2R-261).
const PHP_PREG_REPLACE: &str = r#"fn php_preg_replace(pattern: &str, replacement: &str, subject: &str) -> String {
    let regex = ::regex::bytes::Regex::new(pattern).expect("php2rust checked this pattern");
    let replacement = ::regex::bytes::NoExpand(replacement.as_bytes());
    String::from_utf8_lossy(&regex.replace_all(subject.as_bytes(), replacement)).into_owned()
}"#;

/// `preg_replace()` of a pattern with look-around, on `fancy-regex` in its ASCII bytes mode,
/// as PCRE without `u` matches; a search past the backtrack limit panics (P2R-550).
const PHP_PREG_REPLACE_AROUND: &str = r#"fn php_preg_replace_around(pattern: &str, replacement: &str, subject: &str) -> String {
    let regex = ::fancy_regex::RegexBuilder::new(pattern)
        .bytes_mode(::fancy_regex::BytesMode::Ascii)
        .build()
        .expect("php2rust checked this pattern");
    let bytes = subject.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut last = 0;
    for found in regex.find_iter(bytes) {
        let found = found.expect("the pattern passed the backtrack limit");
        out.extend_from_slice(&bytes[last..found.start()]);
        out.extend_from_slice(replacement.as_bytes());
        last = found.end();
    }
    out.extend_from_slice(&bytes[last..]);
    String::from_utf8_lossy(&out).into_owned()
}"#;

/// `preg_split()` of a pattern with `u` on `fancy-regex` in its Unicode mode: the text
/// before each match, then with `captures` each group up to the last one that took part,
/// and the text after the last match; a search past the backtrack limit panics (P2R-580).
const PHP_PREG_SPLIT: &str = r#"fn php_preg_split(pattern: &str, subject: &str, captures: bool) -> Vec<String> {
    let regex = ::fancy_regex::Regex::new(pattern).expect("php2rust checked this pattern");
    let mut parts = Vec::new();
    let mut last = 0;
    for groups in regex.captures_iter(subject) {
        let groups = groups.expect("the pattern passed the backtrack limit");
        let whole = groups.get(0).expect("a match has group 0");
        parts.push(subject[last..whole.start()].to_string());
        if captures {
            let used = (1..groups.len())
                .rev()
                .find(|&group| groups.get(group).is_some())
                .unwrap_or(0);
            for group in 1..=used {
                parts.push(groups.get(group).map_or("", |m| m.as_str()).to_string());
            }
        }
        last = whole.end();
    }
    parts.push(subject[last..].to_string());
    parts
}"#;

/// `preg_match()` of a pattern of P2R-260 or P2R-320 where its result is read as a bool
/// (P2R-262).
const PHP_PREG_MATCH: &str = r#"fn php_preg_match(pattern: &str, subject: &str) -> bool {
    ::regex::bytes::Regex::new(pattern)
        .expect("php2rust checked this pattern")
        .is_match(subject.as_bytes())
}"#;

/// `strtr()` with a map: at each position the longest key that matches, whatever the order
/// of the pairs, and no second look at a value it put in. Every key is valid UTF-8, so a
/// step by characters where no key matches gives PHP's byte result (P2R-282).
const PHP_STRTR: &str = r"fn php_strtr(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let longest = pairs
            .iter()
            .filter(|(key, _)| !key.is_empty() && rest.starts_with(key))
            .max_by_key(|(key, _)| key.len());
        match longest {
            Some((key, value)) => {
                out.push_str(value);
                rest = &rest[key.len()..];
            }
            None => {
                out.push(next);
                rest = &rest[next.len_utf8()..];
            }
        }
    }
    out
}";

/// PHP's byte mask of a `trim()` character list: `a..z` adds a range, and a `..` that
/// starts no range adds nothing, where PHP warns (P2R-291).
const PHP_CHARMASK: &str = r"fn php_charmask(characters: &str) -> [bool; 256] {
    let input = characters.as_bytes();
    let mut mask = [false; 256];
    let mut at = 0;
    while at < input.len() {
        let first = input[at];
        if at + 3 < input.len()
            && input[at + 1] == b'.'
            && input[at + 2] == b'.'
            && input[at + 3] >= first
        {
            for byte in first..=input[at + 3] {
                mask[usize::from(byte)] = true;
            }
            at += 4;
        } else if at + 1 < input.len() && first == b'.' && input[at + 1] == b'.' {
            at += 1;
        } else {
            mask[usize::from(first)] = true;
            at += 1;
        }
    }
    mask
}";

/// `trim()`, `ltrim()` and `rtrim()` with a character list, on bytes (P2R-291).
const PHP_TRIM_CHARS: &str = r"fn php_trim_chars(text: &str, characters: &str) -> String {
    let mask = php_charmask(characters);
    let bytes = text.as_bytes();
    let start = bytes
        .iter()
        .position(|&byte| !mask[usize::from(byte)])
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|&byte| !mask[usize::from(byte)])
        .map_or(start, |last| last + 1);
    String::from_utf8_lossy(&bytes[start..end]).into_owned()
}";

const PHP_LTRIM_CHARS: &str = r"fn php_ltrim_chars(text: &str, characters: &str) -> String {
    let mask = php_charmask(characters);
    let bytes = text.as_bytes();
    let start = bytes
        .iter()
        .position(|&byte| !mask[usize::from(byte)])
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}";

const PHP_RTRIM_CHARS: &str = r"fn php_rtrim_chars(text: &str, characters: &str) -> String {
    let mask = php_charmask(characters);
    let bytes = text.as_bytes();
    let end = bytes
        .iter()
        .rposition(|&byte| !mask[usize::from(byte)])
        .map_or(0, |last| last + 1);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}";

/// `checkdate()`: a year from 1 to 32767 and a day of that month, with the Gregorian
/// leap years (P2R-292).
const PHP_CHECKDATE: &str = r"fn php_checkdate(month: i64, day: i64, year: i64) -> bool {
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    (1..=32767).contains(&year) && (1..=days).contains(&day)
}";

/// `ucwords()` with PHP's default delimiters: the first byte and each byte after a space,
/// tab, carriage return, line feed, form feed or vertical tab become ASCII capitals
/// (P2R-303).
const PHP_UCWORDS: &str = r#"fn php_ucwords(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let mut start = true;
    for byte in &mut bytes {
        if start {
            byte.make_ascii_uppercase();
        }
        start = matches!(*byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0C' | b'\x0B');
    }
    String::from_utf8(bytes).expect("only ASCII letters changed")
}"#;

/// `preg_replace_callback()` of a pattern without `u`: the callback gets the keys "0" to
/// the last group that took part in the match, with "" for a group before it that did not,
/// as PHP passes them (P2R-302).
const PHP_PREG_REPLACE_CALLBACK: &str = r#"fn php_preg_replace_callback(
    pattern: &str,
    callback: impl Fn(&IndexMap<String, String>) -> String,
    subject: &str,
) -> String {
    let regex = ::regex::bytes::Regex::new(pattern).expect("php2rust checked this pattern");
    let bytes = subject.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut last = 0;
    for groups in regex.captures_iter(bytes) {
        let whole = groups.get(0).expect("a match has group 0");
        out.extend_from_slice(&bytes[last..whole.start()]);
        let taken = (0..groups.len())
            .rev()
            .find(|&at| groups.get(at).is_some())
            .unwrap_or(0);
        let matches: IndexMap<String, String> = (0..=taken)
            .map(|at| {
                let text = groups.get(at).map_or(&b""[..], |group| group.as_bytes());
                (at.to_string(), String::from_utf8_lossy(text).into_owned())
            })
            .collect();
        out.extend_from_slice(callback(&matches).as_bytes());
        last = whole.end();
    }
    out.extend_from_slice(&bytes[last..]);
    String::from_utf8_lossy(&out).into_owned()
}"#;

/// `str_replace()` with an array: each search in order, a later one seeing what the earlier
/// ones put in, with the replacement at its position, "" where they run out, or the one
/// string replacement; an empty search is skipped (P2R-310).
const PHP_STR_REPLACE: &str = r#"fn php_str_replace(
    searches: &[&str],
    search_is_text: bool,
    replaces: &[&str],
    replace_is_text: bool,
    subject: &str,
) -> String {
    if search_is_text && !replace_is_text {
        panic!(
            "str_replace(): Argument #2 ($replace) must be of type string when argument #1 ($search) is a string"
        );
    }
    let mut out = subject.to_string();
    for (at, search) in searches.iter().enumerate() {
        let replace = if replace_is_text {
            replaces[0]
        } else {
            replaces.get(at).copied().unwrap_or("")
        };
        if !search.is_empty() {
            out = out.replace(search, replace);
        }
    }
    out
}"#;

/// The struct of PHP's `DateTime`, which the output holds once, where it holds shape structs
/// (P2R-330).
pub(super) fn date_time_lines() -> Vec<String> {
    [
        "#[derive(Clone, Copy, Debug)]",
        "pub struct PhpDateTime {",
        "    pub year: i64,",
        "    pub month: i64,",
        "    pub day: i64,",
        "    pub hour: i64,",
        "    pub minute: i64,",
        "    pub second: i64,",
        "}",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// `DateTime::createFromFormat()`: the format read at run time with PHP's widths, fills and
/// carries, up to its first NUL as PHP reads it; a NUL in the text panics where PHP throws a
/// `ValueError`, and a letter the helper does not read panics before the text is read, as
/// PHP reads such a letter wherever it stands. `e` reads the time zone UTC and panics at any
/// other zone (P2R-591). The carry reads every field of the raw date, so rustc sees them
/// read even where nothing else does (P2R-50, P2R-331).
const PHP_DATE_CREATE_FROM_FORMAT: &str = r#"fn php_date_create_from_format(format: &str, text: &str) -> Option<PhpDateTime> {
    fn civil(days: i64) -> (i64, i64, i64) {
        let days = days + 719468;
        let era = days.div_euclid(146097);
        let day_of_era = days - era * 146097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        (year_of_era + era * 400 + i64::from(month <= 2), month, day)
    }
    fn first_day(year: i64, month: i64) -> i64 {
        let year = year - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5;
        era * 146097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year
            - 719468
    }
    assert!(
        !text.contains('\0'),
        "DateTime::createFromFormat(): Argument #2 ($datetime) must not contain any null bytes"
    );
    let format = format.split('\0').next().unwrap_or_default();
    let mut scan = format.bytes();
    while let Some(byte) = scan.next() {
        match byte {
            b'\\' => {
                scan.next();
            }
            b'Y' | b'y' | b'm' | b'n' | b'd' | b'j' | b'H' | b'G' | b'h' | b'g' | b'i' | b's'
            | b'e' | b'A' | b'a' => {}
            b'*' | b'+' | b'A'..=b'Z' | b'a'..=b'z' => panic!(
                "the date format character {} is not supported by php2rust",
                char::from(byte)
            ),
            _ => {}
        }
    }
    let (format, text) = (format.as_bytes(), text.as_bytes());
    let epoch = [1970, 1, 1, 0, 0, 0];
    let mut fields: [Option<i64>; 6] = [None; 6];
    let (mut next, mut at) = (0, 0);
    while next < format.len() && at < text.len() {
        let byte = format[next];
        next += 1;
        match byte {
            b'Y' | b'y' | b'm' | b'n' | b'd' | b'j' | b'H' | b'G' | b'h' | b'g' | b'i' | b's' => {
                let (field, width) = match byte {
                    b'Y' => (0, 4),
                    b'y' => (0, 2),
                    b'm' | b'n' => (1, 2),
                    b'd' | b'j' => (2, 2),
                    b'H' | b'G' | b'h' | b'g' => (3, 2),
                    b'i' => (4, 2),
                    _ => (5, 2),
                };
                let start = at;
                while at < text.len() && at - start < width && text[at].is_ascii_digit() {
                    at += 1;
                }
                if at == start || (matches!(byte, b'i' | b's') && at - start < 2) {
                    return None;
                }
                let mut value = text[start..at]
                    .iter()
                    .fold(0, |value, digit| value * 10 + i64::from(digit - b'0'));
                if byte == b'y' {
                    value += if value < 70 { 2000 } else { 1900 };
                }
                if matches!(byte, b'h' | b'g') && value > 12 {
                    return None;
                }
                fields[field] = Some(value);
            }
            b'A' | b'a' => {
                let rest = &text[at..];
                let (pm, used) = match rest {
                    [first, b'.', m, b'.', ..] if m.eq_ignore_ascii_case(&b'm') => (*first, 4),
                    [first, m, ..] if m.eq_ignore_ascii_case(&b'm') => (*first, 2),
                    _ => return None,
                };
                let pm = match pm.to_ascii_lowercase() {
                    b'a' => false,
                    b'p' => true,
                    _ => return None,
                };
                let hour = fields[3]?;
                fields[3] = Some(match (pm, hour) {
                    (false, 12) => 0,
                    (true, hour) if hour != 12 => hour + 12,
                    (_, hour) => hour,
                });
                at += used;
            }
            b'e' => {
                assert!(
                    !matches!(text[at], b'+' | b'-'),
                    "php2rust reads only the time zone UTC"
                );
                let start = at;
                while at < text.len()
                    && (text[at].is_ascii_alphabetic() || b"/_".contains(&text[at]))
                {
                    at += 1;
                }
                if at == start {
                    return None;
                }
                assert!(
                    text[start..at].eq_ignore_ascii_case(b"UTC"),
                    "php2rust reads only the time zone UTC"
                );
            }
            b'!' => fields = epoch.map(Some),
            b'|' => {
                for (field, value) in fields.iter_mut().zip(epoch) {
                    field.get_or_insert(value);
                }
            }
            b' ' => loop {
                match text[at..] {
                    [b' ' | b'\t', ..] => at += 1,
                    [0xC2, 0xA0, ..] => at += 2,
                    [0xE2, 0x80, 0xAF, ..] => at += 3,
                    _ => break,
                }
            },
            b'#' if b";:/.,-()".contains(&text[at]) => at += 1,
            b'?' => at += 1,
            b'\\' if format.get(next) == Some(&text[at]) => {
                next += 1;
                at += 1;
            }
            b'#' | b'\\' => return None,
            other if other == text[at] => at += 1,
            _ => return None,
        }
    }
    if at < text.len() {
        return None;
    }
    for &byte in &format[next..] {
        match byte {
            b'!' => fields = epoch.map(Some),
            b'|' => {
                for (field, value) in fields.iter_mut().zip(epoch) {
                    field.get_or_insert(value);
                }
            }
            _ => return None,
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let (year, month, day) = civil(now.div_euclid(86400));
    let clock = now.rem_euclid(86400);
    let filled = if fields[3..].iter().any(Option::is_some) {
        [year, month, day, 0, 0, 0]
    } else {
        [year, month, day, clock / 3600, clock / 60 % 60, clock % 60]
    };
    let [year, month, day, hour, minute, second] =
        std::array::from_fn(|field| fields[field].unwrap_or(filled[field]));
    let raw = PhpDateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    };
    let seconds = raw.hour * 3600 + raw.minute * 60 + raw.second;
    let months = raw.year * 12 + raw.month - 1;
    let (year, month, day) = civil(
        first_day(months.div_euclid(12), months.rem_euclid(12) + 1)
            + raw.day
            - 1
            + seconds.div_euclid(86400),
    );
    let clock = seconds.rem_euclid(86400);
    Some(PhpDateTime {
        year,
        month,
        day,
        hour: clock / 3600,
        minute: clock / 60 % 60,
        second: clock % 60,
    })
}"#;

/// `DateTime::format()`: each letter of the format replaced by a field; a last `\` writes
/// the NUL that ends PHP's format string (P2R-332).
const PHP_DATE_FORMAT: &str = r#"fn php_date_format(date: PhpDateTime, format: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = format.bytes();
    while let Some(byte) = bytes.next() {
        let text = match byte {
            b'd' => format!("{:02}", date.day),
            b'j' => date.day.to_string(),
            b'm' => format!("{:02}", date.month),
            b'n' => date.month.to_string(),
            b'Y' if date.year < 0 => format!("-{:04}", -date.year),
            b'Y' => format!("{:04}", date.year),
            b'y' => format!("{:02}", date.year % 100),
            b'H' => format!("{:02}", date.hour),
            b'G' => date.hour.to_string(),
            b'h' => format!("{:02}", (date.hour + 11) % 12 + 1),
            b'g' => ((date.hour + 11) % 12 + 1).to_string(),
            b'A' => (if date.hour < 12 { "AM" } else { "PM" }).to_owned(),
            b'a' => (if date.hour < 12 { "am" } else { "pm" }).to_owned(),
            b'i' => format!("{:02}", date.minute),
            b's' => format!("{:02}", date.second),
            b'F' => [
                "January", "February", "March", "April", "May", "June", "July", "August",
                "September", "October", "November", "December",
            ][(date.month - 1) as usize]
                .to_owned(),
            b'P' => "+00:00".to_owned(),
            b'\\' => {
                out.push(bytes.next().unwrap_or(0));
                continue;
            }
            letter if letter.is_ascii_alphabetic() => panic!(
                "the date format character {} is not supported by php2rust",
                char::from(letter)
            ),
            other => {
                out.push(other);
                continue;
            }
        };
        out.extend(text.bytes());
    }
    String::from_utf8_lossy(&out).into_owned()
}"#;

/// The hour that `h` and `g` write, as `PHP_DATE_FORMAT` computes it (P2R-592). The helper
/// is text, so this copy is what the tests and the proofs read; `the_copies_match_the_helpers`
/// checks that the text holds the same expression.
#[cfg(any(test, kani))]
fn twelve_hour(hour: i64) -> i64 {
    (hour + 11) % 12 + 1
}

/// The hour after `A` or `a` reads `pm` or `am`, as `PHP_DATE_CREATE_FROM_FORMAT` computes
/// it (P2R-592).
#[cfg(any(test, kani))]
fn meridian(pm: bool, hour: i64) -> i64 {
    match (pm, hour) {
        (false, 12) => 0,
        (true, hour) if hour != 12 => hour + 12,
        (_, hour) => hour,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copies_match_the_helpers() {
        assert!(PHP_DATE_FORMAT.contains("format!(\"{:02}\", (date.hour + 11) % 12 + 1)"));
        assert!(PHP_DATE_FORMAT.contains("((date.hour + 11) % 12 + 1).to_string()"));
        let arms = "fields[3] = Some(match (pm, hour) {\n                    (false, 12) => 0,\n                    (true, hour) if hour != 12 => hour + 12,\n                    (_, hour) => hour,\n                });";
        assert!(PHP_DATE_CREATE_FROM_FORMAT.contains(arms));
    }

    /// The values PHP 8.3 to 8.6 gave on 29 Nov 2026 (P2R-592).
    #[test]
    fn the_clock_gives_what_php_gave() {
        let written: Vec<i64> = [0, 1, 11, 12, 13, 23].map(twelve_hour).into();
        assert_eq!(written, [12, 1, 11, 12, 1, 11]);
        assert_eq!(meridian(false, 12), 0);
        assert_eq!(meridian(true, 12), 12);
        assert_eq!(meridian(true, 1), 13);
        assert_eq!(meridian(true, 0), 12);
        assert_eq!(meridian(false, 0), 0);
        // `13 PM` carries into the next day, as PHP's `13:30 PM` does.
        assert_eq!(meridian(true, 13), 25);
    }

    /// Strings PHP 8.5 wrote for these documents on 1 Dec 2026, as the golden fixture
    /// p2r-890-json-escapes records them (P2R-890).
    #[test]
    fn php_json_encode_writes_as_php_did() {
        let text = |value: &str| PhpJson::List(vec![PhpJson::Text(value.to_owned())]);
        assert_eq!(
            php_json_encode(&text("\u{7f}/\"\\"), 0),
            "[\"\u{7f}\\/\\\"\\\\\"]"
        );
        assert_eq!(
            php_json_encode(&text("\u{1f600}\u{e9}"), 0),
            "[\"\\ud83d\\ude00\\u00e9\"]"
        );
        assert_eq!(
            php_json_encode(&text("\u{2028}\u{e9}/"), 4 | 1),
            "[\"\\u2028\u{e9}/\"]"
        );
        let mut map = PhpJson::Map(Vec::new());
        assert_eq!(php_json_encode(&map, 2), "[]");
        map.set("a", PhpJson::Int(1));
        map.set("b", PhpJson::List(vec![PhpJson::Null, PhpJson::Bool(true)]));
        map.set("a", PhpJson::Int(2));
        assert_eq!(
            php_json_encode(&map, 2),
            "{\n    \"a\": 2,\n    \"b\": [\n        null,\n        true\n    ]\n}"
        );
        assert_eq!(map.get("a"), PhpJson::Int(2));
    }

    /// Orders PHP 8.3 to 8.6 gave for `<` and `<=` both ways round on 30 Nov 2026, the
    /// cases of the unit fixture p2r-810-id-numbers-strings (P2R-810).
    #[test]
    fn php_compare_orders_as_php_did() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let measured = [
            ("abc", "b", Less),
            ("10", "9", Greater),
            (" 1", "2", Less),
            ("1e3", "1000", Equal),
            ("9223372036854775808", "9223372036854775809", Less),
            ("-9223372036854775808 ", "-9223372036854775808", Less),
            ("1e999", "2e999", Less),
            ("abc", "abc", Equal),
            ("Z", "a", Less),
            ("/", "0", Less),
        ];
        for (left, right, order) in measured {
            assert_eq!(php_compare(left, right), order, "{left:?} {right:?}");
            assert_eq!(
                php_compare(right, left),
                order.reverse(),
                "{right:?} {left:?}"
            );
        }
    }

    /// A seeded fuzz over strings built from the pieces of PHP's numeric strings: the order
    /// reverses with its operands, every string equals itself, and two strings without a
    /// digit compare by their bytes, as PHP's `zend_binary_strcmp` does (P2R-810).
    #[test]
    fn php_compare_is_consistent_on_seeded_strings() {
        const PIECES: [&str; 24] = [
            "",
            " ",
            "\t",
            "\n",
            "-",
            "+",
            ".",
            "e",
            "E",
            "0",
            "00",
            "1",
            "5",
            "9",
            "0.5",
            ".5",
            "5.",
            "1e3",
            "1e999",
            "a",
            "Z",
            "9223372036854775807",
            "9223372036854775808",
            "99999999999999999999",
        ];
        let mut seed: u64 = 30_112_026;
        let mut next = |bound: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % bound
        };
        for _ in 0..200_000 {
            let mut pair = [String::new(), String::new()];
            for text in &mut pair {
                for _ in 0..next(4) {
                    text.push_str(PIECES[next(PIECES.len())]);
                }
            }
            let [left, right] = &pair;
            let order = php_compare(left, right);
            assert_eq!(
                order,
                php_compare(right, left).reverse(),
                "{left:?} {right:?}"
            );
            assert_eq!(
                php_compare(left, left),
                std::cmp::Ordering::Equal,
                "{left:?}"
            );
            let digits = |text: &str| text.bytes().any(|byte| byte.is_ascii_digit());
            if !digits(left) && !digits(right) {
                assert_eq!(
                    order,
                    left.as_bytes().cmp(right.as_bytes()),
                    "{left:?} {right:?}"
                );
            }
        }
    }

    /// `strrev()` gives PHP's bytes for ASCII text and U+FFFD for each byte of a reversed
    /// character of more than one byte (P2R-800).
    #[test]
    fn php_strrev_reverses_bytes() {
        assert_eq!(php_strrev("12 3"), "3 21");
        assert_eq!(php_strrev(""), "");
        assert_eq!(php_strrev(&php_strrev("round trip")), "round trip");
        assert_eq!(php_strrev("a\u{e9}"), "\u{fffd}\u{fffd}a");
    }
}

/// Run with `scripts/prove.sh kani`, which caps memory and time.
#[cfg(kani)]
mod proofs {
    use super::*;

    /// `h` or `g` with `A` writes every hour of the day as text that the helper reads back
    /// to the same hour, and the written hour is one of 1 to 12 (P2R-592).
    #[kani::proof]
    fn a_twelve_hour_time_reads_back_as_the_hour_it_wrote() {
        let hour: i64 = kani::any();
        kani::assume((0..=23).contains(&hour));
        let written = twelve_hour(hour);
        assert!((1..=12).contains(&written));
        assert_eq!(meridian(hour >= 12, written), hour);
    }

    /// For an hour that `h` or `g` can read, `am` gives the first half of the day and `pm`
    /// the second, whatever the hour (P2R-592).
    #[kani::proof]
    fn a_meridian_puts_the_hour_in_its_half_of_the_day() {
        let hour: i64 = kani::any();
        kani::assume((0..=12).contains(&hour));
        let pm: bool = kani::any();
        kani::cover!(pm && hour == 12, "noon");
        kani::cover!(!pm && hour == 12, "midnight");
        assert_eq!(meridian(pm, hour), hour % 12 + if pm { 12 } else { 0 });
    }

    /// For every one-byte ASCII string, `$byte >= '0' && $byte <= '9'` holds exactly for
    /// the ten digits, as SouthAfricanIDValidator's `sanitise()` relies on (P2R-810).
    /// Run it with `PROVE_MAX_MB=12288`: it peaked at 10.1 GB in 337 s on 30 Nov 2026.
    #[kani::proof]
    #[kani::unwind(3)]
    fn a_byte_is_between_zero_and_nine_exactly_when_it_is_a_digit() {
        let byte: u8 = kani::any();
        kani::assume(byte.is_ascii());
        let bytes = [byte];
        let text = std::str::from_utf8(&bytes).unwrap();
        let kept = php_compare(text, "0").is_ge() && php_compare(text, "9").is_le();
        assert_eq!(kept, byte.is_ascii_digit());
    }
}
