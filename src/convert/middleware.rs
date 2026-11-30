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
const SITE_MIDDLEWARE: &str = "a middleware of a site converts only as a final class with handle(Request $request, Closure $next): Response (P2R-733)";
pub(super) const NEXT: &str = "$next converts only as $next($request) (P2R-733)";
const ANSWER: &str = "an answer of a site's middleware converts only in headers->set('<name>', <string>) and headers->remove('<name>') (P2R-734)";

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

    /// True for a class that `bootstrap/app.php` appends as a middleware of an API app
    /// (P2R-717).
    pub(super) fn is_middleware(&self, declaration: &Class<'_>) -> bool {
        !self.site && self.listed_middleware(declaration)
    }

    /// True for a class that a site app's `bootstrap/app.php` prepends or appends (P2R-730).
    pub(super) fn is_site_middleware(&self, declaration: &Class<'_>) -> bool {
        self.site && self.listed_middleware(declaration)
    }

    fn listed_middleware(&self, declaration: &Class<'_>) -> bool {
        let key = self.name_key(&declaration.name, declaration.name.value);
        self.middleware
            .iter()
            .any(|class| class.as_bytes() == key.as_slice())
    }

    /// Refuses a site's middleware outside the form of P2R-733 at its name: a final class
    /// or one without modifiers, with no attribute, parent or `implements`, that has
    /// `handle()`.
    pub(super) fn site_middleware_form(&mut self, declaration: &Class<'_>) {
        let fits = declaration.attribute_lists.is_empty()
            && declaration
                .modifiers
                .iter()
                .all(|modifier| matches!(modifier, Modifier::Final(_)))
            && declaration.extends.is_none()
            && declaration.implements.is_none()
            && declaration.members.iter().any(
                |member| matches!(member, ClassLikeMember::Method(method) if self.is_handle(method)),
            );
        if !fits {
            self.refuse(&declaration.name, SITE_MIDDLEWARE);
        }
    }

    /// True for `public function handle(Request $request, Closure $next): Response` with
    /// plain parameters (P2R-733).
    pub(super) fn is_handle(&self, method: &Method<'_>) -> bool {
        let form = MemberForm::of_method(method, self.analysed(method).resolved);
        let named = |hint: Option<&Hint<'_>>, class: &[u8]| matches!(hint, Some(Hint::Identifier(identifier)) if self.identifier_key(identifier) == class);
        let parameters: Vec<&FunctionLikeParameter<'_>> =
            method.parameter_list.parameters.iter().collect();
        let plain = parameters.iter().all(|parameter| {
            parameter.default_value.is_none()
                && parameter.ellipsis.is_none()
                && parameter.ampersand.is_none()
                && parameter.modifiers.is_empty()
                && parameter.attribute_lists.is_empty()
        });
        method.name.value.eq_ignore_ascii_case(b"handle")
            && form.attribute_groups.is_empty()
            && form.only(ModifierKind::Public)
            && !form.by_reference
            && plain
            && matches!(parameters.as_slice(), [request, next]
                if named(request.hint.as_ref(), b"illuminate\\http\\request")
                    && named(next.hint.as_ref(), b"closure"))
            && named(
                method.return_type_hint.as_ref().map(|hint| &hint.hint),
                b"symfony\\component\\httpfoundation\\response",
            )
    }

    /// `$next($request)` in a site's middleware: the call of the rest of the pipeline with a
    /// request, which gives its answer; `None` for a call of anything else (P2R-733).
    pub(super) fn next_call(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        let Expression::Variable(Variable::Direct(function)) = unparenthesized(call.function)
        else {
            return None;
        };
        if !self.site {
            return None;
        }
        let Some((next, ty)) = self.variable(function) else {
            return Some(None);
        };
        if ty != RustType::Next {
            return None;
        }
        let request = match positional(&call.argument_list).as_deref() {
            Some([Expression::Variable(Variable::Direct(request))]) => self
                .variable(request)
                .filter(|(_, ty)| *ty == RustType::Request)
                .map(|(request, _)| request),
            _ => None,
        };
        let Some(request) = request else {
            self.refuse_expression(node, NEXT);
            return Some(None);
        };
        let text = format!(
            "{}({})",
            printer::expr(&next, false),
            printer::expr(&request, false)
        );
        Some(Some((RExpr::Raw(text), Some(RustType::Response))))
    }

    /// A call on an answer of a site's middleware, `$r->headers->set(..)` or `->remove(..)`,
    /// or `app()->isProduction()`; `None` for any other call (P2R-734).
    pub(super) fn answer_call(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        if !self.site {
            return None;
        }
        let method = match &call.method {
            ClassLikeMemberSelector::Identifier(name) => name.value.to_ascii_lowercase(),
            _ => return None,
        };
        if let Expression::Call(Call::Function(app)) = unparenthesized(call.object)
            && self.calls_built_in(app, b"app")
        {
            if method != b"isproduction"
                || !app.argument_list.arguments.is_empty()
                || !call.argument_list.arguments.is_empty()
            {
                return None;
            }
            let text = "crate::php2rust::web::is_production()".to_owned();
            return Some(Some((RExpr::Raw(text), Some(RustType::Bool))));
        }
        let Expression::Access(Access::Property(headers)) = unparenthesized(call.object) else {
            return None;
        };
        let names_headers = matches!(&headers.property,
            ClassLikeMemberSelector::Identifier(name) if name.value == b"headers");
        // The variable's own type, which `$next($request)` gave it; Mago types the call
        // through the closure's docblock, which a middleware may leave out.
        let answer = match unparenthesized(headers.object) {
            Expression::Variable(Variable::Direct(variable)) => self.known_type(variable),
            _ => None,
        };
        if !names_headers || answer != Some(RustType::Response) {
            return None;
        }
        let arguments = positional(&call.argument_list);
        let name = arguments
            .as_deref()
            .and_then(|arguments| arguments.first())
            .and_then(|name| single_quoted(name))
            .filter(|name| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            });
        let (Some(arguments), Some(name)) = (arguments, name) else {
            self.refuse_expression(node, ANSWER);
            return Some(None);
        };
        let (object, _) = self.expression(headers.object)?;
        if !self.change_root(node, &object) {
            return Some(None);
        }
        let object = printer::expr(&object, false);
        let text = match (method.as_slice(), arguments.as_slice()) {
            (b"set", [_, value]) => {
                let (value, ty) = self.expression(value)?;
                if ty != RustType::String {
                    self.refuse_expression(node, ANSWER);
                    return Some(None);
                }
                let value = printer::expr(&self.owned(value, &ty), false);
                format!(
                    "{object}.set({}, {value}.into_bytes())",
                    printer::quote(name)
                )
            }
            (b"remove", [_]) => format!("{object}.remove({})", printer::quote(name)),
            _ => {
                self.refuse_expression(node, ANSWER);
                return Some(None);
            }
        };
        Some(Some((RExpr::Raw(text), None)))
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
        if self.site {
            return self.site_middleware_path(class);
        }
        let index = self
            .classes
            .iter()
            .position(|found| found.key == class.as_bytes() && found.middleware.is_some())?;
        self.rust_path(index)
    }

    /// The Rust path of a site's middleware class, whose `handle()` converted to a method
    /// that takes the request and the rest of the pipeline and gives the answer (P2R-733).
    fn site_middleware_path(&self, class: &str) -> Option<String> {
        let index = self
            .classes
            .iter()
            .position(|found| found.key == class.as_bytes())?;
        let found = &self.classes[index];
        let fits = !found.is_enum
            && found.fields.is_empty()
            && found.methods.iter().any(|method| {
                method.php_name.eq_ignore_ascii_case(b"handle")
                    && method.public
                    && !method.is_static
                    && !method.signature.throws
                    && method.signature.returns == Some(RustType::Response)
                    && matches!(method.signature.parameters.as_slice(), [request, next]
                        if request.ty == RustType::Request && next.ty == RustType::Next)
            });
        if fits { self.rust_path(index) } else { None }
    }
}
