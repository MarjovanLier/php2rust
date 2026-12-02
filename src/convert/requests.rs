//! The typed reads of an app's request at their call sites (P2R-713), and the form requests
//! whose `rules()` `dispatch` validates (P2R-715).

use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use super::members::{MemberForm, ModifierKind};
use crate::printer::{self, RExpr};
use crate::types::{self, RustType};

const INTEGER: &str =
    "integer() converts only on a key that a rule of a form request validates (P2R-713)";
const OTHER: &str =
    "a request is read only through has(), string()->toString() and boolean() (P2R-713)";
const FORM: &str = "a form request converts only as one public rules() that returns an array of string keys and lists of the rules required, nullable, string, integer, min and max (P2R-715)";
pub(super) const FORM_USE: &str =
    "a form request is used only as the type of a controller's parameter (P2R-715)";

/// The lowercase name of Laravel's form request.
const FORM_REQUEST: &[u8] = b"illuminate\\foundation\\http\\formrequest";

/// The name of the method `call` calls, in lower case, as PHP finds a method.
fn method_name(call: &MethodCall<'_>) -> Option<Vec<u8>> {
    match &call.method {
        ClassLikeMemberSelector::Identifier(name) => Some(name.value.to_ascii_lowercase()),
        _ => None,
    }
}

/// The Rust of a rule of P2R-715, `None` for any other rule.
fn rule(text: &str) -> Option<String> {
    let bound = |digits: &str| {
        (1..=9).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
    };
    Some(match text {
        "required" => "Required".to_owned(),
        "nullable" => "Nullable".to_owned(),
        "string" => "String".to_owned(),
        "integer" => "Integer".to_owned(),
        _ => match text.split_once(':') {
            Some(("min", digits)) if bound(digits) => {
                format!("Min({})", digits.parse::<u64>().ok()?)
            }
            Some(("max", digits)) if bound(digits) => {
                format!("Max({})", digits.parse::<u64>().ok()?)
            }
            _ => return None,
        },
    })
}

/// The text of a string literal of valid UTF-8.
fn site_literal(expression: &Expression<'_>) -> Option<String> {
    match unparenthesized(expression) {
        Expression::Literal(Literal::String(text)) => text
            .value
            .and_then(|value| String::from_utf8(value.to_vec()).ok()),
        _ => None,
    }
}

/// The Rust of a rule of a site's form (P2R-905, P2R-906), `None` for any other rule.
fn site_rule(text: &str) -> Option<String> {
    let path = "crate::php2rust::http::Rule";
    Some(match text.split_once(':') {
        None => match text {
            "required" => format!("{path}::Required"),
            "nullable" => format!("{path}::Nullable"),
            "string" => format!("{path}::String"),
            "email" => format!("{path}::Email({})", super::app::EMAIL_CHECK),
            _ => return None,
        },
        Some(("min", n)) if n.bytes().all(|b| b.is_ascii_digit()) && !n.is_empty() => {
            format!("{path}::Min({})", n.parse::<u64>().ok()?)
        }
        Some(("max", n)) if n.bytes().all(|b| b.is_ascii_digit()) && !n.is_empty() => {
            format!("{path}::Max({})", n.parse::<u64>().ok()?)
        }
        // `str_getcsv` reads the values; one without a quote reads as written.
        Some(("in", values)) if !values.contains('"') => {
            let values: Vec<String> = values.split(',').map(printer::quote).collect();
            format!("{path}::In(&[{}])", values.join(", "))
        }
        _ => return None,
    })
}

/// Each key of a literal array of a site form's rules with its Rust entry
/// `("<key>", &[<rule>, ..])`, `None` outside the form of P2R-905.
fn rule_entries(argument: &Expression<'_>) -> Option<Vec<(String, String)>> {
    let Expression::Array(array) = unparenthesized(argument) else {
        return None;
    };
    array
        .elements
        .iter()
        .map(|element| {
            let ArrayElement::KeyValue(pair) = element else {
                return None;
            };
            let key = site_literal(pair.key).filter(|key| {
                !key.is_empty()
                    && key.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    })
            })?;
            let rules: Vec<String> = match unparenthesized(pair.value) {
                Expression::Array(rules) => rules
                    .elements
                    .iter()
                    .map(|element| match element {
                        ArrayElement::Value(value) => site_literal(value.value),
                        _ => None,
                    })
                    .collect::<Option<_>>()?,
                other => site_literal(other)?.split('|').map(str::to_owned).collect(),
            };
            let rules: Vec<String> = rules
                .iter()
                .map(|text| site_rule(text))
                .collect::<Option<_>>()?;
            let entry = format!("({}, &[{}])", printer::quote(&key), rules.join(", "));
            Some((key, entry))
        })
        .collect()
}

/// True for a key of P2R-715: lower-case letters, digits and `_`, from a letter.
fn plain_key(key: &str) -> bool {
    key.starts_with(|first: char| first.is_ascii_lowercase())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

impl Converter<'_> {
    /// The type of `object` when it is an app's request or form request (P2R-713, P2R-715).
    pub(super) fn request_type(&self, object: &Expression<'_>) -> Option<RustType> {
        let union = self.expression_type(object)?;
        match types::rust_type(union, &self.type_names) {
            Ok(ty @ (RustType::Request | RustType::FormRequest(_))) => Some(ty),
            _ => None,
        }
    }

    /// True when the class extends Laravel's `FormRequest` in an app (P2R-715).
    pub(super) fn is_form_request(&self, declaration: &Class<'_>) -> bool {
        self.app
            && declaration.extends.as_ref().is_some_and(|extends| {
                extends.types.len() == 1
                    && extends
                        .types
                        .iter()
                        .all(|parent| self.identifier_key(parent) == FORM_REQUEST)
            })
    }

    /// The rules of a form request's `rules()`, or none after its first token outside the
    /// form of P2R-715.
    pub(super) fn form_rules(&mut self, declaration: &Class<'_>) -> Vec<(String, Vec<String>)> {
        match self.read_form(declaration) {
            Ok(rules) => rules,
            Err(span) => {
                self.refuse(&span, FORM);
                Vec::new()
            }
        }
    }

    /// The rules of `rules()`, or the span of the first token outside the form.
    fn read_form(&self, declaration: &Class<'_>) -> Result<Vec<(String, Vec<String>)>, Span> {
        if let Some(list) = declaration.attribute_lists.iter().next() {
            return Err(list.span());
        }
        if let Some(modifier) = declaration
            .modifiers
            .iter()
            .find(|modifier| !matches!(modifier, Modifier::Final(_)))
        {
            return Err(modifier.span());
        }
        if let Some(implements) = &declaration.implements {
            return Err(implements.span());
        }
        let members: Vec<&ClassLikeMember<'_>> = declaration.members.iter().collect();
        let [ClassLikeMember::Method(method)] = members.as_slice() else {
            return Err(members
                .get(1)
                .map_or(declaration.name.span, |member| member.span()));
        };
        let form = MemberForm::of_method(method, self.analysed(method).resolved);
        let fits = method.name.value == b"rules"
            && form.attribute_groups.is_empty()
            && form.only(ModifierKind::Public)
            && form.parameters == 0
            && !form.by_reference
            && matches!(
                method.return_type_hint.as_ref().map(|hint| &hint.hint),
                Some(Hint::Array(_))
            );
        if !fits {
            return Err(method.span());
        }
        let MethodBody::Concrete(block) = &method.body else {
            return Err(method.span());
        };
        let [
            Statement::Return(Return {
                value: Some(value), ..
            }),
        ] = block.statements.as_slice()
        else {
            return Err(block.span());
        };
        let Expression::Array(array) = value else {
            return Err(value.span());
        };
        let mut rules: Vec<(String, Vec<String>)> = Vec::new();
        for element in array.elements.iter() {
            let ArrayElement::KeyValue(pair) = element else {
                return Err(element.span());
            };
            let key = match unparenthesized(pair.key) {
                Expression::Literal(Literal::String(key)) => key
                    .value
                    .and_then(|value| std::str::from_utf8(value).ok())
                    .filter(|key| plain_key(key)),
                _ => None,
            };
            let Some(key) = key.filter(|key| rules.iter().all(|(other, _)| other != key)) else {
                return Err(pair.key.span());
            };
            let Expression::Array(list) = unparenthesized(pair.value) else {
                return Err(pair.value.span());
            };
            let mut written: Vec<String> = Vec::new();
            for item in list.elements.iter() {
                let found = match item {
                    ArrayElement::Value(value) => match unparenthesized(value.value) {
                        Expression::Literal(Literal::String(text)) => text
                            .value
                            .and_then(|value| std::str::from_utf8(value).ok())
                            .and_then(rule),
                        _ => None,
                    },
                    _ => None,
                };
                match found {
                    Some(found) if !written.contains(&found) => written.push(found),
                    _ => return Err(item.span()),
                }
            }
            if written.is_empty() {
                return Err(pair.value.span());
            }
            rules.push((key.to_owned(), written));
        }
        Ok(rules)
    }

    /// The text of a form request's class: a unit struct with the `RULES` that `dispatch`
    /// validates (P2R-715).
    pub(super) fn form_item(&self, index: usize) -> Vec<String> {
        let class = &self.classes[index];
        let rules = class.form.as_deref().unwrap_or_default();
        let entries: Vec<String> = rules
            .iter()
            .map(|(key, written)| {
                let written: Vec<String> = written
                    .iter()
                    .map(|rule| format!("crate::php2rust::http::Rule::{rule}"))
                    .collect();
                format!(
                    "        ({}, &[{}]),",
                    printer::quote(key),
                    written.join(", ")
                )
            })
            .collect();
        let name = &class.rust_name;
        vec![
            "/// A form request, whose rules `dispatch` validates before the controller runs"
                .to_owned(),
            "/// (P2R-715).".to_owned(),
            format!("pub struct {name};"),
            String::new(),
            format!("impl {name} {{"),
            "    pub const RULES: &[(&str, &[crate::php2rust::http::Rule])] = &[".to_owned(),
            entries.join("\n"),
            "    ];".to_owned(),
            "}".to_owned(),
        ]
    }

    /// True when the form request of the Rust name `form` validates `key` with `integer`.
    fn validates_integer(&self, form: &str, key: &str) -> bool {
        self.class_named(form)
            .and_then(|index| self.classes[index].form.as_ref())
            .is_some_and(|rules| {
                rules
                    .iter()
                    .any(|(other, written)| other == key && written.iter().any(|r| r == "Integer"))
            })
    }

    /// `None` when `call` is not a call on an app's request; otherwise its typed read, or
    /// `Some(None)` after a stop.
    pub(super) fn request_call(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        // A site's middleware reads the request's host, path, query and headers (P2R-740).
        if let Some(converted) = self.site_request_call(call, node) {
            return Some(converted);
        }
        // `$r->string(<key>)->toString()`, the one read through `Stringable`.
        if let Expression::Call(Call::Method(inner)) = unparenthesized(call.object)
            && method_name(inner).as_deref() == Some(b"string")
            && self.request_type(inner.object).is_some()
        {
            if method_name(call).as_deref() != Some(b"tostring")
                || !call.argument_list.arguments.is_empty()
            {
                self.refuse_expression(node, OTHER);
                return Some(None);
            }
            return Some(self.read(inner, node, "string"));
        }
        let ty = self.request_type(call.object)?;
        Some(match method_name(call).as_deref() {
            Some(b"has") => self.read(call, node, "has"),
            // P2R-904.
            Some(b"filled") => self.read(call, node, "filled"),
            // The client's address through the trusted proxies (P2R-912).
            Some(b"ip") if self.site => {
                if !call.argument_list.arguments.is_empty() {
                    self.refuse_expression(node, OTHER);
                    return Some(None);
                }
                let (request, _) = self.expression(call.object)?;
                let request = printer::expr(&request, false);
                Some((
                    RExpr::Raw(format!("{request}.ip.clone()")),
                    Some(RustType::Option(Box::new(RustType::String))),
                ))
            }
            // P2R-905.
            Some(b"validate") if self.site => self.site_validate(call, node),
            Some(b"boolean") => self.read(call, node, "boolean"),
            // An `integer` rule refuses each value whose `(int)` differs by version (P2R-708).
            Some(b"integer") => {
                let key = match call.argument_list.arguments.iter().next() {
                    Some(Argument::Positional(key)) => match unparenthesized(key.value) {
                        Expression::Literal(Literal::String(key)) => {
                            key.value.and_then(|value| std::str::from_utf8(value).ok())
                        }
                        _ => None,
                    },
                    _ => None,
                };
                match (&ty, key) {
                    (RustType::FormRequest(form), Some(key))
                        if self.validates_integer(form, key) =>
                    {
                        self.read(call, node, "integer")
                    }
                    _ => {
                        self.refuse_expression(node, INTEGER);
                        None
                    }
                }
            }
            _ => {
                self.refuse_expression(node, OTHER);
                None
            }
        })
    }

    /// `\BladeViews\validator_fails($request->only('<key>', ..), ['<key>' => [<rules>], ..])`,
    /// which the lowering writes for `Validator::make(..)->fails()`: whether a key fails its
    /// rules, each rule's key among the keys of `only` (P2R-908).
    pub(super) fn validator_fails(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        const MAKE: &str = "Validator::make() in a site converts only of $request->only('<key>', ..) and a literal array of rules of validate() for those keys, read only by ->fails() (P2R-908)";
        let parts = (|| {
            let [Argument::Positional(data), Argument::Positional(rules)] =
                call.argument_list.arguments.as_slice()
            else {
                return None;
            };
            let Expression::Call(Call::Method(only)) = unparenthesized(data.value) else {
                return None;
            };
            let ClassLikeMemberSelector::Identifier(name) = &only.method else {
                return None;
            };
            if !name.value.eq_ignore_ascii_case(b"only") {
                return None;
            }
            let keys: Vec<String> = only
                .argument_list
                .arguments
                .iter()
                .map(|argument| match argument {
                    Argument::Positional(key) if key.ellipsis.is_none() => site_literal(key.value),
                    _ => None,
                })
                .collect::<Option<_>>()?;
            let entries = rule_entries(rules.value)?;
            entries
                .iter()
                .all(|(key, _)| keys.contains(key))
                .then_some((only.object, entries))
        })();
        let Some((request, entries)) = parts else {
            self.refuse_expression(node, MAKE);
            return None;
        };
        if self.request_type(request) != Some(RustType::Request) {
            self.refuse_expression(node, MAKE);
            return None;
        }
        let (request, _) = self.expression(request)?;
        let entries: Vec<String> = entries.into_iter().map(|(_, entry)| entry).collect();
        Some((
            RExpr::Raw(format!(
                "!crate::php2rust::http::failures({}, &[{}]).is_empty()",
                printer::expr(&request, false),
                entries.join(", ")
            )),
            RustType::Bool,
        ))
    }

    /// `$request->validate(['<key>' => [<rules>], ..])` in a site: Laravel's validator, whose
    /// failure ends the method with its `ValidationException`, which the server answers
    /// with a redirect back (P2R-905).
    fn site_validate(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, Option<RustType>)> {
        const FORM: &str = "validate() in a site converts only of one literal array of '<key>' => [<rules>], each key of lower-case letters, digits, _ and -, and each rule required, nullable, string, email, min:<n>, max:<n> or in:<a>,.. (P2R-905, P2R-906)";
        let entries = match call.argument_list.arguments.as_slice() {
            [Argument::Positional(argument)] if argument.ellipsis.is_none() => {
                rule_entries(argument.value)
            }
            _ => None,
        };
        let Some(entries) = entries else {
            self.refuse_expression(node, FORM);
            return None;
        };
        let entries: Vec<String> = entries.into_iter().map(|(_, entry)| entry).collect();
        let (request, _) = self.expression(call.object)?;
        let request = printer::expr(&request, false);
        self.uses_exceptions = true;
        self.laravel_exceptions = true;
        let checked = RExpr::Raw(format!(
            "crate::php2rust::web::validate_back({request}, &[{}]).map_err(|(class, message)| crate::PhpException::new(class, &message, 0))",
            entries.join(", ")
        ));
        let checked = self.raised(node, checked, true)?;
        Some((checked, None))
    }

    /// `<request>.<read>(<key>)` for a call with one string argument; `string` answers 500
    /// for an array through the panic of P2R-712.
    fn read(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
        read: &str,
    ) -> Option<(RExpr, Option<RustType>)> {
        let arguments: Vec<&Argument<'_>> = call.argument_list.arguments.iter().collect();
        let [Argument::Positional(key)] = arguments.as_slice() else {
            self.refuse_expression(node, OTHER);
            return None;
        };
        if key.ellipsis.is_some() {
            self.refuse_expression(node, OTHER);
            return None;
        }
        let (request, _) = self.expression(call.object)?;
        let (key_expr, ty) = self.expression(key.value)?;
        if ty != RustType::String {
            self.refuse_expression(node, OTHER);
            return None;
        }
        let key_expr = printer::expr(&self.borrowed(key_expr, &ty), false);
        let request = printer::expr(&request, false);
        Some(match read {
            "string" => (
                RExpr::Raw(format!(
                    "{request}.string({key_expr}).expect(\"Laravel answers 500 for an array read as a string (P2R-708)\")"
                )),
                Some(RustType::String),
            ),
            // The rule refused each value whose `(int)` differs by version (P2R-715).
            "integer" => (
                RExpr::Raw(format!(
                    "{request}.integer({key_expr}, false).expect(\"a value that the integer rule validated (P2R-715)\")"
                )),
                Some(RustType::I64),
            ),
            _ => (
                RExpr::Raw(format!("{request}.{read}({key_expr})")),
                Some(RustType::Bool),
            ),
        })
    }
}
