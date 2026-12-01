//! Strings: `.`, interpolation, `strlen` and the string functions of section 17, and the
//! owned and borrowed forms Rust needs (P2R-20, P2R-24, P2R-26, P2R-45, P2R-48, P2R-161
//! to P2R-164).
//!
//! A joined string becomes one `format!` whose literal text has its braces doubled and
//! whose values are positional `{}` arguments (P2R-45). A string literal and a string
//! parameter are a `&str` in Rust (P2R-24); every other string value is an owned
//! `String`. `owned` and `borrowed` convert a value to the form a place needs.

use mago_php_version::PHPVersion;
use mago_span::Span;
use mago_syntax::cst::*;

use super::helpers::Helper;
use super::{Converter, expressions, lists, nulls, unions};
use crate::printer::{self, RExpr};
use crate::types::{self, RustType};

/// A part of a joined string.
enum Piece {
    Text(String),
    /// A value printed with `{}`, with its type.
    Value(RExpr, RustType),
}

/// A search or replacement of `str_replace()` (P2R-185, P2R-310).
enum Replaced {
    /// A string, lent.
    Text(RExpr),
    /// An array: its slice of `&str`, and the flag that the value is a string after all,
    /// which only a union decides at run time.
    Array { slice: RExpr, text: RExpr },
}

impl Replaced {
    /// The slice and the flag that `php_str_replace` takes.
    fn parts(self) -> (RExpr, RExpr) {
        match self {
            Replaced::Text(text) => (
                RExpr::Raw(format!("&[{}]", printer::expr(&text, false))),
                RExpr::Bool(true),
            ),
            Replaced::Array { slice, text } => (slice, text),
        }
    }
}

impl Converter<'_> {
    /// A chain of `.`, which becomes one joined string (P2R-45).
    pub(super) fn concatenation(&mut self, binary: &Binary<'_>) -> Option<(RExpr, RustType)> {
        let mut pieces = Vec::new();
        let left = self.concatenated(binary.lhs, &mut pieces);
        let right = self.concatenated(binary.rhs, &mut pieces);
        (left && right).then(|| (joined(pieces), RustType::String))
    }

    /// A value as one joined string: an interpolated string, or the right side of `.=`
    /// (P2R-45).
    pub(super) fn joined_string(&mut self, value: &Expression<'_>) -> Option<(RExpr, RustType)> {
        let mut pieces = Vec::new();
        self.concatenated(value, &mut pieces)
            .then(|| (joined(pieces), RustType::String))
    }

    /// `strlen()`: the length in bytes as `i64`, which Rust's `len` gives (P2R-48).
    pub(super) fn strlen(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (1, 1),
            "strlen takes one positional argument (P2R-48)",
        )?;
        // Mago may type the argument as a string where it knows more: a value that may be
        // null (P2R-104), or a union value it narrows (P2R-232).
        let expr = self.typed_argument(
            arguments[0],
            &RustType::String,
            "strlen converts on a string only (P2R-48)",
        )?;
        Some((RExpr::Len(Box::new(expr)), RustType::I64))
    }

    /// `ctype_digit($s)` on a string: true when it is not empty and every byte is an ASCII
    /// digit (P2R-161). PHP reads an int argument as a character code.
    pub(super) fn ctype_digit(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (1, 1),
            "ctype_digit() takes one positional argument (P2R-161)",
        )?;
        let text = self.typed_argument(
            arguments[0],
            &RustType::String,
            "ctype_digit() is supported only on a string (P2R-161)",
        )?;
        let text = self.borrowed(text, &RustType::String);
        Some((
            self.helper_call(Helper::CtypeDigit, vec![text]),
            RustType::Bool,
        ))
    }

    /// `str_starts_with`, `str_ends_with` and `str_contains` on two strings, as the `str`
    /// method `method`: both compare bytes, and an empty needle gives true (P2R-162).
    pub(super) fn string_search(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        method: &str,
    ) -> Option<(RExpr, RustType)> {
        let name = format!("str_{method}");
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 2),
            &format!("{name}() takes two positional arguments (P2R-162)"),
        )?;
        let message = format!("{name}() is supported only on strings (P2R-162)");
        // Both convert first, so problems in both are reported.
        let haystack = self.typed_argument(arguments[0], &RustType::String, &message);
        let needle = self.typed_argument(arguments[1], &RustType::String, &message);
        let (haystack, needle) = (haystack?, needle?);
        let needle = self.borrowed(needle, &RustType::String);
        Some((
            RExpr::MethodCall(Box::new(haystack), method.to_owned(), vec![needle]),
            RustType::Bool,
        ))
    }

    /// `strtr($s, C)` with a string map constant `C`, as `php_strtr(s, Name::C)` (P2R-282).
    pub(super) fn strtr(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 2),
            "strtr() converts with two arguments only (P2R-282)",
        )?;
        let text = self.typed_argument(
            arguments[0],
            &RustType::String,
            "strtr() converts on a string only (P2R-282)",
        );
        let (pairs, refused) = match super::lists::unparenthesized(arguments[1]) {
            Expression::Access(Access::ClassConstant(access)) => {
                (self.pairs_constant(access), self.refused_constant(access))
            }
            Expression::Array(array) => {
                let pairs = self.strtr_pairs(array);
                let text = self.borrowed(text?, &RustType::String);
                return Some((
                    self.helper_call(Helper::PhpStrtr, vec![text, pairs?]),
                    RustType::String,
                ));
            }
            _ => (None, false),
        };
        // A refused constant is the problem reported for its reads (P2R-03).
        if refused {
            return None;
        }
        let Some(pairs) = pairs else {
            self.refuse_expression(
                arguments[1],
                "strtr() converts only with a string map constant as its second argument (P2R-282)",
            );
            return None;
        };
        let text = self.borrowed(text?, &RustType::String);
        Some((
            self.helper_call(Helper::PhpStrtr, vec![text, RExpr::Path(pairs)]),
            RustType::String,
        ))
    }

    /// The pairs of an array literal for `strtr()`, as `&[(k, v), ..]` of lent strings, or
    /// `None` with a problem recorded (P2R-311).
    fn strtr_pairs(&mut self, array: &Array<'_>) -> Option<RExpr> {
        let message = "an array literal in strtr() converts only with a string key and a string value on every element (P2R-311)";
        let mut pairs = Vec::new();
        let mut fine = true;
        for element in array.elements.iter() {
            let ArrayElement::KeyValue(pair) = element else {
                match element {
                    ArrayElement::Value(element) => self.record_refused(element.value),
                    ArrayElement::Variadic(element) => self.record_refused(element.value),
                    _ => {}
                }
                self.refuse(element, message);
                fine = false;
                continue;
            };
            if let Expression::Literal(Literal::String(key)) = lists::unparenthesized(pair.key)
                && key.value == Some(&b""[..])
            {
                self.record_refused(pair.value);
                self.refuse(
                    pair.key,
                    "an empty key in strtr() is not supported, because PHP ignores it with a warning (P2R-311)",
                );
                fine = false;
                continue;
            }
            // Both convert, so problems in each are reported.
            let key = self.typed_argument(pair.key, &RustType::String, message);
            let value = self.typed_argument(pair.value, &RustType::String, message);
            match (key, value) {
                (Some(key), Some(value)) => {
                    let key = self.borrowed(key, &RustType::String);
                    let value = self.borrowed(value, &RustType::String);
                    pairs.push(format!(
                        "({}, {})",
                        printer::expr(&key, false),
                        printer::expr(&value, false)
                    ));
                }
                _ => fine = false,
            }
        }
        fine.then(|| RExpr::Raw(format!("&[{}]", pairs.join(", "))))
    }

    /// `substr($s, $start)` and `substr($s, $start, $length)`, with PHP 8's rules for a
    /// start or length past either end (P2R-164).
    pub(super) fn substr(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 3),
            "substr() takes two or three positional arguments (P2R-164)",
        )?;
        if let Some(&length) = arguments.get(2)
            && nulls::is_null(length)
        {
            self.record_refused(arguments[0]);
            self.record_refused(arguments[1]);
            self.refuse(
                length,
                "substr() with a null length is not supported (P2R-164)",
            );
            return None;
        }
        let message = "substr() is supported only on a string and int offsets (P2R-164)";
        let text = self.typed_argument(arguments[0], &RustType::String, message);
        let start = self.typed_argument(arguments[1], &RustType::I64, message);
        let length = match arguments.get(2) {
            Some(&length) => self
                .typed_argument(length, &RustType::I64, message)
                .map(|length| RExpr::Some(Box::new(length))),
            None => Some(RExpr::None),
        };
        let (text, start, length) = (text?, start?, length?);
        let text = self.borrowed(text, &RustType::String);
        let call = self.helper_call(Helper::PhpSubstr, vec![text, start, length]);
        Some((call, RustType::String))
    }

    /// The name of the section 19 built-in function a call runs, when it runs one, or
    /// `strrev` (P2R-800).
    pub(super) fn string_function_name(&self, call: &FunctionCall<'_>) -> Option<&'static str> {
        const NAMES: [&str; 15] = [
            "htmlspecialchars",
            "trim",
            "ltrim",
            "rtrim",
            "ucfirst",
            "lcfirst",
            "ucwords",
            "strrev",
            "strtolower",
            "strtoupper",
            "str_repeat",
            "str_replace",
            "implode",
            "explode",
            "sprintf",
        ];
        NAMES
            .into_iter()
            .find(|name| self.calls_built_in(call, name.as_bytes()))
    }

    /// A call of a built-in function of section 19 (P2R-182 to P2R-187).
    pub(super) fn string_function(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        match self.string_function_name(call)? {
            "trim" => self.trim(call, node, "trim", (Helper::PhpTrim, Helper::PhpTrimChars)),
            "ltrim" => self.trim(
                call,
                node,
                "ltrim",
                (Helper::PhpLtrim, Helper::PhpLtrimChars),
            ),
            "rtrim" => self.trim(
                call,
                node,
                "rtrim",
                (Helper::PhpRtrim, Helper::PhpRtrimChars),
            ),
            "ucfirst" => self.string_helper(call, node, ("ucfirst", "P2R-183"), Helper::PhpUcfirst),
            "lcfirst" => self.string_helper(call, node, ("lcfirst", "P2R-183"), Helper::PhpLcfirst),
            "ucwords" => self.string_helper(call, node, ("ucwords", "P2R-303"), Helper::PhpUcwords),
            "strrev" => self.string_helper(call, node, ("strrev", "P2R-800"), Helper::PhpStrrev),
            "strtolower" => self.ascii_case(call, node, "strtolower", "to_ascii_lowercase"),
            "strtoupper" => self.ascii_case(call, node, "strtoupper", "to_ascii_uppercase"),
            "str_repeat" => self.str_repeat(call, node),
            "str_replace" => self.str_replace(call, node),
            "implode" => self.implode(call, node),
            "explode" => self.explode(call, node),
            "htmlspecialchars" => self.xml_escaped(call, node),
            _ => self.sprintf(call, node),
        }
    }

    /// `htmlspecialchars($text, ENT_XML1)` with the encoding `UTF-8` or none: `&`, `<` and
    /// `>` as entities, `&` first (P2R-789).
    fn xml_escaped(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        const FORM: &str =
            "htmlspecialchars converts only with ENT_XML1 and the encoding UTF-8 (P2R-789)";
        let flag = |argument: &Argument<'_>| {
            matches!(argument, Argument::Positional(positional)
                if positional.ellipsis.is_none()
                    && matches!(positional.value, Expression::ConstantAccess(access)
                        if access.name.value().strip_prefix(b"\\").unwrap_or(access.name.value()) == b"ENT_XML1"))
        };
        let utf8 = |value: &Expression<'_>| matches!(value, Expression::Literal(Literal::String(text)) if text.value == Some(b"UTF-8".as_slice()));
        let encoding = |argument: &Argument<'_>| match argument {
            Argument::Positional(positional) => {
                positional.ellipsis.is_none() && utf8(positional.value)
            }
            Argument::Named(named) => named.name.value == b"encoding" && utf8(named.value),
        };
        let text = match call.argument_list.arguments.as_slice() {
            [Argument::Positional(text), flags] if text.ellipsis.is_none() && flag(flags) => {
                text.value
            }
            [Argument::Positional(text), flags, third]
                if text.ellipsis.is_none() && flag(flags) && encoding(third) =>
            {
                text.value
            }
            _ => {
                self.refuse_expression(node, FORM);
                return None;
            }
        };
        let text = self.typed_argument(text, &RustType::String, FORM)?;
        let replaced = [("&", "&amp;"), ("<", "&lt;"), (">", "&gt;")]
            .into_iter()
            .fold(text, |text, (from, to)| {
                RExpr::MethodCall(
                    Box::new(text),
                    "replace".to_owned(),
                    vec![RExpr::Str(from.to_owned()), RExpr::Str(to.to_owned())],
                )
            });
        Some((replaced, RustType::String))
    }

    /// A built-in function of one `string` argument that converts to a helper call, of
    /// type `String`: `ucfirst` and `lcfirst` (P2R-183), and `ucwords` (P2R-303), with
    /// `id` the requirement.
    pub(super) fn string_helper(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        (name, id): (&str, &str),
        helper: Helper,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (1, 1),
            &format!("{name}() converts with one string argument only ({id})"),
        )?;
        let message = format!("{name}() is supported only on a string ({id})");
        let text = self.typed_argument(arguments[0], &RustType::String, &message)?;
        let text = self.borrowed(text, &RustType::String);
        Some((self.helper_call(helper, vec![text]), RustType::String))
    }

    /// `trim()`, `ltrim()` and `rtrim()`: `plain` removes PHP's default bytes (P2R-182),
    /// and `chars` the bytes of a character list as PHP's `php_charmask` walks it
    /// (P2R-291).
    fn trim(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        name: &str,
        (plain, chars): (Helper, Helper),
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (1, 2),
            &format!("{name}() converts with one or two string arguments only (P2R-182, P2R-291)"),
        )?;
        // The helper keeps the form feed that PHP 8.6 trims by default. The name alone is
        // refused, so the span leaves out the arguments and their problems still print.
        if arguments.len() == 1 && self.php >= PHPVersion::PHP86 {
            self.refuse(
                call.function,
                format!(
                    "{name}() with one argument also removes a form feed (\\x0C) under PHP 8.6, which 8.3 to 8.5 keep, so give the characters to remove as its second argument (P2R-182)"
                ),
            );
        }
        let message = format!("{name}() is supported only on strings (P2R-182, P2R-291)");
        // Both convert first, so problems in both are reported.
        let converted: Vec<Option<RExpr>> = arguments
            .iter()
            .map(|&argument| self.typed_argument(argument, &RustType::String, &message))
            .collect();
        // A list whose value the tool knows: a literal, or a class constant (P2R-260). Its
        // problem is reported also when an argument fails (P2R-03).
        let known = match arguments.get(1).map(|&value| lists::unparenthesized(value)) {
            Some(Expression::Literal(Literal::String(literal))) => {
                literal.value.map(<[u8]>::to_vec)
            }
            Some(Expression::Access(Access::ClassConstant(access))) => {
                self.constant_text(access).map(String::into_bytes)
            }
            _ => None,
        };
        if let Some(problem) = known.as_deref().and_then(mask_problem) {
            self.refuse(arguments[1], problem);
            return None;
        }
        let converted: Vec<RExpr> = converted.into_iter().collect::<Option<_>>()?;
        let converted = converted
            .into_iter()
            .map(|text| self.borrowed(text, &RustType::String))
            .collect::<Vec<_>>();
        let helper = if converted.len() == 1 {
            plain
        } else {
            // The trim helper builds its mask with php_charmask.
            self.helpers
                .insert((self.current_module, Helper::PhpCharmask));
            chars
        };
        Some((self.helper_call(helper, converted), RustType::String))
    }

    /// `strtolower()` and `strtoupper()` as the `str` method `method`, which changes only
    /// ASCII letters, as PHP 8.2 and later do (P2R-183).
    pub(super) fn ascii_case(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        name: &str,
        method: &str,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (1, 1),
            &format!("{name}() takes one positional argument (P2R-183)"),
        )?;
        let message = format!("{name}() is supported only on a string (P2R-183)");
        let text = self.typed_argument(arguments[0], &RustType::String, &message)?;
        Some((
            RExpr::MethodCall(Box::new(text), method.to_owned(), Vec::new()),
            RustType::String,
        ))
    }

    /// `str_repeat($s, $n)` as `s.repeat(n)`: a literal count stays a plain literal, any
    /// other count is cast; Mago reports a count that may be negative (P2R-184).
    pub(super) fn str_repeat(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 2),
            "str_repeat() takes two positional arguments (P2R-184)",
        )?;
        let message = "str_repeat() is supported only on a string and an int count (P2R-184)";
        let text = self.typed_argument(arguments[0], &RustType::String, message);
        let count = self.typed_argument(arguments[1], &RustType::I64, message);
        let (text, count) = (text?, count?);
        let count = match count {
            RExpr::Int(value) if value >= 0 => RExpr::Int(value),
            // PHP reads `-0` as 0.
            RExpr::Neg(inner) if matches!(*inner, RExpr::Int(0)) => RExpr::Int(0),
            // A length is a `usize` already.
            RExpr::Len(list) => RExpr::Method(list, "len"),
            RExpr::Neg(_) | RExpr::Int(_) => {
                self.refuse(
                    arguments[1],
                    "str_repeat() with a negative count always fails (P2R-184)",
                );
                return None;
            }
            other => RExpr::ToUsize(Box::new(other)),
        };
        Some((
            RExpr::MethodCall(Box::new(text), "repeat".to_owned(), vec![count]),
            RustType::String,
        ))
    }

    /// `str_replace($search, $replace, $subject)`: on three strings as the helper
    /// `php_replace` in PHP's order (P2R-185), and with a list, map, list literal or union
    /// search or replacement as `php_str_replace` (P2R-310).
    pub(super) fn str_replace(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (3, 3),
            "str_replace() converts with three arguments only (P2R-185, P2R-310)",
        )?;
        // All three convert first, so problems in each are reported.
        let search = self.replace_argument(arguments[0]);
        let replace = self.replace_argument(arguments[1]);
        let subject = self.typed_argument(
            arguments[2],
            &RustType::String,
            "str_replace() converts on a string subject only (P2R-185, P2R-310)",
        );
        let (search, replace, subject) = (search?, replace?, subject?);
        let subject = self.borrowed(subject, &RustType::String);
        let arguments = match (search, replace) {
            (Replaced::Text(search), Replaced::Text(replace)) => {
                return Some((
                    self.helper_call(Helper::PhpReplace, vec![search, replace, subject]),
                    RustType::String,
                ));
            }
            (
                Replaced::Text(_),
                Replaced::Array {
                    text: RExpr::Bool(false),
                    ..
                },
            ) => {
                self.refuse(
                    arguments[1],
                    "str_replace() with a string search and an array replacement is not supported, because PHP throws a TypeError (P2R-310)",
                );
                return None;
            }
            (search, replace) => {
                let (searches, search_is_text) = search.parts();
                let (replaces, replace_is_text) = replace.parts();
                vec![searches, search_is_text, replaces, replace_is_text, subject]
            }
        };
        Some((
            self.helper_call(Helper::PhpStrReplace, arguments),
            RustType::String,
        ))
    }

    /// A search or replacement of `str_replace()` converted, or `None` with a problem
    /// recorded (P2R-185, P2R-310).
    fn replace_argument(&mut self, value: &Expression<'_>) -> Option<Replaced> {
        // A list literal without keys lends each element.
        if let Expression::Array(array) = lists::unparenthesized(value)
            && array
                .elements
                .iter()
                .all(|element| matches!(element, ArrayElement::Value(_)))
        {
            let message =
                "a list literal in str_replace() converts only with string elements (P2R-310)";
            let items: Vec<Option<RExpr>> = array
                .elements
                .iter()
                .filter_map(|element| match element {
                    ArrayElement::Value(element) => Some(element.value),
                    _ => None,
                })
                .map(|item| {
                    let item = self.typed_argument(item, &RustType::String, message)?;
                    Some(self.borrowed(item, &RustType::String))
                })
                .collect();
            let items = items.into_iter().collect::<Option<Vec<_>>>()?;
            let items: Vec<String> = items
                .iter()
                .map(|item| printer::expr(item, false))
                .collect();
            return Some(Replaced::Array {
                slice: RExpr::Raw(format!("&[{}]", items.join(", "))),
                text: RExpr::Bool(false),
            });
        }
        let (expr, ty) = self.expression(value)?;
        let lent = |values: RExpr| {
            let lent = RExpr::MethodCall(
                Box::new(values),
                "map".to_owned(),
                vec![RExpr::Path("String::as_str".to_owned())],
            );
            let collected =
                RExpr::MethodCall(Box::new(lent), "collect::<Vec<_>>".to_owned(), Vec::new());
            RExpr::Ref(Box::new(collected))
        };
        let string = RustType::String;
        match &ty {
            RustType::String => Some(Replaced::Text(self.borrowed(expr, &ty))),
            RustType::Vec(element) if **element == string => Some(Replaced::Array {
                slice: lent(RExpr::MethodCall(
                    Box::new(expr),
                    "iter".to_owned(),
                    Vec::new(),
                )),
                text: RExpr::Bool(false),
            }),
            RustType::Map(_, element) if **element == string => Some(Replaced::Array {
                slice: lent(RExpr::MethodCall(
                    Box::new(expr),
                    "values".to_owned(),
                    Vec::new(),
                )),
                text: RExpr::Bool(false),
            }),
            RustType::Union(name) => self.replace_union(value, expr, name),
            _ => {
                self.refuse(
                    value,
                    "str_replace() converts only on strings, lists and maps of strings, and unions of a string and one of them (P2R-310)",
                );
                None
            }
        }
    }

    /// A union search or replacement of `str_replace()`, whose members must be a string
    /// and one list or map of strings, as a `match` for the slice and `matches!` for the
    /// flag. Both read the value, so it must have no effect (P2R-186, P2R-310).
    fn replace_union(
        &mut self,
        value: &Expression<'_>,
        expr: RExpr,
        name: &str,
    ) -> Option<Replaced> {
        let string = RustType::String;
        let many = match self.type_names.union(name).as_deref() {
            Some([first, second]) if *first == string || *second == string => {
                match if *first == string { second } else { first } {
                    RustType::Vec(element) if **element == string => {
                        Some("List(list) => list.iter()")
                    }
                    RustType::Map(_, element) if **element == string => {
                        Some("Map(map) => map.values()")
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let Some(many) = many else {
            self.refuse(
                value,
                "a union in str_replace() converts only with a string and one list or map of strings as its members (P2R-310)",
            );
            return None;
        };
        if !no_effect(&expr) {
            self.refuse(
                value,
                "a union in str_replace() must be a variable, a parameter or a chain of property reads on one of them or on $this, because the conversion reads it twice (P2R-310)",
            );
            return None;
        }
        let scrutinee = printer::expr(&RExpr::Ref(Box::new(expr)), false);
        let slice = format!(
            "&match {scrutinee} {{ {name}::String(text) => vec![text.as_str()], {name}::{many}.map(String::as_str).collect() }}"
        );
        Some(Replaced::Array {
            slice: RExpr::Raw(slice),
            text: RExpr::Raw(format!("matches!({scrutinee}, {name}::String(_))")),
        })
    }

    /// `implode($glue, $list)` on a string and a list of strings, as `list.join(glue)`.
    /// Rust runs the list first, so the glue must have no effect (P2R-186).
    pub(super) fn implode(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 2),
            "implode() converts with a glue and a list only (P2R-186)",
        )?;
        let list_type = RustType::Vec(Box::new(RustType::String));
        let glue = self.typed_argument(
            arguments[0],
            &RustType::String,
            "implode() needs a string glue (P2R-186)",
        );
        let list = self.typed_argument(
            arguments[1],
            &list_type,
            "implode() is supported only on a list of strings (P2R-186)",
        );
        let (glue, list) = (glue?, list?);
        if !no_effect(&glue) {
            self.refuse(
                arguments[0],
                "implode() needs a literal, constant, variable, parameter, or chain of property reads on one of them as its glue, because Rust runs the list first (P2R-186)",
            );
            return None;
        }
        let glue = self.borrowed(glue, &RustType::String);
        Some((
            RExpr::MethodCall(Box::new(list), "join".to_owned(), vec![glue]),
            RustType::String,
        ))
    }

    /// `explode($separator, $s)` on two strings, as the helper `php_explode`, which gives a
    /// list of strings (P2R-186).
    pub(super) fn explode(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 2),
            "explode() converts with a separator and a string only (P2R-186)",
        )?;
        let message = "explode() is supported only on two strings (P2R-186)";
        let separator = self.typed_argument(arguments[0], &RustType::String, message);
        let text = self.typed_argument(arguments[1], &RustType::String, message);
        let (separator, text) = (separator?, text?);
        // PHP throws a ValueError on an empty separator; Mago does not report it.
        if matches!(&separator, RExpr::Str(literal) if literal.is_empty()) {
            self.refuse(
                arguments[0],
                "explode() with an empty separator always fails (P2R-186)",
            );
            return None;
        }
        let lent = vec![
            self.borrowed(separator, &RustType::String),
            self.borrowed(text, &RustType::String),
        ];
        let list = RustType::Vec(Box::new(RustType::String));
        Some((self.helper_call(Helper::PhpExplode, lent), list))
    }

    /// `sprintf()` with a literal format of text, `%s`, `%d` and `%%`, as `format!` with
    /// one value for each `%s` and `%d` (P2R-187).
    pub(super) fn sprintf(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (1, usize::MAX),
            "sprintf() takes a format and positional arguments (P2R-187)",
        )?;
        let format = match lists::unparenthesized(arguments[0]) {
            Expression::Literal(Literal::String(literal)) => self.string_literal(literal),
            _ => {
                self.record_refused(node);
                self.refuse(
                    arguments[0],
                    "sprintf() converts only with a string literal as its format (P2R-187)",
                );
                return None;
            }
        };
        let format = format?;
        let mut text = String::new();
        let mut wanted: Vec<bool> = Vec::new();
        let mut chars = format.chars();
        while let Some(c) = chars.next() {
            match c {
                '{' => text.push_str("{{"),
                '}' => text.push_str("}}"),
                '%' => match chars.next() {
                    Some('%') => text.push('%'),
                    // `true` for `%d`, which takes an int only.
                    Some(spec @ ('s' | 'd')) => {
                        text.push_str("{}");
                        wanted.push(spec == 'd');
                    }
                    _ => {
                        self.record_refused(node);
                        self.refuse(
                            arguments[0],
                            "sprintf() converts only %s, %d and %% in its format (P2R-187)",
                        );
                        return None;
                    }
                },
                other => text.push(other),
            }
        }
        let values = &arguments[1..];
        if values.len() != wanted.len() {
            self.refuse_expression(
                node,
                "sprintf() needs one argument for each %s and %d (P2R-187)",
            );
            return None;
        }
        let mut converted = Vec::new();
        let mut fine = true;
        for (value, &int_only) in values.iter().zip(&wanted) {
            let Some((expr, ty)) = self.expression(value) else {
                fine = false;
                continue;
            };
            let accepted = ty == RustType::I64 || (!int_only && ty == RustType::String);
            if !accepted {
                let message = if matches!(ty, RustType::Option(_)) {
                    nulls::NULL_BUILT_IN
                } else if int_only {
                    "%d in sprintf() takes an int argument (P2R-187)"
                } else {
                    "%s in sprintf() takes a string or int argument (P2R-187)"
                };
                self.refuse(*value, message);
                fine = false;
                continue;
            }
            converted.push(expr);
        }
        fine.then_some((RExpr::Format(text, converted), RustType::String))
    }

    /// The arguments of a call of a built-in function in position order, when there are
    /// from `min` to `max` of them, or `None` with `message` recorded. An argument named
    /// as the parameter at its position counts as positional (P2R-530); any other named
    /// argument and a spread argument stop the call (P2R-169).
    pub(super) fn built_in_arguments<'arena>(
        &mut self,
        call: &FunctionCall<'arena>,
        node: &Expression<'_>,
        counts: (usize, usize),
        message: &str,
    ) -> Option<Vec<&'arena Expression<'arena>>> {
        let names = self.built_in_parameter_names(call);
        self.read_arguments(&call.argument_list, node, counts, message, &names)
    }

    /// The arguments of a built-in method, as `built_in_arguments` reads them, where every
    /// named argument stops (P2R-169).
    pub(super) fn list_arguments<'arena>(
        &mut self,
        list: &ArgumentList<'arena>,
        node: &Expression<'_>,
        counts: (usize, usize),
        message: &str,
    ) -> Option<Vec<&'arena Expression<'arena>>> {
        self.read_arguments(list, node, counts, message, &[])
    }

    /// The parameter names of the built-in function `call` names, without `$`, as Mago's
    /// stub declares them, which PHP 8.3 to 8.6 share (P2R-530). A variadic parameter has
    /// `None`: a name passed to it does not take its position.
    fn built_in_parameter_names(&self, call: &FunctionCall<'_>) -> Vec<Option<Vec<u8>>> {
        let Expression::Identifier(identifier) = call.function else {
            return Vec::new();
        };
        let key = self.identifier_key(identifier);
        let Some(function) = self.codebase.get_function(super::short_name(&key)) else {
            return Vec::new();
        };
        function
            .parameters
            .iter()
            .map(|parameter| {
                let name = parameter.get_name().0.as_bytes();
                (!parameter.flags.is_variadic())
                    .then(|| name.strip_prefix(b"$").unwrap_or(name).to_vec())
            })
            .collect()
    }

    /// The arguments of `list` in position order, where a named argument converts only
    /// when it has the name of `names` at its position (P2R-530).
    fn read_arguments<'arena>(
        &mut self,
        list: &ArgumentList<'arena>,
        node: &Expression<'_>,
        (min, max): (usize, usize),
        message: &str,
        names: &[Option<Vec<u8>>],
    ) -> Option<Vec<&'arena Expression<'arena>>> {
        let arguments = &list.arguments;
        let mut named = false;
        let mut problem = None;
        for (position, argument) in arguments.iter().enumerate() {
            problem = match argument {
                _ if argument.is_unpacked()
                    || (names.is_empty() && matches!(argument, Argument::Named(_))) =>
                {
                    Some(
                        "a named or spread argument of a built-in function is not supported (P2R-169)",
                    )
                }
                // PHP rejects the file; Mago does not report it.
                Argument::Positional(_) if named => Some(
                    "a positional argument cannot follow a named one, which PHP rejects (P2R-169)",
                ),
                Argument::Positional(_) => None,
                Argument::Named(argument) => {
                    named = true;
                    let at_position = names.get(position).and_then(Option::as_deref);
                    (at_position != Some(argument.name.value)).then_some(
                        "a named argument of a built-in function converts only at the position of its parameter (P2R-530)",
                    )
                }
            };
            if problem.is_some() {
                break;
            }
        }
        let message = match problem {
            Some(problem) => problem,
            None if (min..=max).contains(&arguments.len()) => {
                return Some(arguments.iter().map(Argument::value).collect());
            }
            None => message,
        };
        self.refuse_expression(node, message);
        None
    }

    /// An argument of a built-in function that must have the type `wanted`, converted but
    /// not yet lent. A value that may be null stops (P2R-106).
    pub(super) fn typed_argument(
        &mut self,
        value: &Expression<'_>,
        wanted: &RustType,
        message: &str,
    ) -> Option<RExpr> {
        let (expr, ty) = self.expression(value)?;
        if ty == *wanted {
            return Some(expr);
        }
        let message = if matches!(ty.inner(), RustType::Union(_)) {
            unions::UNION_BUILT_IN
        } else if matches!(ty, RustType::Option(_)) {
            nulls::NULL_BUILT_IN
        } else {
            message
        };
        self.refuse(value, message.to_owned());
        None
    }

    /// A value where Rust needs an owned `String` or `Vec`: an assignment or a return. A
    /// literal and a parameter are copied into one (P2R-26). A variable read moves; the
    /// caller decides whether it needs a copy.
    pub(super) fn owned(&self, expr: RExpr, ty: &RustType) -> RExpr {
        match expr {
            RExpr::Str(_) => RExpr::Call("String::from".into(), vec![expr]),
            RExpr::Var(name) if *ty == RustType::String && self.variables.is_borrowed(&name) => {
                RExpr::Method(Box::new(RExpr::Var(name)), "to_string")
            }
            // A slice cannot move into a `Vec`.
            RExpr::Var(name)
                if matches!(ty, RustType::Vec(_) | RustType::Collection(_))
                    && self.variables.is_borrowed(&name) =>
            {
                RExpr::Method(Box::new(RExpr::Var(name)), "to_vec")
            }
            // `self` and an object or shape parameter are references (P2R-132, P2R-201).
            RExpr::Var(name) if ty.is_struct() && self.variables.is_borrowed(&name) => {
                RExpr::Method(Box::new(RExpr::Var(name)), "clone")
            }
            // Rust cannot move a field out of an object it borrows (P2R-134).
            RExpr::Field(..) if !ty.is_copy() => RExpr::Method(Box::new(expr), "clone"),
            // An `Option<&str>` or `Option<&[T]>` parameter (P2R-101).
            RExpr::Var(name)
                if matches!(ty, RustType::Option(_))
                    && !ty.is_copy()
                    && self.variables.is_borrowed(&name) =>
            {
                RExpr::MapOwned(Box::new(RExpr::Var(name)))
            }
            // Rust cannot move a string or list out of a list or a map.
            RExpr::Index(..) | RExpr::Key(..) if !ty.is_copy() => {
                RExpr::Method(Box::new(expr), "clone")
            }
            // The `&str` that `??` gives with a borrowed default (P2R-105).
            lent if *ty == RustType::String && self.lends(&lent) => {
                RExpr::Method(Box::new(lent), "to_string")
            }
            other => other,
        }
    }

    /// A value where Rust takes a `&str`, a `&[T]` or a `&C`: a call argument or the right
    /// side of `.=`. An owned `Option<String>`, `Option<Vec<T>>` or `Option<C>` lends
    /// `Option<&str>`, `Option<&[T]>` or `Option<&C>` (P2R-101, P2R-132, P2R-204).
    pub(super) fn borrowed(&self, expr: RExpr, ty: &RustType) -> RExpr {
        if matches!(ty, RustType::Option(_)) {
            return match expr {
                _ if ty.is_copy() => expr,
                RExpr::None => expr,
                RExpr::Var(ref name) if self.variables.is_borrowed(name) => expr,
                other => RExpr::Method(Box::new(other), ty.inner().lending()),
            };
        }
        // An object or shape is a reference only as `self`, a parameter or a binding; an
        // object `if` is owned (P2R-205).
        let reference = if ty.is_struct() {
            matches!(&expr, RExpr::Var(name) if self.variables.is_borrowed(name))
        } else {
            self.is_reference(&expr)
        };
        if (matches!(
            ty,
            RustType::String | RustType::Vec(_) | RustType::Collection(_)
        ) || ty.is_struct())
            && !reference
        {
            RExpr::Ref(Box::new(expr))
        } else {
            expr
        }
    }

    /// True when a string or list value is already a `&str` or `&[T]`: a literal, a
    /// parameter, or a value that lends one.
    pub(super) fn is_reference(&self, expr: &RExpr) -> bool {
        match expr {
            RExpr::Str(_) => true,
            RExpr::Var(name) => self.variables.is_borrowed(name),
            other => self.lends(other),
        }
    }

    /// Adds an operand of `.` to `pieces`. Nested chains and interpolated strings join
    /// into the same string. Gives `false` when a problem is recorded.
    fn concatenated(&mut self, operand: &Expression<'_>, pieces: &mut Vec<Piece>) -> bool {
        match operand {
            Expression::Parenthesized(inner) => self.concatenated(inner.expression, pieces),
            Expression::Binary(binary)
                if matches!(binary.operator, BinaryOperator::StringConcat(_)) =>
            {
                let left = self.concatenated(binary.lhs, pieces);
                let right = self.concatenated(binary.rhs, pieces);
                left && right
            }
            Expression::CompositeString(CompositeString::Interpolated(string)) => {
                self.interpolated(string, pieces)
            }
            other => self.joined_value(other, pieces),
        }
    }

    fn interpolated(&mut self, string: &InterpolatedString<'_>, pieces: &mut Vec<Piece>) -> bool {
        let mut converted = true;
        for part in string.parts.iter() {
            converted &= match part {
                part if empty(part) => true,
                StringPart::Literal(literal) => match self.part_text(literal) {
                    Some(text) => {
                        pieces.push(Piece::Text(text));
                        true
                    }
                    None => false,
                },
                StringPart::Expression(value)
                | StringPart::BracedExpression(BracedExpressionStringPart {
                    expression: value,
                    ..
                }) => {
                    if matches!(value, Expression::Variable(Variable::Direct(_))) {
                        self.joined_value(value, pieces)
                    } else {
                        self.record_refused(value);
                        self.refuse(
                            part,
                            "only $name and {$name} can be interpolated into a string (P2R-45)",
                        );
                        false
                    }
                }
            };
        }
        converted
    }

    /// Adds a value joined into a string. PHP prints an int as Rust does, but a float or
    /// a bool differently (P2R-45).
    fn joined_value(&mut self, value: &Expression<'_>, pieces: &mut Vec<Piece>) -> bool {
        // Mago's type decides before the value converts, so the problem is the same
        // whether floats and bools convert or not.
        if let Some(Ok(ty)) = self
            .expression_type(value)
            .map(|union| types::rust_type(union, &self.type_names))
            && !matches!(ty, RustType::I64 | RustType::String)
        {
            let message = if matches!(ty, RustType::Option(_)) {
                nulls::NULL_JOINED
            } else if matches!(ty, RustType::Optional(_)) {
                super::optionals::OPTIONAL_USE
            } else {
                "only string and int values can be joined into a string (P2R-45)"
            };
            self.refuse_expression(value, message);
            return false;
        }
        let Some((expr, ty)) = self.expression(value) else {
            return false;
        };
        // Mago may type the value as a string where it knows more (P2R-104), and a union
        // value keeps its enum where Mago narrows it (P2R-232).
        if matches!(ty, RustType::Option(_)) {
            self.refuse(value, nulls::NULL_JOINED);
            return false;
        }
        if matches!(ty, RustType::Union(_)) {
            self.refuse(
                value,
                "a value of a union type cannot be joined into a string (P2R-232)",
            );
            return false;
        }
        pieces.push(match expr {
            RExpr::Str(text) => Piece::Text(text),
            RExpr::Int(value) => Piece::Text(value.to_string()),
            other => Piece::Value(other, ty),
        });
        true
    }

    /// The decoded text of a literal part of an interpolated string, checked as a string
    /// literal is (P2R-49).
    fn part_text(&mut self, literal: &LiteralStringPart<'_>) -> Option<String> {
        // A part of an interpolated string decodes its escapes as a double-quoted one does.
        match expressions::literal_text(true, literal.raw, literal.value) {
            Ok(text) => Some(text.to_owned()),
            Err(fault) => {
                self.refuse(literal, fault.message());
                None
            }
        }
    }
}

/// The read of a string variable when a value is that read alone (`$s`, `"$s"`), so an
/// assignment of it moves the variable (P2R-26).
pub(super) fn sole_read(value: &Expression<'_>) -> Option<Span> {
    match value {
        Expression::Parenthesized(inner) => sole_read(inner.expression),
        // `(string)` of a string converts to its operand (P2R-222).
        Expression::UnaryPrefix(UnaryPrefix {
            operator: UnaryPrefixOperator::StringCast(..),
            operand,
        }) => sole_read(operand),
        Expression::Variable(Variable::Direct(variable)) => Some(variable.span),
        Expression::CompositeString(CompositeString::Interpolated(string)) => {
            let mut parts = string.parts.iter().filter(|part| !empty(part));
            match (parts.next(), parts.next()) {
                (
                    Some(
                        StringPart::Expression(inner)
                        | StringPart::BracedExpression(BracedExpressionStringPart {
                            expression: inner,
                            ..
                        }),
                    ),
                    None,
                ) => sole_read(inner),
                _ => None,
            }
        }
        _ => None,
    }
}

/// True for a value whose reading has no effect, so it may run after the list where PHP
/// runs it first: a literal, a constant, a variable or parameter, or a property read on
/// one of them (P2R-186).
fn no_effect(expr: &RExpr) -> bool {
    match expr {
        RExpr::Str(_) | RExpr::Path(_) | RExpr::Var(_) => true,
        RExpr::Field(object, _) => no_effect(object),
        _ => false,
    }
}

/// Mago keeps an empty literal part next to an interpolated variable; it adds nothing.
fn empty(part: &StringPart<'_>) -> bool {
    matches!(part, StringPart::Literal(literal) if literal.raw.is_empty())
}

/// One string from its pieces: a literal when no value is joined, a lone string value
/// as it is, and otherwise a `format!` (P2R-45).
fn joined(mut pieces: Vec<Piece>) -> RExpr {
    if let [Piece::Value(_, RustType::String)] = pieces.as_slice()
        && let Some(Piece::Value(lone, _)) = pieces.pop()
    {
        return lone;
    }
    let (mut plain, mut format, mut values) = (String::new(), String::new(), Vec::new());
    for piece in pieces {
        match piece {
            Piece::Text(text) => {
                format.push_str(&text.replace('{', "{{").replace('}', "}}"));
                plain.push_str(&text);
            }
            Piece::Value(value, _) => {
                format.push_str("{}");
                values.push(value);
            }
        }
    }
    if values.is_empty() {
        RExpr::Str(plain)
    } else {
        RExpr::Format(format, values)
    }
}

/// The problem of a literal `trim()` character list, walked as PHP's `php_charmask`
/// walks it: a `..` that starts no range, which PHP warns about, or a byte above `7F`,
/// which can cut a character of more than one byte (P2R-291).
fn mask_problem(input: &[u8]) -> Option<&'static str> {
    let mut at = 0;
    while at < input.len() {
        let first = input[at];
        let last = if at + 3 < input.len()
            && input[at + 1..at + 3] == *b".."
            && input[at + 3] >= first
        {
            at += 4;
            input[at - 1]
        } else if first == b'.' && input.get(at + 1) == Some(&b'.') {
            return Some(
                "a trim() character list with a .. that starts no range is not supported, because PHP warns (P2R-291)",
            );
        } else {
            at += 1;
            first
        };
        if last > 0x7F {
            return Some(
                "a trim() character list with a byte above 7F is not supported, because it can cut a character (P2R-291)",
            );
        }
    }
    None
}
