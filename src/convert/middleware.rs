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
const CONFIG_STRING: &str = "config()->string() converts only as config()->string('<file>.<key>') or config()->string('<file>.<key>', default: <string>) (P2R-916)";
const MIDDLEWARE: &str =
    "a middleware converts only as handle() that sets headers on the answer of $next (P2R-717)";
const SITE_MIDDLEWARE: &str = "a middleware of a site converts only as a final class with handle(Request $request, Closure $next): Response (P2R-733)";
pub(super) const NEXT: &str = "$next converts only as $next($request) (P2R-733)";
const VIEW: &str =
    "a view converts e() only of a string and route() only of a route's name (P2R-761)";
const VITE: &str = "@vite converts only with a string literal or a list of them (P2R-765)";
const URL: &str =
    "url() converts only as url('<path>') of a literal path or url()->current() (P2R-767)";
const ASSET: &str = "asset() converts only as asset('<path>') of a literal path (P2R-768)";
const ROUTE: &str = "route() converts only as route('<name>') of a route without parameters or route('<name>', <string>) of a route with one (P2R-769)";
const VIEW_CONFIG: &str = "config() in a view converts only as config('<file>.<key>') of a string, int, bool or null value (P2R-753)";
const BARE: &str = "a middleware answers only with response('', <status>) or new RedirectResponse(<url>, <status>) (P2R-742)";
const ANSWER: &str = "an answer of a site's middleware converts only in headers->set('<name>', <string>) and headers->remove('<name>') (P2R-734)";

/// The name of a direct variable, with its `$`.
fn variable<'a>(expression: &Expression<'a>) -> Option<&'a [u8]> {
    match unparenthesized(expression) {
        Expression::Variable(Variable::Direct(variable)) => Some(variable.name),
        _ => None,
    }
}

/// The first argument and the literal status of `response(..)` or `new
/// RedirectResponse(..)`, each given by position or by its name (`first`, then `status`);
/// `None` for any other list (P2R-742).
fn answer_arguments<'e, 'a>(
    list: &'e ArgumentList<'a>,
    first: &[u8],
) -> Option<(&'e Expression<'a>, u64)> {
    let mut slots: [Option<&Expression<'_>>; 2] = [None, None];
    let mut named = false;
    for (at, argument) in list.arguments.iter().enumerate() {
        let (slot, value) = match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() && !named => {
                (at, positional.value)
            }
            Argument::Named(argument) => {
                named = true;
                match argument.name.value {
                    name if name == first => (0, argument.value),
                    b"status" => (1, argument.value),
                    _ => return None,
                }
            }
            _ => return None,
        };
        match slots.get_mut(slot) {
            Some(free @ None) => *free = Some(value),
            _ => return None,
        }
    }
    let [Some(value), Some(status)] = slots else {
        return None;
    };
    let Expression::Literal(Literal::Integer(status)) = unparenthesized(status) else {
        return None;
    };
    Some((value, status.value?))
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
        // In a site, the value the server evaluated at start, null as an empty string
        // (P2R-915).
        let text = if self.site {
            format!(
                "crate::php2rust::web::config_text({}).unwrap_or_default()",
                printer::quote(&key)
            )
        } else {
            format!("crate::php2rust::config::text({})", printer::quote(&key))
        };
        Some(Some((RExpr::Raw(text), RustType::String)))
    }

    /// True for `config()->string(..)` in a site, which throws (P2R-916).
    pub(super) fn config_string_form(&self, call: &MethodCall<'_>) -> bool {
        self.site
            && matches!(&call.method, ClassLikeMemberSelector::Identifier(name)
                if name.value.eq_ignore_ascii_case(b"string"))
            && matches!(unparenthesized(call.object), Expression::Call(Call::Function(config))
                if self.calls_built_in(config, b"config") && config.argument_list.arguments.is_empty())
    }

    /// `config()->string('<key>')` and `config()->string('<key>', default: <string>)` in a
    /// site (P2R-916); `None` for another call.
    pub(super) fn config_string(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        if !self.config_string_form(call) {
            return None;
        }
        let mut key = None;
        let mut default = None;
        let mut fine = true;
        for (at, argument) in call.argument_list.arguments.iter().enumerate() {
            match argument {
                Argument::Positional(positional) if positional.ellipsis.is_none() && at == 0 => {
                    key = single_quoted(positional.value)
                        .filter(|key| self.view_config.iter().any(|known| known == key));
                }
                Argument::Positional(positional) if positional.ellipsis.is_none() && at == 1 => {
                    default = Some(positional.value);
                }
                Argument::Named(named) if at == 1 && named.name.value == b"default" => {
                    default = Some(named.value);
                }
                _ => fine = false,
            }
        }
        let Some(key) = key.filter(|_| fine) else {
            self.refuse_expression(node, CONFIG_STRING);
            return Some(None);
        };
        let default = match default {
            None => "None".to_owned(),
            Some(value) => {
                let (value, ty) = self.expression(value)?;
                if ty != RustType::String {
                    self.refuse_expression(node, CONFIG_STRING);
                    return Some(None);
                }
                format!("Some({})", printer::expr(&self.borrowed(value, &ty), false))
            }
        };
        self.uses_exceptions = true;
        let read = RExpr::Raw(format!(
            "crate::php2rust::web::config_string({}, {default}).map_err(|message| PhpException::new(\"InvalidArgumentException\", &message, 0))",
            printer::quote(key)
        ));
        Some(
            self.raised(node, read, true)
                .map(|read| (read, Some(RustType::String))),
        )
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
            // A site's key: one the server evaluates at start (P2R-915).
            Some([key]) => single_quoted(key)
                .filter(|key| {
                    let known = if self.site {
                        &self.view_config
                    } else {
                        &self.config_keys
                    };
                    known.iter().any(|known| known == key)
                })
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

    /// True while the code of a site's middleware class converts, where the request reads
    /// and the answers of P2R-740 to P2R-742 convert.
    pub(super) fn in_site_middleware(&self) -> bool {
        self.site
            && self.current_class.is_some_and(|index| {
                self.middleware
                    .iter()
                    .any(|class| class.as_bytes() == self.classes[index].key.as_slice())
            })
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

    /// `response('', <status>)` in a site's middleware: an answer of that status with an
    /// empty body; `None` for a call of another function (P2R-742).
    pub(super) fn bare_response(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        let Expression::Identifier(name) = unparenthesized(call.function) else {
            return None;
        };
        let key = self.identifier_key(name);
        let global = if self.falls_back(name) {
            super::short_name(&key)
        } else {
            &key
        };
        if !self.in_site_middleware()
            || global != b"response"
            || self.functions.contains_key(&self.call_key(name))
        {
            return None;
        }
        let status = answer_arguments(&call.argument_list, b"content")
            .filter(|(content, _)| {
                matches!(unparenthesized(content),
                    Expression::Literal(Literal::String(text)) if text.value == Some(b""))
            })
            .map(|(_, status)| status)
            .filter(|status| (200..=599).contains(status) && !matches!(status, 204 | 304));
        let Some(status) = status else {
            self.refuse_expression(node, BARE);
            return Some(None);
        };
        let text = format!("crate::php2rust::web::bare({status})");
        Some(Some((RExpr::Raw(text), Some(RustType::Response))))
    }

    /// `url()->current()` in a lowered Blade view: the request's URL without its query
    /// (P2R-767); `None` for another call.
    pub(super) fn current_url(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        let Expression::Call(Call::Function(inner)) = unparenthesized(call.object) else {
            return None;
        };
        let Expression::Identifier(name) = unparenthesized(inner.function) else {
            return None;
        };
        let current = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"current"));
        let key = self.identifier_key(name);
        let in_view = key == b"bladeviews\\url";
        if !self.site
            || !(in_view || self.names_built_in(name, b"url"))
            || !inner.argument_list.arguments.is_empty()
            || !call.argument_list.arguments.is_empty()
        {
            return None;
        }
        if !current {
            self.refuse_expression(node, URL);
            return Some(None);
        }
        // Outside a view, the request the server answers (P2R-767).
        let text = if in_view {
            self.read_named(b"request", node.span());
            "crate::php2rust::web::current_url(request)".to_owned()
        } else {
            "crate::php2rust::web::current_url_now()".to_owned()
        };
        Some(Some((RExpr::Raw(text), Some(RustType::String))))
    }

    /// `e(<string>)` and `route('<name>')` in a lowered Blade view, the functions of the
    /// namespace `BladeViews` (P2R-761); `None` for a call of another function.
    pub(super) fn view_call(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        let Expression::Identifier(name) = unparenthesized(call.function) else {
            return None;
        };
        let key = self.identifier_key(name);
        let helper = match key.as_slice() {
            b"bladeviews\\e" => "escaped",
            b"bladeviews\\route" => "route",
            b"bladeviews\\csrf_token" => "csrf_token",
            b"bladeviews\\old" => "old",
            b"bladeviews\\session" => "session",
            b"bladeviews\\error_has" => "error_has",
            b"bladeviews\\error_first" => "error_first",
            b"bladeviews\\vite" => "vite",
            b"bladeviews\\url" => "url",
            b"bladeviews\\asset" => "asset",
            b"bladeviews\\config" => "config_text",
            // Outside a view, Laravel's global helper, with the request the server answers
            // (P2R-767, P2R-768).
            _ if self.site && self.calls_built_in(call, b"url") => "url_now",
            _ if self.site && self.calls_built_in(call, b"route") => "route_now",
            _ if self.site && self.calls_built_in(call, b"asset") => "asset_now",
            _ => return None,
        };
        if !self.site || self.functions.contains_key(&key) {
            return None;
        }
        // `@csrf`'s token, which the lowering writes (P2R-763).
        if helper == "csrf_token" {
            if !call.argument_list.arguments.is_empty() {
                self.refuse_expression(node, VIEW);
                return Some(None);
            }
            self.read_named(b"request", node.span());
            let text = "crate::php2rust::web::csrf_token(request)".to_owned();
            return Some(Some((RExpr::Raw(text), Some(RustType::String))));
        }
        // `url('<path>')` of a path, not a URL of its own, which Laravel returns as it is
        // (P2R-767), and `asset('<path>')` (P2R-768); in a view with the view's request,
        // elsewhere with the request the server answers.
        if matches!(helper, "url" | "asset" | "url_now" | "asset_now") {
            let asset = helper.starts_with("asset");
            fn literal<'a>(expression: &Expression<'a>) -> Option<&'a str> {
                match unparenthesized(expression) {
                    Expression::Literal(Literal::String(text)) => {
                        text.value.and_then(|text| std::str::from_utf8(text).ok())
                    }
                    _ => None,
                }
            }
            let path_like = |path: &str| !path.starts_with('#') && !path.starts_with("//");
            let argument = match positional(&call.argument_list).unwrap_or_default()[..] {
                [argument] => Some(argument),
                _ => None,
            };
            // A literal path, or a concatenation whose first literal holds a `/` before any
            // `:`, which PHP's URL parse never reads as a scheme, so Laravel treats it as a
            // path too. A first literal of `/` alone could still begin `//host`.
            let path = argument.and_then(|argument| match literal(argument) {
                Some(path) if !path.contains(':') && path_like(path) => Some(printer::quote(path)),
                Some(_) => None,
                None => {
                    let mut first = unparenthesized(argument);
                    while let Expression::Binary(binary) = first
                        && matches!(binary.operator, BinaryOperator::StringConcat(_))
                    {
                        first = unparenthesized(binary.lhs);
                    }
                    let prefix = literal(first).filter(|prefix| {
                        path_like(prefix)
                            && *prefix != "/"
                            && prefix.find('/').is_some_and(|slash| {
                                prefix.find(':').is_none_or(|colon| slash < colon)
                            })
                    });
                    prefix.and_then(|_| {
                        let (value, ty) = self.expression(argument)?;
                        (ty == RustType::String)
                            .then(|| printer::expr(&self.borrowed(value, &ty), false))
                    })
                }
            });
            let Some(path) = path else {
                self.refuse_expression(node, if asset { ASSET } else { URL });
                return Some(None);
            };
            let text = if helper.ends_with("_now") {
                format!("crate::php2rust::web::{helper}({path})")
            } else {
                self.read_named(b"request", node.span());
                format!("crate::php2rust::web::{helper}(request, {path})")
            };
            return Some(Some((RExpr::Raw(text), Some(RustType::String))));
        }
        // `route()` of a named route, with one value for a route with one parameter
        // (P2R-761, P2R-769).
        if matches!(helper, "route" | "route_now") {
            return Some(self.site_route(call, node, helper == "route"));
        }
        let [argument] = positional(&call.argument_list).unwrap_or_default()[..] else {
            let message = if helper == "config_text" {
                VIEW_CONFIG
            } else {
                VIEW
            };
            self.refuse_expression(node, message);
            return Some(None);
        };
        // `config('<key>')` of a key the server evaluates at start (P2R-753).
        if helper == "config_text" {
            let key = match unparenthesized(argument) {
                Expression::Literal(Literal::String(text)) => {
                    text.value.and_then(|text| std::str::from_utf8(text).ok())
                }
                _ => None,
            };
            let Some(key) = key.filter(|key| self.view_config.iter().any(|known| known == key))
            else {
                self.refuse_expression(node, VIEW_CONFIG);
                return Some(None);
            };
            let text = format!("crate::php2rust::web::config_text({})", printer::quote(key));
            return Some(Some((
                RExpr::Raw(text),
                Some(RustType::Option(Box::new(RustType::String))),
            )));
        }
        // `@vite` of a string literal or a list of them (P2R-765).
        if helper == "vite" {
            let literal = |expression: &Expression<'_>| match unparenthesized(expression) {
                Expression::Literal(Literal::String(text)) => text
                    .value
                    .and_then(|text| std::str::from_utf8(text).ok())
                    .map(printer::quote),
                _ => None,
            };
            let entries = match unparenthesized(argument) {
                Expression::Array(array) => array
                    .elements
                    .iter()
                    .map(|element| match element {
                        ArrayElement::Value(value) => literal(value.value),
                        _ => None,
                    })
                    .collect::<Option<Vec<String>>>(),
                other => literal(other).map(|entry| vec![entry]),
            };
            let Some(entries) = entries.filter(|entries| !entries.is_empty()) else {
                self.refuse_expression(node, VITE);
                return Some(None);
            };
            self.read_named(b"request", node.span());
            let text = format!(
                "crate::php2rust::web::vite(request, &[{}])",
                entries.join(", ")
            );
            return Some(Some((RExpr::Raw(text), Some(RustType::String))));
        }
        // `links()` gives Laravel's `Htmlable`, which `e()` writes as it is (P2R-798).
        if helper == "escaped" && self.links_read(argument) {
            return Some(
                self.expression(argument)
                    .map(|(links, ty)| (links, Some(ty))),
            );
        }
        // `e(old('<key>'))` throws for an array that `withInput()` flashed (P2R-909).
        if helper == "escaped"
            && let Expression::Call(Call::Function(inner)) = unparenthesized(argument)
            && let Expression::Identifier(name) = unparenthesized(inner.function)
            && self.identifier_key(name) == b"bladeviews\\old"
            && let [Argument::Positional(key)] = inner.argument_list.arguments.as_slice()
            && key.ellipsis.is_none()
            && let Expression::Literal(Literal::String(_)) = unparenthesized(key.value)
        {
            let (key, _) = self.expression(key.value)?;
            self.read_named(b"request", node.span());
            let text = format!(
                "crate::php2rust::web::escaped_old(request, {})",
                printer::expr(&key, false)
            );
            return Some(Some((RExpr::Raw(text), Some(RustType::String))));
        }
        let text = {
            // The argument's own stop is the problem.
            let Some((value, ty)) = self.expression(argument) else {
                return Some(None);
            };
            let nullable = ty == RustType::Option(Box::new(RustType::String));
            // `e()` of an int writes its decimal digits (P2R-761).
            if ty == RustType::I64 && helper == "escaped" {
                let value = printer::expr(&value, true);
                let text = format!("crate::php2rust::web::escaped(&{value}.to_string())");
                return Some(Some((RExpr::Raw(text), Some(RustType::String))));
            }
            if ty != RustType::String && !(nullable && helper == "escaped") {
                self.refuse_expression(node, VIEW);
                return Some(None);
            }
            let value = printer::expr(&self.borrowed(value, &ty), false);
            // The session's reads take the view's request (P2R-763).
            if helper != "escaped" {
                self.read_named(b"request", node.span());
                let returns = match helper {
                    "error_has" => RustType::Bool,
                    "error_first" => RustType::String,
                    _ => RustType::Option(Box::new(RustType::String)),
                };
                let text = format!("crate::php2rust::web::{helper}(request, {value})");
                return Some(Some((RExpr::Raw(text), Some(returns))));
            }
            // `e(null)` writes nothing.
            if nullable {
                format!("crate::php2rust::web::escaped({value}.unwrap_or_default())")
            } else {
                format!("crate::php2rust::web::escaped({value})")
            }
        };
        Some(Some((RExpr::Raw(text), Some(RustType::String))))
    }

    /// `route('<name>')` of a named route without parameters, or `route('<name>', <string>)`
    /// of one with one parameter; in a view with the view's request, elsewhere with the
    /// request the server answers (P2R-761, P2R-769).
    fn site_route(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
        in_view: bool,
    ) -> Option<(RExpr, Option<RustType>)> {
        let arguments = positional(&call.argument_list).unwrap_or_default();
        let name = arguments
            .first()
            .and_then(|name| match unparenthesized(name) {
                Expression::Literal(Literal::String(text)) => {
                    text.value.and_then(|text| std::str::from_utf8(text).ok())
                }
                _ => None,
            });
        let parameters = name.and_then(|name| {
            self.route_names
                .iter()
                .find(|(other, _)| other == name)
                .map(|(_, count)| *count)
        });
        let (Some(name), Some(parameters)) = (name, parameters) else {
            self.refuse_expression(node, ROUTE);
            return None;
        };
        let value = match (parameters, &arguments[1..]) {
            (0, []) => None,
            (1, [value]) => {
                // The value's own stop is the problem.
                let (value, ty) = self.expression(value)?;
                if ty != RustType::String {
                    self.refuse_expression(node, ROUTE);
                    return None;
                }
                Some(printer::expr(&self.borrowed(value, &ty), false))
            }
            _ => {
                self.refuse_expression(node, ROUTE);
                return None;
            }
        };
        let name = printer::quote(name);
        let text = match (in_view, value) {
            (true, value) => {
                // The lowering names the view's request `$request`.
                self.read_named(b"request", node.span());
                match value {
                    Some(value) => {
                        format!("crate::php2rust::web::route_with(request, {name}, {value})")
                    }
                    None => format!("crate::php2rust::web::route(request, {name})"),
                }
            }
            (false, Some(value)) => {
                format!("crate::php2rust::web::route_with_now({name}, {value})")
            }
            (false, None) => format!("crate::php2rust::web::route_now({name})"),
        };
        Some((RExpr::Raw(text), Some(RustType::String)))
    }

    /// `new RedirectResponse(<url>, <status>)` of Symfony in a site's middleware (P2R-742).
    pub(super) fn site_redirect(
        &mut self,
        instantiation: &Instantiation<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let parts = instantiation
            .argument_list
            .as_ref()
            .and_then(|list| answer_arguments(list, b"url"))
            .filter(|(_, status)| matches!(status, 301 | 302 | 303 | 307 | 308));
        let Some((url, status)) = parts else {
            self.refuse_expression(node, BARE);
            return None;
        };
        let (expr, ty) = self.expression(url)?;
        if ty != RustType::String {
            self.refuse_expression(node, BARE);
            return None;
        }
        let expr = self.stored(url, self.owned(expr, &ty), &ty, node.span())?;
        let text = format!(
            "crate::php2rust::web::redirect_to({}, {status})",
            printer::expr(&expr, false)
        );
        Some((RExpr::Raw(text), RustType::Response))
    }

    /// `filter_var($v, FILTER_VALIDATE_IP) !== false` (or `=== false`) in an app: whether
    /// the string is an address as PHP reads one; `None` for any other comparison
    /// (P2R-744).
    pub(super) fn filter_ip_comparison(
        &mut self,
        binary: &Binary<'_>,
        equal: bool,
    ) -> Option<Option<(RExpr, RustType)>> {
        let is_false = |side: &Expression<'_>| {
            matches!(
                unparenthesized(side),
                Expression::Literal(Literal::False(_))
            )
        };
        let call_node = match (is_false(binary.lhs), is_false(binary.rhs)) {
            (false, true) => binary.lhs,
            (true, false) => binary.rhs,
            _ => return None,
        };
        let Expression::Call(Call::Function(call)) = unparenthesized(call_node) else {
            return None;
        };
        if !self.in_site_middleware() || !self.calls_built_in(call, b"filter_var") {
            return None;
        }
        let arguments = self.built_in_arguments(
            call,
            call_node,
            (2, 2),
            "calls to filter_var are not supported (P2R-48)",
        )?;
        let ip = matches!(unparenthesized(arguments[1]),
            Expression::ConstantAccess(constant)
                if constant.name.value().strip_prefix(b"\\").unwrap_or(constant.name.value())
                    == b"FILTER_VALIDATE_IP");
        if !ip {
            self.refuse_expression(call_node, "calls to filter_var are not supported (P2R-48)");
            return Some(None);
        }
        let (value, ty) = self.expression(arguments[0])?;
        if ty != RustType::String {
            self.refuse_expression(call_node, "calls to filter_var are not supported (P2R-48)");
            return Some(None);
        }
        let text = format!(
            "{}crate::php2rust::http::filter_ip({})",
            if equal { "!" } else { "" },
            printer::expr(&RExpr::Method(Box::new(value), "as_bytes"), false)
        );
        Some(Some((RExpr::Raw(text), RustType::Bool)))
    }

    /// True for `$r->headers->get(..)` on the request in a site's middleware (P2R-741).
    pub(super) fn is_header_read(&self, expression: &Expression<'_>) -> bool {
        let Expression::Call(Call::Method(call)) = unparenthesized(expression) else {
            return false;
        };
        let get = matches!(&call.method,
            ClassLikeMemberSelector::Identifier(name) if name.value.eq_ignore_ascii_case(b"get"));
        let Expression::Access(Access::Property(bag)) = unparenthesized(call.object) else {
            return false;
        };
        let headers = matches!(&bag.property,
            ClassLikeMemberSelector::Identifier(name) if name.value == b"headers");
        let request = matches!(unparenthesized(bag.object),
            Expression::Variable(Variable::Direct(variable))
                if self.known_type(variable) == Some(RustType::Request));
        self.in_site_middleware() && get && headers && request
    }

    /// A read of the request in a site's middleware: `$r->query->has(..)`,
    /// `$r->headers->get(..)`, `getHost()`, `getPathInfo()`, `getQueryString()` and
    /// `getRequestUri()`; `None` for any other call (P2R-740).
    pub(super) fn site_request_call(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        if !self.in_site_middleware() {
            return None;
        }
        let method = match &call.method {
            ClassLikeMemberSelector::Identifier(name) => name.value.to_ascii_lowercase(),
            _ => return None,
        };
        let is_request = |this: &Self, object: &Expression<'_>| match unparenthesized(object) {
            Expression::Variable(Variable::Direct(variable)) => {
                this.known_type(variable) == Some(RustType::Request)
            }
            _ => false,
        };
        // `$r->query->has(..)` and `$r->headers->get(..)`.
        if let Expression::Access(Access::Property(bag)) = unparenthesized(call.object)
            && is_request(self, bag.object)
        {
            let bag_name = match &bag.property {
                ClassLikeMemberSelector::Identifier(name) => name.value,
                _ => return None,
            };
            let (function, returns) = match (bag_name, method.as_slice()) {
                (b"query", b"has") => ("query_has", RustType::Bool),
                (b"headers", b"get") => ("header", RustType::Option(Box::new(RustType::String))),
                _ => return None,
            };
            let [argument] = positional(&call.argument_list).unwrap_or_default()[..] else {
                return None;
            };
            let (request, _) = self.expression(bag.object)?;
            let (key, ty) = self.expression(argument)?;
            if ty != RustType::String {
                return None;
            }
            let key = printer::expr(&self.borrowed(key, &ty), false);
            let text = format!(
                "crate::php2rust::web::{function}({}, {key})",
                printer::expr(&request, false)
            );
            return Some(Some((RExpr::Raw(text), Some(returns))));
        }
        if !is_request(self, call.object) || !call.argument_list.arguments.is_empty() {
            return None;
        }
        let (function, returns) = match method.as_slice() {
            b"gethost" => ("host", RustType::String),
            b"getpathinfo" => ("path_info", RustType::String),
            b"getquerystring" => ("query_string", RustType::Option(Box::new(RustType::String))),
            b"getrequesturi" => ("request_uri", RustType::String),
            _ => return None,
        };
        let _ = node;
        let (request, _) = self.expression(call.object)?;
        let text = format!(
            "crate::php2rust::web::{function}({})",
            printer::expr(&request, false)
        );
        Some(Some((RExpr::Raw(text), Some(returns))))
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
