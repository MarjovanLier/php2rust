//! PHP patterns without the `u` flag as patterns of `regex::bytes` in `(?-u)` mode, from an
//! allow-list of the syntax both engines read alike (P2R-260), or of `fancy-regex` in its
//! ASCII bytes mode when they hold look-around (P2R-550); one look-around form with `u`,
//! rewritten for `preg_match` (P2R-320); lists of patterns (P2R-560); and private wrappers
//! of `preg_replace`, converted at each call (P2R-570).

use mago_syntax::cst::*;
use regex_syntax::hir::{Class, Hir, HirKind};

use super::Converter;
use super::helpers::Helper;
use super::lists::unparenthesized;
use super::members::{MemberForm, ModifierKind};
use super::parameters::{DefaultValue, ParameterForm};
use crate::printer::{BinOp, RExpr};
use crate::types::RustType;

impl Converter<'_> {
    /// The value of a pattern or replacement argument: a string literal, or a constant of a
    /// class or enum of the file whose value is a string literal (P2R-260, P2R-261).
    pub(super) fn literal_text(&mut self, node: &Expression<'_>) -> Option<String> {
        match unparenthesized(node) {
            Expression::Literal(Literal::String(string)) => self.string_literal(string),
            Expression::Access(Access::ClassConstant(access)) => self.constant_text(access),
            _ => None,
        }
    }

    /// The pattern argument `node` converted, or `None` with a problem recorded (P2R-260).
    /// `as_bool` is true for `preg_match`, the one function that also takes the form of
    /// P2R-320, and `around` for `preg_replace`, the one that takes look-around (P2R-550).
    fn pattern_argument(
        &mut self,
        node: &Expression<'_>,
        as_bool: bool,
        around: bool,
    ) -> Option<Pattern> {
        let Some(text) = self.literal_text(node) else {
            self.refuse_expression(
                node,
                "a pattern converts only as a string literal or a constant of the file whose value is one (P2R-260)",
            );
            return None;
        };
        let converted = as_bool.then(|| lookaround(text.as_bytes())).flatten();
        match converted.unwrap_or_else(|| rust_pattern(text.as_bytes(), around)) {
            Ok(pattern) => Some(pattern),
            Err(message) => {
                self.refuse(node, message);
                None
            }
        }
    }

    /// `preg_replace(P, R, S) ?? 'd'` as `php_preg_replace(r"..", "R", s)`. The default is
    /// dropped: PHP gives null only on a PCRE limit error (P2R-261).
    pub(super) fn preg_replace(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        default: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (3, 3),
            "preg_replace() converts with three arguments only (P2R-261)",
        )?;
        let replaced = self.replaced(arguments[0], arguments[1], arguments[2]);
        if !self.dropped_default(default, ("preg_replace", "P2R-261")) {
            return None;
        }
        replaced
    }

    /// `preg_split(P, S)`, `preg_split(P, S, -1, PREG_SPLIT_DELIM_CAPTURE)` or
    /// `preg_split(P, S, flags: PREG_SPLIT_DELIM_CAPTURE)` with a `u` pattern, as
    /// `php_preg_split(r"..", s, captures)` (P2R-580).
    pub(super) fn preg_split(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let captured = |value: &Expression<'_>| {
            matches!(
                unparenthesized(value),
                Expression::ConstantAccess(constant)
                    if constant.name.value().strip_prefix(b"\\").unwrap_or(constant.name.value())
                        == b"PREG_SPLIT_DELIM_CAPTURE"
            )
        };
        let no_limit = |value: &Expression<'_>| match unparenthesized(value) {
            Expression::UnaryPrefix(unary) => {
                matches!(unary.operator, UnaryPrefixOperator::Negation(_))
                    && matches!(
                        unparenthesized(unary.operand),
                        Expression::Literal(Literal::Integer(LiteralInteger {
                            value: Some(1),
                            ..
                        }))
                    )
            }
            _ => false,
        };
        let arguments = call.argument_list.arguments.as_slice();
        let positional = |argument: &Argument<'_>| {
            matches!(argument, Argument::Positional(_)) && !argument.is_unpacked()
        };
        let captures = match arguments {
            [pattern, subject] if positional(pattern) && positional(subject) => Some(false),
            [pattern, subject, limit, flags]
                if [pattern, subject, limit, flags].into_iter().all(positional)
                    && no_limit(limit.value())
                    && captured(flags.value()) =>
            {
                Some(true)
            }
            [pattern, subject, Argument::Named(flags)]
                if positional(pattern)
                    && positional(subject)
                    && flags.name.value == b"flags"
                    && captured(flags.value) =>
            {
                Some(true)
            }
            _ => None,
        };
        let Some(captures) = captures else {
            self.refuse_expression(
                node,
                "preg_split() converts as preg_split(P, S), preg_split(P, S, -1, PREG_SPLIT_DELIM_CAPTURE) or preg_split(P, S, flags: PREG_SPLIT_DELIM_CAPTURE) only (P2R-580)",
            );
            return None;
        };
        let pattern = match self.literal_text(arguments[0].value()) {
            Some(text) => unicode_pattern(text.as_bytes()),
            None => Err(
                "a pattern converts only as a string literal or a constant of the file whose value is one (P2R-260)"
                    .to_owned(),
            ),
        };
        let pattern = match pattern {
            Ok(pattern) if pattern.empty => {
                self.refuse(
                    arguments[0].value(),
                    "a pattern that can match the empty string is not supported in preg_split(), because PCRE then splits where fancy-regex does not (P2R-580)",
                );
                None
            }
            Ok(pattern) => Some(pattern),
            Err(message) => {
                self.refuse(arguments[0].value(), message);
                None
            }
        };
        let subject = self.typed_argument(
            arguments[1].value(),
            &RustType::String,
            "preg_split() converts on a string subject only (P2R-580)",
        );
        let (pattern, subject) = (pattern?, subject?);
        let subject = self.borrowed(subject, &RustType::String);
        let arguments = vec![raw(&pattern.text), subject, RExpr::Bool(captures)];
        Some((
            self.helper_call(Helper::PhpPregSplit, arguments),
            RustType::Vec(Box::new(RustType::String)),
        ))
    }

    /// A call of a private wrapper of `preg_replace` as the `preg_replace` it makes with the
    /// call's arguments (P2R-570).
    pub(super) fn wrapper_call(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = &call.argument_list.arguments;
        if arguments.len() != 3
            || arguments
                .iter()
                .any(|argument| matches!(argument, Argument::Named(_)) || argument.is_unpacked())
        {
            self.refuse_expression(
                node,
                "a call of a private wrapper of preg_replace() converts with three positional arguments (P2R-570)",
            );
            return None;
        }
        self.replaced(
            arguments[0].value(),
            arguments[1].value(),
            arguments[2].value(),
        )
    }

    /// True for a private static method whose whole body is
    /// `return preg_replace($p, $r, $s) ?? $s;` (or a string default) of its own three
    /// parameters, in that order (P2R-570).
    pub(super) fn preg_wrapper(&self, method: &Method<'_>) -> bool {
        let form = MemberForm::of_method(method, self.analysed(method).resolved);
        let parameters: Vec<&FunctionLikeParameter<'_>> =
            method.parameter_list.parameters.iter().collect();
        let [pattern, replacement, subject] = parameters.as_slice() else {
            return false;
        };
        let plain = |parameter: &FunctionLikeParameter<'_>, subject: bool| {
            let form = ParameterForm::of(parameter);
            let typed = match &parameter.hint {
                Some(Hint::String(_)) => true,
                Some(Hint::Array(_)) => !subject,
                Some(Hint::Union(union)) => {
                    !subject
                        && matches!(
                            (union.left, union.right),
                            (Hint::Array(_), Hint::String(_)) | (Hint::String(_), Hint::Array(_))
                        )
                }
                _ => false,
            };
            typed
                && form.modifiers.is_empty()
                && !form.promoted
                && form.ampersand.is_none()
                && form.ellipsis.is_none()
                && form.default == DefaultValue::None
                && form.attribute_groups.is_empty()
        };
        let MethodBody::Concrete(block) = &method.body else {
            return false;
        };
        let [
            Statement::Return(Return {
                value: Some(value), ..
            }),
        ] = block.statements.as_slice()
        else {
            return false;
        };
        let Expression::Binary(Binary {
            lhs,
            operator: BinaryOperator::NullCoalesce(_),
            rhs,
        }) = unparenthesized(value)
        else {
            return false;
        };
        let Expression::Call(Call::Function(call)) = unparenthesized(lhs) else {
            return false;
        };
        let is = |expression: &Expression<'_>, parameter: &FunctionLikeParameter<'_>| {
            matches!(
                unparenthesized(expression),
                Expression::Variable(Variable::Direct(variable))
                    if variable.name == parameter.variable.name
            )
        };
        let arguments = &call.argument_list.arguments;
        form.first(&[ModifierKind::Private]).is_some()
            && form.first(&[ModifierKind::Static]).is_some()
            && !form.by_reference
            && matches!(
                method.return_type_hint.as_ref().map(|r| &r.hint),
                Some(Hint::String(_))
            )
            && plain(pattern, false)
            && plain(replacement, false)
            && plain(subject, true)
            && self.calls_built_in(call, b"preg_replace")
            && arguments.len() == 3
            && arguments.iter().all(|argument| {
                matches!(argument, Argument::Positional(_)) && !argument.is_unpacked()
            })
            && is(arguments[0].value(), pattern)
            && is(arguments[1].value(), replacement)
            && is(arguments[2].value(), subject)
            && (is(rhs, subject)
                || matches!(
                    unparenthesized(rhs),
                    Expression::Literal(Literal::String(_))
                ))
    }

    /// `preg_replace(P, R, S)` with its default dropped (P2R-261, P2R-550, P2R-560).
    fn replaced(
        &mut self,
        patterns: &Expression<'_>,
        replacements: &Expression<'_>,
        subject: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let pairs = self.pattern_pairs(patterns, replacements);
        let subject = self.typed_argument(
            subject,
            &RustType::String,
            "preg_replace() converts on a string subject only (P2R-261)",
        );
        let (pairs, subject) = (pairs?, subject?);
        // Each pattern runs on the result of the one before (P2R-560).
        let mut replaced = self.borrowed(subject, &RustType::String);
        for (index, (pattern, replacement)) in pairs.into_iter().enumerate() {
            if index > 0 {
                replaced = RExpr::Ref(Box::new(replaced));
            }
            let helper = if pattern.around {
                Helper::PhpPregReplaceAround
            } else {
                Helper::PhpPregReplace
            };
            let arguments = vec![raw(&pattern.text), RExpr::Str(replacement), replaced];
            replaced = self.helper_call(helper, arguments);
        }
        Some((replaced, RustType::String))
    }

    /// The patterns and replacements of a `preg_replace`, one pair for a pattern and a
    /// replacement (P2R-261), or one per element of two list literals of the same length
    /// (P2R-560), or `None` with the problems recorded.
    fn pattern_pairs(
        &mut self,
        patterns: &Expression<'_>,
        replacements: &Expression<'_>,
    ) -> Option<Vec<(Pattern, String)>> {
        let (patterns, replacements) = match (
            unparenthesized(patterns),
            unparenthesized(replacements),
        ) {
            (Expression::Array(left), Expression::Array(right)) => {
                match (values(left), values(right)) {
                    (Some(left), Some(right)) if !left.is_empty() && left.len() == right.len() => {
                        (left, right)
                    }
                    _ => {
                        self.refuse(
                            patterns,
                            "lists of patterns and replacements convert only as two list literals of the same length, one or more, without keys (P2R-560)",
                        );
                        return None;
                    }
                }
            }
            (Expression::Array(_), _) | (_, Expression::Array(_)) => {
                self.refuse(
                    patterns,
                    "a list of patterns converts only with a list of replacements, and a list of replacements only with a list of patterns (P2R-560)",
                );
                return None;
            }
            _ => (vec![patterns], vec![replacements]),
        };
        // Every pair converts first, so problems in each are reported.
        let pairs: Vec<Option<(Pattern, String)>> = patterns
            .into_iter()
            .zip(replacements)
            .map(|(pattern, replacement)| self.pattern_pair(pattern, replacement))
            .collect();
        pairs.into_iter().collect()
    }

    /// One pattern and its replacement of a `preg_replace` (P2R-261, P2R-550).
    fn pattern_pair(
        &mut self,
        node: &Expression<'_>,
        replacement: &Expression<'_>,
    ) -> Option<(Pattern, String)> {
        let pattern = self.pattern_argument(node, false, true);
        let text = match self.literal_text(replacement) {
            Some(text) if !text.contains(['$', '\\']) => Some(text),
            found => {
                let message = if found.is_some() {
                    "a replacement with $ or \\ is not supported, because PHP reads them as group references (P2R-261)"
                } else {
                    "a replacement converts only as a string literal or a constant of the file whose value is one (P2R-261)"
                };
                self.refuse_expression(replacement, message);
                None
            }
        };
        let (pattern, text) = (pattern?, text?);
        if pattern.empty {
            self.refuse(
                node,
                "a pattern that can match the empty string is not supported in preg_replace(), because PCRE also matches empty right after a match where regex does not (P2R-261)",
            );
            return None;
        }
        Some((pattern, text))
    }

    /// True when the default of `??` after the call of `name` is a string literal, which the
    /// conversion drops; otherwise false with the problem recorded (`id`). A default that
    /// is not a literal could hold the only read of a variable.
    fn dropped_default(&mut self, default: &Expression<'_>, (name, id): (&str, &str)) -> bool {
        if matches!(
            unparenthesized(default),
            Expression::Literal(Literal::String(_))
        ) {
            return true;
        }
        self.refuse_expression(
            default,
            format!(
                "the default of ?? after {name}() must be a string literal, which the conversion drops ({id})"
            ),
        );
        false
    }

    /// `preg_replace_callback(P, fn, S) ?? 'd'` as
    /// `php_preg_replace_callback(r"..", |matches: &IndexMap<String, String>| .., s)`, with
    /// the default dropped as for `preg_replace` (P2R-302).
    pub(super) fn preg_replace_callback(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        default: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (3, 3),
            "preg_replace_callback() converts with three arguments only (P2R-302)",
        )?;
        let pattern = self.pattern_argument(arguments[0], false, false);
        let matches = RustType::Map(Box::new(RustType::String), Box::new(RustType::String));
        let callback = match unparenthesized(arguments[1]) {
            Expression::ArrowFunction(arrow)
                if matches!(
                    arrow.return_type_hint.as_ref().map(|r| &r.hint),
                    Some(Hint::String(_))
                ) =>
            {
                self.arrow_closure(arrow, &matches, true)
            }
            other => {
                self.refuse_expression(
                    other,
                    "the callback of preg_replace_callback() converts only as an arrow function that declares the return type string (P2R-302)",
                );
                None
            }
        };
        let subject = self.typed_argument(
            arguments[2],
            &RustType::String,
            "preg_replace_callback() converts on a string subject only (P2R-302)",
        );
        if !self.dropped_default(default, ("preg_replace_callback", "P2R-302")) {
            return None;
        }
        let (pattern, (callback, _), subject) = (pattern?, callback?, subject?);
        if pattern.empty {
            self.refuse(
                arguments[0],
                "a pattern that can match the empty string is not supported in preg_replace_callback(), because PCRE also matches empty right after a match where regex does not (P2R-302)",
            );
            return None;
        }
        if pattern.wide {
            self.refuse(
                arguments[0],
                "a pattern that can match a byte above 7F is not supported in preg_replace_callback(), because a group could hold part of a character, which a Rust String cannot (P2R-302)",
            );
            return None;
        }
        let subject = self.borrowed(subject, &RustType::String);
        Some((
            self.helper_call(
                Helper::PhpPregReplaceCallback,
                vec![raw(&pattern.text), callback, subject],
            ),
            RustType::String,
        ))
    }

    /// `preg_match(P, S)` read as a bool, as `php_preg_match(r"..", s)` (P2R-262).
    pub(super) fn preg_match(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<RExpr> {
        let arguments = self.built_in_arguments(
            call,
            node,
            (2, 2),
            "preg_match() converts with two arguments only (P2R-262)",
        )?;
        let pattern = self.pattern_argument(arguments[0], true, false);
        let subject = self.typed_argument(
            arguments[1],
            &RustType::String,
            "preg_match() converts on a string subject only (P2R-262)",
        );
        let (pattern, subject) = (pattern?, subject?);
        let subject = self.borrowed(subject, &RustType::String);
        Some(self.helper_call(Helper::PhpPregMatch, vec![raw(&pattern.text), subject]))
    }

    /// `preg_match(..) === 1`, `!== 0`, `=== 0` and `!== 1`, with the number on either side,
    /// or `None` when the comparison is not one of these (P2R-262).
    pub(super) fn preg_match_comparison(
        &mut self,
        binary: &Binary<'_>,
        op: BinOp,
    ) -> Option<Option<(RExpr, RustType)>> {
        let (call, call_node, number) = match (
            self.preg_match_call(binary.lhs),
            self.preg_match_call(binary.rhs),
        ) {
            (Some(call), None) => (call, binary.lhs, binary.rhs),
            (None, Some(call)) => (call, binary.rhs, binary.lhs),
            _ => return None,
        };
        let one = match unparenthesized(number) {
            Expression::Literal(Literal::Integer(LiteralInteger { value: Some(0), .. })) => false,
            Expression::Literal(Literal::Integer(LiteralInteger { value: Some(1), .. })) => true,
            _ => return None,
        };
        let matched = self.preg_match(call, call_node);
        Some(matched.map(|matched| {
            let expr = if (op == BinOp::Eq) == one {
                matched
            } else {
                RExpr::Not(Box::new(matched))
            };
            (expr, RustType::Bool)
        }))
    }

    /// The `preg_match()` call that `expression` is, when it is one (P2R-262).
    pub(super) fn preg_match_call<'e, 'a>(
        &self,
        expression: &'e Expression<'a>,
    ) -> Option<&'e FunctionCall<'a>> {
        match unparenthesized(expression) {
            Expression::Call(Call::Function(call)) if self.calls_built_in(call, b"preg_match") => {
                Some(call)
            }
            _ => None,
        }
    }
}

/// The elements of a list literal without keys, `&` or `...` (P2R-560).
fn values<'e, 'a>(array: &'e Array<'a>) -> Option<Vec<&'e Expression<'a>>> {
    array
        .elements
        .iter()
        .map(|element| match element {
            ArrayElement::Value(element) => Some(element.value),
            _ => None,
        })
        .collect()
}

/// The Rust pattern as a raw string literal, with as many `#` as its quotes need.
fn raw(text: &str) -> RExpr {
    let mut hashes = String::new();
    while text.contains(&format!("\"{hashes}")) {
        hashes.push('#');
    }
    RExpr::Path(format!("r{hashes}\"{text}\"{hashes}"))
}

/// The problem of a class that the `u` flag reads with Unicode's tables (P2R-580).
const UNICODE_CLASS: &str = r"a pattern with the u flag converts without \d, \w, \s, \b, their capitals and the POSIX classes, which u reads with Unicode's tables (P2R-580)";

/// The POSIX classes PCRE and `regex` both read alike inside a class (P2R-260).
const POSIX: [&str; 14] = [
    "alnum", "alpha", "ascii", "blank", "cntrl", "digit", "graph", "lower", "print", "punct",
    "space", "upper", "word", "xdigit",
];

/// A converted pattern: the Rust pattern text, whether it can match the empty string,
/// whether it can match a byte above `7F`, and whether it holds look-around, so that it runs
/// on `fancy-regex` (P2R-550).
pub(super) struct Pattern {
    pub(super) text: String,
    pub(super) empty: bool,
    pub(super) wide: bool,
    pub(super) around: bool,
}

/// A look-around group of a translated body: where it starts and ends in the Rust text,
/// with its parentheses, and whether it looks behind (P2R-550).
struct Around {
    start: usize,
    end: usize,
    behind: bool,
}

/// What the last part of the body was, for the quantifier rules (P2R-260).
#[derive(Clone, Copy, PartialEq)]
enum Last {
    /// The start of the body or of a group, or an alternation.
    Open,
    /// A literal, `.`, an escape class or a class.
    Atom,
    /// A group, which takes `*`, `+` and `?` but no count.
    Group,
    /// `^`, `$`, `\b`, `\B`, `\A` or `\z`.
    Assertion,
    /// A quantifier, which a `?` may make lazy.
    Quantifier,
    /// A lazy quantifier.
    Lazy,
}

/// The Rust pattern of the PHP pattern `php`, or the problem that stops it (P2R-260). With
/// `around`, it may hold look-around groups, and then runs on `fancy-regex` (P2R-550).
pub(super) fn rust_pattern(php: &[u8], around: bool) -> Result<Pattern, String> {
    printable(php)?;
    let (body, flags) = split(php)?;
    if !flags.iter().all(|flag| b"ims".contains(flag)) {
        return Err(problem("the flags i, m and s only"));
    }
    let mut prefix = String::new();
    for (flag, text) in [(b'i', "(?i)"), (b'm', "(?m)"), (b's', "(?s)")] {
        if flags.contains(&flag) {
            prefix.push_str(text);
        }
    }
    let (body, arounds) = translate(body, flags.contains(&b'm'), around, false)?;
    checked(&body, &arounds, &prefix, false)
}

/// The Rust pattern of a `preg_split` pattern with the `u` flag and no other, or the problem
/// that stops it (P2R-580).
pub(super) fn unicode_pattern(php: &[u8]) -> Result<Pattern, String> {
    printable(php)?;
    let (body, flags) = split(php)?;
    if flags.is_empty() || !flags.iter().all(|&flag| flag == b'u') {
        return Err(
            "preg_split() converts a pattern with the flag u and no other flag (P2R-580)"
                .to_owned(),
        );
    }
    let (body, arounds) = translate(body, false, true, true)?;
    checked(&body, &arounds, "", true)
}

/// The checks of a translated `body` after its flags `prefix`: it compiles, it repeats no
/// part that can match empty, and each look-behind has one length; then the pattern for
/// `regex` in `(?-u)` mode, or for `fancy-regex` when it holds look-around or reads
/// `unicode` text (P2R-260, P2R-550, P2R-580).
fn checked(body: &str, arounds: &[Around], prefix: &str, unicode: bool) -> Result<Pattern, String> {
    // The `regex` checks read each look-around as the empty group it matches.
    let mut plain = body.to_owned();
    for group in arounds.iter().rev() {
        plain.replace_range(group.start..group.end, "(?:)");
    }
    let mode = if unicode { "" } else { "(?-u)" };
    let checked = format!("{mode}{prefix}{plain}");
    let compiles = if unicode {
        regex::Regex::new(&checked).is_ok()
    } else {
        regex::bytes::Regex::new(&checked).is_ok()
    };
    if !compiles {
        return Err("this pattern does not compile in Rust's regex crate (P2R-260)".to_owned());
    }
    let parse = |text: &str| {
        regex_syntax::ParserBuilder::new()
            .utf8(unicode)
            .build()
            .parse(text)
            .map_err(|_| "this pattern does not compile in Rust's regex crate (P2R-260)".to_owned())
    };
    let hir = parse(&checked)?;
    if empty_repeat(&hir) {
        return Err(
            "a repeat other than ? of a part that can match the empty string is not supported, because PCRE ends the loop where regex goes on (P2R-260)"
                .to_owned(),
        );
    }
    for group in arounds.iter().filter(|group| group.behind) {
        // The body after `(?<=` or `(?<!` and before `)`.
        let inner = parse(&format!(
            "{mode}{prefix}{}",
            &body[group.start + 4..group.end - 1]
        ))?;
        if fixed_length(&inner).is_none() {
            return Err(
                "a look-behind converts only when its body matches one fixed length, in characters with u and in bytes without (P2R-550)"
                    .to_owned(),
            );
        }
    }
    let empty = hir.properties().minimum_len() == Some(0);
    let text = if unicode {
        if fancy_regex::Regex::new(body).is_err() {
            return Err("this pattern does not compile in fancy-regex (P2R-580)".to_owned());
        }
        body.to_owned()
    } else if arounds.is_empty() {
        checked
    } else {
        // `fancy-regex` refuses `(?-u)`; its ASCII bytes mode reads the subject as PCRE
        // without `u` does (ADR 0017).
        let text = format!("{prefix}{body}");
        if fancy_regex::RegexBuilder::new(&text)
            .bytes_mode(fancy_regex::BytesMode::Ascii)
            .build()
            .is_err()
        {
            return Err("this pattern does not compile in fancy-regex (P2R-550)".to_owned());
        }
        text
    };
    Ok(Pattern {
        text,
        empty,
        wide: wide(&hir),
        around: !arounds.is_empty(),
    })
}

/// The Rust pattern of `#(?<!\p{L})word(?! )#u`, or the problem of another pattern with the
/// `u` flag, or `None` for a pattern without `u` or without delimiters (P2R-320). Read as a
/// bool, each look-around tests one character next to the word, or the start or the end, so
/// a consuming alternative equals it.
fn lookaround(php: &[u8]) -> Option<Result<Pattern, String>> {
    let (body, flags) = split(php).ok()?;
    if !flags.contains(&b'u') {
        return None;
    }
    if let Err(message) = printable(php) {
        return Some(Err(message));
    }
    let word = body
        .strip_prefix(br"(?<!\p{L})")
        .and_then(|rest| rest.strip_suffix(b"(?! )"))
        .filter(|word| !word.is_empty() && word.iter().all(u8::is_ascii_alphanumeric));
    Some(match word {
        // PHP reads `uu` as `u`, as it reads every repeated flag once.
        Some(word) if flags.iter().all(|&flag| flag == b'u') => Ok(Pattern {
            text: format!(
                r"(?:^|\P{{L}}){}(?:[^ ]|$)",
                String::from_utf8_lossy(word)
            ),
            empty: false,
            wide: true,
            around: false,
        }),
        _ => Err(
            r"a pattern with the u flag converts only in preg_match() read as a bool, as (?<!\p{L}) then ASCII letters and digits then (?! ), with no other flag (P2R-320)"
                .to_owned(),
        ),
    })
}

/// The problem of a pattern with a byte outside printable ASCII or of more than 4096 bytes,
/// which every form must pass before its delimiters are read (P2R-260, P2R-320).
fn printable(php: &[u8]) -> Result<(), String> {
    if !php.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
        return Err(problem("only printable ASCII bytes"));
    }
    // A two-letter class of 4 bytes compiles to 33 in PCRE, which rejects a pattern over
    // 64 KiB: 1990 copies of `[ab]` fail in PHP.
    if php.len() > 4096 {
        return Err(problem(
            "4096 bytes at most, because PCRE rejects a pattern whose compiled form passes 64 KiB",
        ));
    }
    Ok(())
}

/// The one number of characters, or of bytes without `u`, that `hir` always matches, as
/// PCRE counts a look-behind; `None` when it can match two lengths (P2R-550, P2R-580).
fn fixed_length(hir: &Hir) -> Option<usize> {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Some(0),
        HirKind::Literal(literal) => Some(
            std::str::from_utf8(&literal.0).map_or(literal.0.len(), |text| text.chars().count()),
        ),
        HirKind::Class(_) => Some(1),
        HirKind::Capture(capture) => fixed_length(&capture.sub),
        HirKind::Repetition(repetition) if Some(repetition.min) == repetition.max => {
            Some(fixed_length(&repetition.sub)? * usize::try_from(repetition.min).ok()?)
        }
        HirKind::Repetition(_) => None,
        HirKind::Concat(parts) => parts.iter().map(fixed_length).sum(),
        HirKind::Alternation(parts) => {
            let lengths: Option<Vec<usize>> = parts.iter().map(fixed_length).collect();
            let lengths = lengths?;
            lengths
                .iter()
                .all(|length| *length == lengths[0])
                .then(|| lengths[0])
        }
    }
}

/// True when the pattern can match a byte above `7F`, which may be one byte of a character
/// of more than one (P2R-302).
fn wide(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Class(Class::Bytes(class)) => class.ranges().iter().any(|r| r.end() > 0x7F),
        HirKind::Class(Class::Unicode(class)) => class.ranges().iter().any(|r| r.end() > '\x7F'),
        HirKind::Literal(literal) => literal.0.iter().any(|&byte| byte > 0x7F),
        kind => kind.subs().iter().any(wide),
    }
}

/// The problem of a pattern outside the allow-list, naming what it may hold.
fn problem(what: &str) -> String {
    format!("a pattern converts with {what} (P2R-260)")
}

/// The body and the flags of `php`, between and after its delimiters, which nest when they
/// are brackets, as PHP counts them.
fn split(php: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let Some(&open) = php.first() else {
        return Err(problem("a delimiter"));
    };
    if open.is_ascii_alphanumeric() || open == b'\\' || open == b' ' {
        return Err(problem(
            "a delimiter other than a letter, a digit, a backslash or a space",
        ));
    }
    let close = match open {
        b'(' => b')',
        b'{' => b'}',
        b'[' => b']',
        b'<' => b'>',
        other => other,
    };
    let mut depth = 1;
    let mut at = 1;
    while at < php.len() {
        match php[at] {
            b'\\' => at += 1,
            byte if byte == close => {
                depth -= 1;
                if depth == 0 {
                    return Ok((&php[1..at], &php[at + 1..]));
                }
            }
            byte if byte == open => depth += 1,
            _ => {}
        }
        at += 1;
    }
    Err(problem("a closing delimiter"))
}

/// The Rust body of the PCRE `body`, checked against the allow-list, with its look-around
/// groups, which only `around` allows (P2R-550). With `unicode`, for a pattern with `u`,
/// `\p{L}` and `\P{L}` convert, and the classes that `u` reads with Unicode's tables stop
/// (P2R-580).
fn translate(
    body: &[u8],
    multiline: bool,
    around: bool,
    unicode: bool,
) -> Result<(String, Vec<Around>), String> {
    let mut out = String::new();
    let mut last = Last::Open;
    let mut at = 0;
    // One entry per open group: the start and direction of a look-around, or `None`.
    let mut groups: Vec<Option<(usize, bool)>> = Vec::new();
    let mut arounds = Vec::new();
    while at < body.len() {
        let byte = body[at];
        match byte {
            b'\\' if unicode => {
                let rest = &body[at..];
                if let Some(letter) = [&br"\p{L}"[..], br"\P{L}"]
                    .into_iter()
                    .find(|letter| rest.starts_with(letter))
                {
                    out.push_str(std::str::from_utf8(letter).unwrap_or_default());
                    last = Last::Atom;
                    at += letter.len();
                    continue;
                }
                if rest.get(1).is_some_and(|next| b"dDwWsSbB".contains(next)) {
                    return Err(UNICODE_CLASS.to_owned());
                }
                let (text, kind, used) = escape(rest, false)?;
                out.push_str(&text);
                last = kind;
                at += used;
                continue;
            }
            b'\\' => {
                let (text, kind, used) = escape(&body[at..], false)?;
                out.push_str(&text);
                last = kind;
                at += used;
                continue;
            }
            b'[' => {
                let start = out.len();
                let used = class(&body[at..], &mut out)?;
                // An escaped backslash before one of these letters stops too, which is safe.
                if unicode
                    && ["[:", r"\d", r"\D", r"\w", r"\W", r"\s", r"\S"]
                        .iter()
                        .any(|class| out[start..].contains(class))
                {
                    return Err(UNICODE_CLASS.to_owned());
                }
                last = Last::Atom;
                at += used;
                continue;
            }
            b'(' => {
                let rest = &body[at..];
                let look = [&b"(?="[..], b"(?!", b"(?<=", b"(?<!"]
                    .into_iter()
                    .find(|open| rest.starts_with(open));
                if let Some(open) = look.filter(|_| around) {
                    if groups.iter().any(Option::is_some) {
                        return Err(
                            "a look-around inside a look-around is not supported (P2R-550)"
                                .to_owned(),
                        );
                    }
                    groups.push(Some((out.len(), open.len() == 4)));
                    out.push_str(std::str::from_utf8(open).unwrap_or_default());
                    at += open.len();
                } else if body.get(at + 1) == Some(&b'?') {
                    if body.get(at + 2) != Some(&b':') {
                        return Err(problem("groups ( ) and (?: ) only"));
                    }
                    groups.push(None);
                    out.push_str("(?:");
                    at += 3;
                } else {
                    groups.push(None);
                    out.push('(');
                    at += 1;
                }
                last = Last::Open;
                continue;
            }
            // An unbalanced `)` fails the compile check after this.
            b')' => match groups.pop().flatten() {
                Some((start, behind)) => {
                    arounds.push(Around {
                        start,
                        end: out.len() + 1,
                        behind,
                    });
                    last = Last::Assertion;
                }
                None => last = Last::Group,
            },
            b'|' => last = Last::Open,
            b'*' | b'+' | b'?' => {
                last = match (last, byte) {
                    (Last::Atom | Last::Group, _) => Last::Quantifier,
                    (Last::Quantifier, b'?') => Last::Lazy,
                    (Last::Quantifier, b'+') => {
                        return Err(problem("no possessive quantifier"));
                    }
                    _ => {
                        return Err(problem(
                            "a quantifier only after a literal, ., a class or a group",
                        ));
                    }
                };
            }
            b'{' => {
                let used = braces(&body[at..])?;
                // PCRE copies the group once per count and rejects the pattern past its
                // size limit, which depends on the group's compiled size.
                if last == Last::Group {
                    return Err(problem(
                        "a count {n}, {n,} or {n,m} after a literal, ., an escape class or a class only, not after a group",
                    ));
                }
                if last != Last::Atom {
                    return Err(problem(
                        "a quantifier only after a literal, ., a class or a group",
                    ));
                }
                out.push_str(std::str::from_utf8(&body[at..at + used]).unwrap_or_default());
                last = Last::Quantifier;
                at += used;
                continue;
            }
            b'^' if multiline => {
                return Err(
                    "^ with the m flag is not supported, because PCRE's multiline ^ does not match after a newline that ends the subject (P2R-260)"
                        .to_owned(),
                );
            }
            b'$' if !multiline => {
                return Err(
                    "$ without the m flag is not supported, because PCRE's $ also matches before a final newline (P2R-260)"
                        .to_owned(),
                );
            }
            b'^' | b'$' => last = Last::Assertion,
            _ => last = Last::Atom,
        }
        out.push(char::from(byte));
        at += 1;
    }
    Ok((out, arounds))
}

/// The Rust text of the escape at the start of `rest`, what it is, and how many bytes it
/// takes. Inside a class an escape is never an assertion.
fn escape(rest: &[u8], in_class: bool) -> Result<(String, Last, usize), String> {
    let Some(&next) = rest.get(1) else {
        return Err(problem("no backslash at its end"));
    };
    let plain = |text: String, used| Ok((text, Last::Atom, used));
    match next {
        b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b't' | b'n' | b'r' | b'f' => {
            plain(format!("\\{}", char::from(next)), 2)
        }
        b'b' | b'B' | b'A' | b'z' if !in_class => {
            if next == b'b' && rest.get(2) == Some(&b'{') {
                return Err(problem("no \\b{"));
            }
            Ok((format!("\\{}", char::from(next)), Last::Assertion, 2))
        }
        b'x' if rest.get(2) == Some(&b'{') => {
            let end = rest
                .iter()
                .position(|&byte| byte == b'}')
                .ok_or_else(|| problem("a closed \\x{..}"))?;
            let digits = std::str::from_utf8(&rest[3..end]).unwrap_or_default();
            match u32::from_str_radix(digits, 16) {
                Ok(value) if value <= 0x7f => plain(format!("\\x{{{digits}}}"), end + 1),
                _ => Err(problem("\\x{..} up to 7F only")),
            }
        }
        b'x' => {
            let digits = rest.get(2..4).unwrap_or_default();
            if digits.len() == 2 && digits.iter().all(u8::is_ascii_hexdigit) {
                plain(
                    format!("\\x{}", std::str::from_utf8(digits).unwrap_or_default()),
                    4,
                )
            } else {
                Err(problem("\\x and two hex digits"))
            }
        }
        // `regex` reads `\<` and `\>` as word boundaries.
        b'<' | b'>' => plain(char::from(next).to_string(), 2),
        punctuation if punctuation.is_ascii_punctuation() => {
            plain(format!("\\{}", char::from(punctuation)), 2)
        }
        _ => Err(problem(
            "escapes of punctuation, \\d \\D \\w \\W \\s \\S \\b \\B \\A \\z \\t \\n \\r \\f and \\x only",
        )),
    }
}

/// Copies the class at the start of `rest` into `out`, checked against the allow-list.
/// Gives how many bytes it takes.
fn class(rest: &[u8], out: &mut String) -> Result<usize, String> {
    if posix_syntax(rest) {
        return Err(problem(
            "no [:name:], [.x.] or [=x=] outside a class, which PCRE rejects",
        ));
    }
    let mut at = 1;
    if rest.get(at) == Some(&b'^') {
        at += 1;
    }
    let start = at;
    let mut text = String::from("[");
    text.push_str(std::str::from_utf8(&rest[1..at]).unwrap_or_default());
    // A `]` first in the class is a literal.
    if rest.get(at) == Some(&b']') {
        text.push_str("\\]");
        at += 1;
    }
    while at < rest.len() {
        let byte = rest[at];
        match byte {
            b']' => {
                text.push(']');
                out.push_str(&text);
                return Ok(at + 1);
            }
            b'\\' => {
                let (escaped, _, used) = escape(&rest[at..], true)?;
                text.push_str(&escaped);
                at += used;
                continue;
            }
            b'[' => {
                let used = posix(&rest[at..])?;
                if rest.get(at + used) == Some(&b'-') && rest.get(at + used + 1) != Some(&b']') {
                    return Err(problem("no range from a POSIX class"));
                }
                if text.ends_with('-') && at > start + 1 {
                    return Err(problem("no range to a POSIX class"));
                }
                text.push_str(std::str::from_utf8(&rest[at..at + used]).unwrap_or_default());
                at += used;
                continue;
            }
            b'&' | b'-' | b'~' if rest.get(at + 1) == Some(&byte) => {
                return Err(problem(
                    "no && -- or ~~ in a class, which regex reads as set operators",
                ));
            }
            _ => text.push(char::from(byte)),
        }
        at += 1;
    }
    Err(problem("a closed class"))
}

/// PCRE's `check_posix_syntax` for the `[` at the start of `rest`: true when a `:`, `.` or
/// `=` follows it and comes back before `]` with no `]` or `[` of the same kind before
/// that. PCRE rejects such a form outside a class.
fn posix_syntax(rest: &[u8]) -> bool {
    let Some(&terminator) = rest
        .get(1)
        .filter(|&&byte| matches!(byte, b':' | b'.' | b'='))
    else {
        return false;
    };
    let mut at = 2;
    while at + 1 < rest.len() {
        match (rest[at], rest[at + 1]) {
            (b'\\', b']' | b'\\') => at += 1,
            (b'[', next) if next == terminator => return false,
            (b']', _) => return false,
            (byte, b']') if byte == terminator => return true,
            _ => {}
        }
        at += 1;
    }
    false
}

/// The length of the POSIX class `[:name:]` or `[:^name:]` at the start of `rest`, when its
/// name is listed (P2R-260).
fn posix(rest: &[u8]) -> Result<usize, String> {
    let inner = rest
        .strip_prefix(b"[:")
        .ok_or_else(|| problem("[ in a class only as a POSIX class"))?;
    let inner = inner.strip_prefix(b"^").unwrap_or(inner);
    let end = inner
        .windows(2)
        .position(|pair| pair == b":]")
        .ok_or_else(|| problem("[ in a class only as a POSIX class"))?;
    let name = std::str::from_utf8(&inner[..end]).unwrap_or_default();
    if !POSIX.contains(&name) {
        return Err(problem("the listed POSIX classes only"));
    }
    Ok(rest.len() - inner.len() + end + 2)
}

/// The length of the quantifier `{n}`, `{n,}` or `{n,m}` at the start of `rest`, with counts
/// up to 65535, as PCRE allows.
fn braces(rest: &[u8]) -> Result<usize, String> {
    let end = rest
        .iter()
        .position(|&byte| byte == b'}')
        .ok_or_else(|| problem("a brace only as a quantifier {n}, {n,} or {n,m}"))?;
    let inner = std::str::from_utf8(&rest[1..end]).unwrap_or_default();
    let (low, high) = inner.split_once(',').unwrap_or((inner, inner));
    let count = |text: &str| text.parse::<u32>().ok().filter(|&count| count <= 65535);
    let valid = count(low).is_some() && (high.is_empty() || count(high).is_some());
    if !valid {
        return Err(problem(
            "a brace only as a quantifier {n}, {n,} or {n,m} with counts up to 65535",
        ));
    }
    Ok(end + 1)
}

/// True when the pattern holds a repeat other than `?` whose part can match the empty
/// string: PCRE ends such a loop when the part matches empty, where `regex` tries the next
/// alternative (P2R-260).
fn empty_repeat(hir: &Hir) -> bool {
    if let HirKind::Repetition(repetition) = hir.kind()
        && repetition.max.is_none_or(|max| max > 1)
        && repetition.sub.properties().minimum_len() == Some(0)
    {
        return true;
    }
    hir.kind().subs().iter().any(empty_repeat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(php: &str) -> Result<String, String> {
        rust_pattern(php.as_bytes(), false).map(|pattern| pattern.text)
    }

    #[test]
    fn the_targets_convert() {
        assert_eq!(text(r"#\D#").as_deref(), Ok(r"(?-u)\D"));
        assert_eq!(text("# {2,}#").as_deref(), Ok("(?-u) {2,}"));
        assert_eq!(text(r"<a\>b>i").as_deref(), Ok("(?-u)(?i)a>b"));
        assert_eq!(text("{a{2}}").as_deref(), Ok("(?-u)a{2}"));
        // Flags come once each, in one order; PCRE reads `[:]` and `[^:ab:]` as plain
        // classes; a group takes `+`.
        assert_eq!(text("/a/sii").as_deref(), Ok("(?-u)(?i)(?s)a"));
        assert_eq!(text("/[:]/").as_deref(), Ok("(?-u)[:]"));
        assert_eq!(text("/[^:ab:]/").as_deref(), Ok("(?-u)[^:ab:]"));
        assert_eq!(text("/(?:ab)+/").as_deref(), Ok("(?-u)(?:ab)+"));
    }

    #[test]
    fn forms_outside_the_list_stop() {
        for php in [
            r"/\v/",
            r"/\x{e9}/",
            r"/a\b{end}/",
            "/[a[b]c]/",
            "/[a&&b]/",
            "/[+--]/",
            "/^a/m",
            "/x(?:a?|b)*/",
            "/a**/",
            "/^*a/",
            "/[[:foo:]]/",
            "/[:alpha:]/",
            "/a$/",
            "<a<>",
            "/a/u",
            "/(?=a)/",
            r"/\1/",
            "/a{70000}/",
            "/[[:alpha:]-z]/",
            "/[.a.]/",
            "/[=a=]/",
            "/(?:a){65535}/",
            "/(a){2,}/",
        ] {
            assert!(text(php).is_err(), "{php} converted");
        }
        assert!(text(&format!("/{}/", "[ab]".repeat(1990))).is_err());
        assert!(text(&format!("/{}/", "[ab]".repeat(1000))).is_ok());
    }

    #[test]
    fn the_u_lookaround_form_converts_alone() {
        let text = |php: &str| lookaround(php.as_bytes()).map(|found| found.map(|p| p.text));
        assert_eq!(
            text(r"#(?<!\p{L})mc(?! )#u"),
            Some(Ok(r"(?:^|\P{L})mc(?:[^ ]|$)".to_owned()))
        );
        assert_eq!(
            text(r"/(?<!\p{L})Mac2(?! )/u"),
            Some(Ok(r"(?:^|\P{L})Mac2(?:[^ ]|$)".to_owned()))
        );
        assert_eq!(
            text(r"#(?<!\p{L})mc(?! )#uu"),
            Some(Ok(r"(?:^|\P{L})mc(?:[^ ]|$)".to_owned()))
        );
        assert_eq!(text("/mc/"), None);
        // P2R-320 keeps the printable and 4096-byte stops of P2R-260.
        assert!(matches!(text("\t(?<!\\p{L})mc(?! )\tu"), Some(Err(_))));
        let long = format!(r"#(?<!\p{{L}}){}(?! )#u", "a".repeat(5000));
        assert!(matches!(text(&long), Some(Err(_))));
        for php in [
            r"#(?<!\p{L})mc(?! )#ui",
            r"#(?<!\p{L})mc#u",
            r"#mc(?! )#u",
            r"#(?<!\p{L})(?! )#u",
            r"#(?<!\p{L})m-c(?! )#u",
            r"#(?<! )mc(?! )#u",
            r"#(?<!\p{L})mc(?!\p{L})#u",
            r"#a(?<!\p{L})mc(?! )#u",
            "/mc/u",
        ] {
            assert!(matches!(text(php), Some(Err(_))), "{php} converted");
        }
    }

    #[test]
    fn a_pattern_that_can_match_empty_says_so() {
        assert!(rust_pattern(b"#a*#", false).is_ok_and(|pattern| pattern.empty));
        assert!(rust_pattern(br"#\D#", false).is_ok_and(|pattern| !pattern.empty));
        // A look-around matches empty (P2R-550).
        assert!(rust_pattern(b"#(?=a)#", true).is_ok_and(|pattern| pattern.empty));
        assert!(rust_pattern(b"#b(?=a)#", true).is_ok_and(|pattern| !pattern.empty));
    }

    #[test]
    fn look_around_runs_on_fancy_regex_without_u() {
        let around = |php: &str| rust_pattern(php.as_bytes(), true);
        for (php, rust) in [
            (r"#\bV(?=(?:an|on)\b)#", r"\bV(?=(?:an|on)\b)"),
            (r"#\bD(?=(?:e[nrs]?|u)\b)#i", r"(?i)\bD(?=(?:e[nrs]?|u)\b)"),
            ("#(?<=ab|cd)x(?!y)#", "(?<=ab|cd)x(?!y)"),
            ("#(?<![a-z])x#", "(?<![a-z])x"),
        ] {
            let pattern = around(php).unwrap_or_else(|message| panic!("{php}: {message}"));
            assert_eq!(pattern.text, rust);
            assert!(pattern.around);
        }
        // Without look-around the pattern stays on regex.
        assert!(around(r"#\D#").is_ok_and(|pattern| !pattern.around && pattern.text == r"(?-u)\D"));
        for php in [
            "#(?=a(?=b))x#",
            "#(?<=a|bc)x#",
            "#(?<=a+)x#",
            "#(?=a)*x#",
            "#(?<x>a)#",
            r"#(?=\p{L})x#",
        ] {
            assert!(around(php).is_err(), "{php} converted");
        }
        // Outside preg_replace a look-around stops as before (P2R-260).
        assert!(rust_pattern(b"#a(?=b)#", false).is_err());
    }

    #[test]
    fn a_u_pattern_of_preg_split_runs_on_fancy_regex_in_unicode_mode() {
        for (php, rust) in [
            (
                r"#(?<!\p{L})((?:[Mm]a?c)+)(?! )([a-z]?)#u",
                r"(?<!\p{L})((?:[Mm]a?c)+)(?! )([a-z]?)",
            ),
            (r"/[,;]\P{L}?/u", r"[,;]\P{L}?"),
            ("/(a)|(b)/uu", "(a)|(b)"),
            // `\p{L}` matches one character of up to four bytes, and a look-behind is
            // counted in characters with `u` (P2R-580).
            (r"/(?<=\p{L})-/u", r"(?<=\p{L})-"),
        ] {
            let pattern = unicode_pattern(php.as_bytes()).unwrap_or_else(|m| panic!("{php}: {m}"));
            assert_eq!(pattern.text, rust);
            assert!(!pattern.empty);
        }
        for php in [
            "/a/",
            "/a/ui",
            r"/\w/u",
            r"/\b/u",
            r"/[\d]/u",
            "/[[:alpha:]]/u",
            r"/(?<=\p{L}+)a/u",
            r"/[\p{L}]/u",
            r"/\p{Lu}/u",
        ] {
            assert!(unicode_pattern(php.as_bytes()).is_err(), "{php} converted");
        }
        assert!(unicode_pattern(b"/a*/u").is_ok_and(|pattern| pattern.empty));
    }

    #[test]
    fn a_fixed_length_counts_characters_and_bytes() {
        let length = |text: &str, utf8: bool| {
            let hir = regex_syntax::ParserBuilder::new()
                .utf8(utf8)
                .build()
                .parse(text)
                .expect("parses");
            fixed_length(&hir)
        };
        assert_eq!(length(r"\p{L}", true), Some(1));
        assert_eq!(length("ab|cd", true), Some(2));
        assert_eq!(length("é", true), Some(1));
        assert_eq!(length("(?:ab){3}", true), Some(6));
        assert_eq!(length(r"\bx", true), Some(1));
        assert_eq!(length("a|bc", true), None);
        assert_eq!(length("a+", true), None);
        assert_eq!(length("a?", true), None);
        assert_eq!(length(r"(?-u)\xFF.", false), Some(2));
    }

    /// The seeded pseudo-random stream of the fuzz test, so a failure repeats.
    fn next(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *state >> 33
    }

    /// Fuzzes both readers with 50000 seeded patterns built from the bytes their grammars
    /// read: neither panics, a pattern they accept builds in the engine its helper uses, so
    /// the output's `expect` holds, and `around` says whether the pattern holds look-around
    /// (P2R-260, P2R-550, P2R-580).
    #[test]
    fn seeded_patterns_never_panic_and_always_build_when_they_convert() {
        const PIECES: [&str; 34] = [
            "a", "b", "M", "c", " ", "-", ".", "x", "(", ")", "(?:", "(?=", "(?!", "(?<=", "(?<!",
            "|", "*", "+", "?", "{2}", "{1,3}", "[a-z]", "[^ ]", r"\d", r"\w", r"\s", r"\b",
            r"\p{L}", r"\P{L}", "^", "$", r"\A", r"\z", r"\.",
        ];
        let mut state = 20261130;
        let (mut converted, mut around, mut split) = (0, 0, 0);
        for _ in 0..50000 {
            let mut body = String::new();
            for _ in 0..(next(&mut state) % 8) {
                body.push_str(PIECES[(next(&mut state) % PIECES.len() as u64) as usize]);
            }
            let flags = ["", "i", "m", "s", "u", "ui"][(next(&mut state) % 6) as usize];
            let php = format!("#{body}#{flags}");
            if let Ok(pattern) = rust_pattern(php.as_bytes(), true) {
                converted += 1;
                let lookaround = ["(?=", "(?!", "(?<=", "(?<!"]
                    .iter()
                    .any(|o| body.contains(o));
                assert_eq!(pattern.around, lookaround, "{php}");
                if pattern.around {
                    around += 1;
                    let built = fancy_regex::RegexBuilder::new(&pattern.text)
                        .bytes_mode(fancy_regex::BytesMode::Ascii)
                        .build();
                    assert!(built.is_ok(), "{php} gave {}", pattern.text);
                } else {
                    assert!(regex::bytes::Regex::new(&pattern.text).is_ok(), "{php}");
                }
            }
            if let Ok(pattern) = unicode_pattern(php.as_bytes()) {
                split += 1;
                assert!(fancy_regex::Regex::new(&pattern.text).is_ok(), "{php}");
            }
        }
        // The stream reaches each kind of pattern, so the asserts above ran.
        assert!(
            converted > 500 && around > 100 && split > 100,
            "{converted} {around} {split}"
        );
    }
}
