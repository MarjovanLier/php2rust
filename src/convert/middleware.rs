//! The config values of an app (P2R-716) and the middleware that `bootstrap/app.php` appends
//! (P2R-717).

use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use super::members::{MemberForm, ModifierKind};
use crate::printer::{self, RExpr};
use crate::types::RustType;

pub(super) const CONFIG: &str =
    "config() converts only as (string) config('<file>.<key>') of a key of a config file (P2R-716)";
const MIDDLEWARE: &str =
    "a middleware converts only as handle() that sets headers on the answer of $next (P2R-717)";

/// The name of a direct variable, with its `$`.
fn variable<'a>(expression: &Expression<'a>) -> Option<&'a [u8]> {
    match unparenthesized(expression) {
        Expression::Variable(Variable::Direct(variable)) => Some(variable.name),
        _ => None,
    }
}

/// The positional arguments of a call without `...`, or `None`.
fn positional<'e, 'a>(list: &'e ArgumentList<'a>) -> Option<Vec<&'e Expression<'a>>> {
    list.arguments
        .iter()
        .map(|argument| match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                Some(positional.value)
            }
            _ => None,
        })
        .collect()
}

/// The text of a single-quoted string literal without a backslash.
fn single_quoted<'a>(expression: &Expression<'a>) -> Option<&'a str> {
    match unparenthesized(expression) {
        Expression::Literal(Literal::String(string))
            if string.raw.starts_with(b"'") && !string.raw.contains(&b'\\') =>
        {
            string
                .value
                .and_then(|value| std::str::from_utf8(value).ok())
        }
        _ => None,
    }
}

impl Converter<'_> {
    /// `(string) config('<file>.<key>')` of a key of a config file, as the text the module
    /// `php2rust::config` gives; `None` when `operand` is no call of `config()`, and
    /// `Some(None)` after a stop (P2R-716).
    pub(super) fn config_text(
        &mut self,
        operand: &Expression<'_>,
    ) -> Option<Option<(RExpr, RustType)>> {
        let key = self.config_key(operand)?;
        let Some(key) = key else {
            self.refuse_expression(operand, CONFIG);
            return Some(None);
        };
        let text = format!("crate::php2rust::config::text({})", printer::quote(&key));
        Some(Some((RExpr::Raw(text), RustType::String)))
    }

    /// `None` when `operand` is no call of Laravel's `config()` in an app; else its key when
    /// it is one literal `<file>.<key>` of a config file.
    fn config_key(&self, operand: &Expression<'_>) -> Option<Option<String>> {
        let Expression::Call(Call::Function(call)) = unparenthesized(operand) else {
            return None;
        };
        if !self.app || !self.calls_built_in(call, b"config") {
            return None;
        }
        Some(match positional(&call.argument_list).as_deref() {
            Some([key]) => single_quoted(key)
                .filter(|key| self.config_keys.iter().any(|known| known == key))
                .map(str::to_owned),
            _ => None,
        })
    }

    /// True for a class that `bootstrap/app.php` appends as a middleware (P2R-717).
    pub(super) fn is_middleware(&self, declaration: &Class<'_>) -> bool {
        let key = self.name_key(&declaration.name, declaration.name.value);
        self.middleware
            .iter()
            .any(|class| class.as_bytes() == key.as_slice())
    }

    /// The headers a middleware's `handle()` sets, or none after its first token outside the
    /// form of P2R-717.
    pub(super) fn middleware_headers(&mut self, declaration: &Class<'_>) -> Vec<(String, String)> {
        match self.read_middleware(declaration) {
            Ok(headers) => headers,
            Err(span) => {
                self.refuse(&span, MIDDLEWARE);
                Vec::new()
            }
        }
    }

    /// The headers of `handle()`, each with the Rust of its value, or the span of the first
    /// token outside the form.
    fn read_middleware(&self, declaration: &Class<'_>) -> Result<Vec<(String, String)>, Span> {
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
        if let Some(extends) = &declaration.extends {
            return Err(extends.span());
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
        let named = |hint: Option<&Hint<'_>>, class: &[u8]| matches!(hint, Some(Hint::Identifier(identifier)) if self.identifier_key(identifier) == class);
        let parameters: Vec<&FunctionLikeParameter<'_>> =
            method.parameter_list.parameters.iter().collect();
        let [request, next] = parameters.as_slice() else {
            return Err(method.span());
        };
        let fits = method.name.value == b"handle"
            && form.attribute_groups.is_empty()
            && form.only(ModifierKind::Public)
            && !form.by_reference
            && parameters.iter().all(|parameter| {
                parameter.default_value.is_none()
                    && parameter.ellipsis.is_none()
                    && parameter.ampersand.is_none()
                    && parameter.modifiers.is_empty()
                    && parameter.attribute_lists.is_empty()
            })
            && named(request.hint.as_ref(), b"illuminate\\http\\request")
            && named(next.hint.as_ref(), b"closure")
            && named(
                method.return_type_hint.as_ref().map(|hint| &hint.hint),
                b"symfony\\component\\httpfoundation\\response",
            );
        if !fits {
            return Err(method.span());
        }
        let MethodBody::Concrete(block) = &method.body else {
            return Err(method.span());
        };
        let statements: Vec<&Statement<'_>> = block.statements.iter().collect();
        let Some((first, rest)) = statements.split_first() else {
            return Err(block.span());
        };
        let Some((last, sets)) = rest.split_last() else {
            return Err(block.span());
        };
        // `$response = $next($request);`
        let answer = match first {
            Statement::Expression(statement) => match unparenthesized(statement.expression) {
                Expression::Assignment(assignment)
                    if matches!(assignment.operator, AssignmentOperator::Assign(_)) =>
                {
                    let called = match unparenthesized(assignment.rhs) {
                        Expression::Call(Call::Function(call)) => {
                            variable(call.function) == Some(next.variable.name)
                                && positional(&call.argument_list).is_some_and(|arguments| {
                                    matches!(arguments.as_slice(), [only]
                                        if variable(only) == Some(request.variable.name))
                                })
                        }
                        _ => false,
                    };
                    variable(assignment.lhs).filter(|_| called)
                }
                _ => None,
            },
            _ => None,
        };
        let Some(answer) = answer else {
            return Err(first.span());
        };
        if sets.is_empty() {
            return Err(last.span());
        }
        let mut headers = Vec::new();
        for statement in sets {
            let header = match statement {
                Statement::Expression(statement) => self.header_set(statement.expression, answer),
                _ => None,
            };
            headers.push(header.ok_or_else(|| statement.span())?);
        }
        // `return $response;`
        match last {
            Statement::Return(Return {
                value: Some(value), ..
            }) if variable(value) == Some(answer) => Ok(headers),
            _ => Err(last.span()),
        }
    }

    /// `$<answer>->headers->set('<name>', <value>)`: the name and the Rust of its value.
    fn header_set(&self, expression: &Expression<'_>, answer: &[u8]) -> Option<(String, String)> {
        let Expression::Call(Call::Method(call)) = unparenthesized(expression) else {
            return None;
        };
        let Expression::Access(Access::Property(headers)) = unparenthesized(call.object) else {
            return None;
        };
        let names_headers = matches!(&headers.property,
            ClassLikeMemberSelector::Identifier(name) if name.value == b"headers");
        let names_set = matches!(&call.method,
            ClassLikeMemberSelector::Identifier(name) if name.value == b"set");
        if !names_headers || !names_set || variable(headers.object) != Some(answer) {
            return None;
        }
        let arguments = positional(&call.argument_list)?;
        let [name, value] = arguments.as_slice() else {
            return None;
        };
        let name = single_quoted(name).filter(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })?;
        let value = match single_quoted(value) {
            Some(text) => format!("{}.as_bytes().to_vec()", printer::quote(text)),
            None => match unparenthesized(value) {
                Expression::UnaryPrefix(UnaryPrefix {
                    operator: UnaryPrefixOperator::StringCast(..),
                    operand,
                }) => {
                    let key = self.config_key(operand)??;
                    format!(
                        "crate::php2rust::config::text({}).into_bytes()",
                        printer::quote(&key)
                    )
                }
                _ => return None,
            },
        };
        Some((name.to_owned(), value))
    }

    /// The text of a middleware's class: a unit struct whose `after` sets its headers on an
    /// answer (P2R-717).
    pub(super) fn middleware_item(&self, index: usize) -> Vec<String> {
        let class = &self.classes[index];
        let name = &class.rust_name;
        let mut lines = vec![
            "/// A middleware, whose `handle()` sets these headers on the answer of `$next`"
                .to_owned(),
            "/// (P2R-717).".to_owned(),
            format!("pub struct {name};"),
            String::new(),
            format!("impl {name} {{"),
            "    pub fn after(mut answer: crate::php2rust::http::Response) -> crate::php2rust::http::Response {".to_owned(),
        ];
        for (header, value) in class.middleware.as_deref().unwrap_or_default() {
            lines.push(format!(
                "        answer.set({}, {value});",
                printer::quote(header)
            ));
        }
        lines.extend([
            "        answer".to_owned(),
            "    }".to_owned(),
            "}".to_owned(),
        ]);
        lines
    }

    /// The Rust path of the middleware class `class`, a resolved lowercase name, when it is a
    /// class of the app (P2R-717).
    pub(super) fn middleware_path(&self, class: &str) -> Option<String> {
        let index = self
            .classes
            .iter()
            .position(|found| found.key == class.as_bytes() && found.middleware.is_some())?;
        self.rust_path(index)
    }
}
