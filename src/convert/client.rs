//! `Http::asForm()->..->post(..)` in a site and the reads of its answer (P2R-913, P2R-914).

use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use crate::printer::{self, RExpr};
use crate::types::RustType;

/// The problem of an `Http` call outside the form of P2R-913.
pub(super) const HTTP: &str = "Http converts only as $<v> = Http::asForm()->connectTimeout(<n>)->timeout(<n>)->post(<url>, ['<key>' => <value>, ..]) of a string URL and string or null values (P2R-913)";

/// The problem of a read of the answer outside P2R-914.
pub(super) const ANSWER: &str = "an HTTP answer converts only through status(), serverError() and json('<key>') === true (P2R-914)";

/// The facade's resolved, lowercase name.
const FACADE: &[u8] = b"illuminate\\support\\facades\\http";

/// The guzzlehttp/guzzle releases whose requests, redirects and messages P2R-913 measures:
/// 8.6.0 against a stub, and 8.5.2 by a diff of its sources, which differ only for hosts
/// and URIs that Guzzle refuses (P2R-60).
const RELEASES: [&str; 2] = ["8.5.2", "8.6.0"];

/// The problem of a site whose `vendor/composer/installed.php` gives another Guzzle release
/// than those of `RELEASES`, or none (P2R-913).
pub fn release_problem(installed: Option<&str>) -> Option<String> {
    let version = installed.and_then(|text| {
        let at = text.find("'guzzlehttp/guzzle' => array(")?;
        let rest = &text[at..];
        let key = "'pretty_version' => '";
        let start = rest.find(key)? + key.len();
        let end = rest[start..].find('\'')?;
        Some(rest[start..start + end].to_owned())
    });
    match version {
        Some(version) if RELEASES.contains(&version.as_str()) => None,
        found => Some(format!(
            "Http converts only with guzzlehttp/guzzle 8.5.2 or 8.6.0, whose requests P2R-913 measures, and the site has {} (P2R-913)",
            found.unwrap_or_else(|| "none".to_owned())
        )),
    }
}

/// The name of a method link, lowercase.
fn link_name(selector: &ClassLikeMemberSelector<'_>) -> Option<String> {
    match selector {
        ClassLikeMemberSelector::Identifier(name) => {
            Some(String::from_utf8_lossy(name.value).to_ascii_lowercase())
        }
        _ => None,
    }
}

/// The plain positional arguments of a call; `None` when one is named or spread.
fn positional<'a, 'arena>(list: &'a ArgumentList<'arena>) -> Option<Vec<&'a Expression<'arena>>> {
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

/// A string literal's text, when PHP does not read it as an int.
fn string_key(expression: &Expression<'_>) -> Option<String> {
    match unparenthesized(expression) {
        Expression::Literal(Literal::String(key)) => key
            .value
            .and_then(|value| String::from_utf8(value.to_vec()).ok())
            .filter(|key| key.parse::<i64>().is_err()),
        _ => None,
    }
}

impl Converter<'_> {
    /// True for a static call of the `Http` facade.
    pub(super) fn http_facade(&self, call: &StaticMethodCall<'_>) -> bool {
        matches!(call.class, Expression::Identifier(class) if self.identifier_key(class) == FACADE)
    }

    /// True when `expression` is a chain of method calls that starts at the `Http` facade.
    pub(super) fn http_chain(&self, expression: &Expression<'_>) -> bool {
        match unparenthesized(expression) {
            Expression::Call(Call::Method(call)) => self.http_chain(call.object),
            Expression::Call(Call::StaticMethod(call)) => self.http_facade(call),
            _ => false,
        }
    }

    /// True for the `post` link of a chain on the `Http` facade in a site, which throws
    /// (P2R-913).
    pub(super) fn http_post_call(&self, call: &MethodCall<'_>) -> bool {
        self.site
            && link_name(&call.method).as_deref() == Some("post")
            && self.http_chain(call.object)
    }

    /// A method call on a chain of the `Http` facade in a site: `None` for another call,
    /// else the converted call of P2R-913.
    pub(super) fn http_call(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        if !self.site || !self.http_chain(call.object) {
            return None;
        }
        Some(self.http_post(call, node))
    }

    fn http_post(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, Option<RustType>)> {
        let Some(((url, form), (connect, total))) = self.http_form(call) else {
            self.refuse_expression(node, HTTP);
            return None;
        };
        let (url, url_type) = self.expression(url)?;
        if url_type != RustType::String {
            self.refuse_expression(node, HTTP);
            return None;
        }
        let url = printer::expr(&self.borrowed(url, &url_type), false);
        let mut pairs = Vec::new();
        for (key, value) in form {
            let value = if let Expression::Literal(Literal::Null(_)) = unparenthesized(value) {
                "None".to_owned()
            } else {
                let (value, ty) = self.expression(value)?;
                let written = printer::expr(&value, false);
                match ty {
                    RustType::String => format!("Some(({written}).to_string())"),
                    RustType::Option(inner) if *inner == RustType::String => {
                        format!("({written}).as_ref().map(|text| text.to_string())")
                    }
                    _ => {
                        self.refuse_expression(node, HTTP);
                        return None;
                    }
                }
            };
            pairs.push(format!("({}, {value})", printer::quote(&key)));
        }
        self.uses_exceptions = true;
        self.http_exceptions = true;
        let posted = RExpr::Raw(format!(
            "{}post_form({url}, &[{}], {connect}, {total}).map_err(|message| PhpException::new({}, &message, 0))",
            super::app::CLIENT_MODULE,
            pairs.join(", "),
            printer::quote(super::throws::CONNECTION)
        ));
        Some((self.raised(node, posted, true)?, Some(RustType::HttpAnswer)))
    }

    /// The URL and form of P2R-913's chain ending in `call`, with its connect and whole
    /// times in seconds.
    #[allow(clippy::type_complexity)]
    fn http_form<'c, 'arena>(
        &self,
        call: &'c MethodCall<'arena>,
    ) -> Option<(
        (
            &'c Expression<'arena>,
            Vec<(String, &'c Expression<'arena>)>,
        ),
        (u64, u64),
    )> {
        if link_name(&call.method).as_deref() != Some("post") {
            return None;
        }
        let arguments = positional(&call.argument_list)?;
        let [url, form_argument] = arguments[..] else {
            return None;
        };
        let Expression::Array(array) = unparenthesized(form_argument) else {
            return None;
        };
        let mut form: Vec<(String, &Expression<'arena>)> = Vec::new();
        for element in array.elements.iter() {
            let ArrayElement::KeyValue(pair) = element else {
                return None;
            };
            let key = string_key(pair.key)?;
            if form.iter().any(|(known, _)| *known == key) {
                return None;
            }
            form.push((key, pair.value));
        }
        let (mut connect, mut total) = (None, None);
        let mut link = call.object;
        loop {
            match unparenthesized(link) {
                Expression::Call(Call::Method(inner)) => {
                    let seconds = match positional(&inner.argument_list)?[..] {
                        [Expression::Literal(Literal::Integer(seconds))] => seconds.value,
                        _ => None,
                    };
                    let seconds = seconds.filter(|&value| value >= 1)?;
                    let slot = match link_name(&inner.method)?.as_str() {
                        "connecttimeout" => &mut connect,
                        "timeout" => &mut total,
                        _ => return None,
                    };
                    if slot.replace(seconds).is_some() {
                        return None;
                    }
                    link = inner.object;
                }
                Expression::Call(Call::StaticMethod(root)) => {
                    let root_name = link_name(&root.method)?;
                    if root_name != "asform" || !root.argument_list.arguments.is_empty() {
                        return None;
                    }
                    break;
                }
                _ => return None,
            }
        }
        // Laravel's `PendingRequest` defaults (P2R-913).
        Some(((url, form), (connect.unwrap_or(10), total.unwrap_or(30))))
    }

    /// `->status()` and `->serverError()` on an answer of P2R-913 (P2R-914).
    pub(super) fn answer_method(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
        object: RExpr,
    ) -> Option<(RExpr, Option<RustType>)> {
        let object = printer::expr(&object, false);
        let read = match link_name(&call.method).as_deref() {
            _ if !call.argument_list.arguments.is_empty() => None,
            Some("status") => Some((format!("({object}).status"), RustType::I64)),
            Some("servererror") => Some((format!("({object}).server_error()"), RustType::Bool)),
            _ => None,
        };
        let Some((read, ty)) = read else {
            self.refuse_expression(node, ANSWER);
            return None;
        };
        Some((RExpr::Raw(read), Some(ty)))
    }

    /// `<answer>->json('<key>') === true` (P2R-914): `None` when `binary` is no comparison
    /// of a `json` read with `true`.
    pub(super) fn answer_json_comparison(
        &mut self,
        binary: &Binary<'_>,
        identical: bool,
    ) -> Option<Option<(RExpr, RustType)>> {
        let (read, other) = match (unparenthesized(binary.lhs), unparenthesized(binary.rhs)) {
            (Expression::Call(Call::Method(read)), other)
            | (other, Expression::Call(Call::Method(read))) => (read, other),
            _ => return None,
        };
        if !identical
            || !matches!(other, Expression::Literal(Literal::True(_)))
            || link_name(&read.method).as_deref() != Some("json")
            || !self.answer_object(read.object)
        {
            return None;
        }
        let key = match positional(&read.argument_list).as_deref() {
            Some([key]) => string_key(key).filter(|key| {
                !key.is_empty()
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            }),
            _ => None,
        };
        let Some(key) = key else {
            self.refuse(binary, ANSWER);
            return Some(None);
        };
        let Some((object, ty)) = self.expression(read.object) else {
            return Some(None);
        };
        if ty != RustType::HttpAnswer {
            self.refuse(binary, ANSWER);
            return Some(None);
        }
        let object = printer::expr(&object, false);
        Some(Some((
            RExpr::Raw(format!("({object}).json_is_true({})", printer::quote(&key))),
            RustType::Bool,
        )))
    }

    /// True when `object` is an answer of P2R-913: a variable that holds one, or the call.
    fn answer_object(&self, object: &Expression<'_>) -> bool {
        match unparenthesized(object) {
            Expression::Variable(Variable::Direct(variable)) => self
                .lookup(variable)
                .and_then(|var| self.variables.ty(var))
                .is_some_and(|ty| *ty == RustType::HttpAnswer),
            Expression::Call(Call::Method(call)) => self.http_post_call(call),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::release_problem;

    #[test]
    fn only_the_measured_releases_pass() {
        let installed = |version: &str| {
            format!(
                "<?php return array(\n    'versions' => array(\n        'guzzlehttp/guzzle' => array(\n            'pretty_version' => '{version}',\n            'version' => '{version}.0',\n        ),\n    ),\n);\n"
            )
        };
        assert_eq!(release_problem(Some(&installed("8.5.2"))), None);
        assert_eq!(release_problem(Some(&installed("8.6.0"))), None);
        assert!(
            release_problem(Some(&installed("7.10.0")))
                .is_some_and(|problem| problem.contains("the site has 7.10.0"))
        );
        assert!(release_problem(None).is_some_and(|problem| problem.contains("the site has none")));
    }
}
