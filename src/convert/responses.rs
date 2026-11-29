//! The answers an app's code builds (P2R-710).

use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use crate::printer::{self, RExpr};
use crate::types::RustType;

const JSON_RESPONSE: &str = "new JsonResponse converts only with an array of string keys and int, bool or string values, and the status 200 or 201 (P2R-710)";

/// The entries of the array and the status of `new JsonResponse(..)` in the form of
/// P2R-710, each key as text.
fn parts<'e, 'a>(
    instantiation: &'e Instantiation<'a>,
) -> Option<(Vec<(&'e str, &'e Expression<'a>)>, u64)> {
    let mut arguments = Vec::new();
    for argument in instantiation.argument_list.as_ref()?.arguments.iter() {
        match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                arguments.push(unparenthesized(positional.value));
            }
            _ => return None,
        }
    }
    let status = match arguments.as_slice() {
        [_] => 200,
        [_, Expression::Literal(Literal::Integer(status))] => status.value?,
        _ => return None,
    };
    let Expression::Array(array) = arguments[0] else {
        return None;
    };
    let mut entries: Vec<(&str, &Expression<'_>)> = Vec::new();
    for element in array.elements.iter() {
        let ArrayElement::KeyValue(pair) = element else {
            return None;
        };
        let Expression::Literal(Literal::String(key)) = unparenthesized(pair.key) else {
            return None;
        };
        let key = std::str::from_utf8(key.value?).ok()?;
        // PHP may read such a key as an int, which can turn the object into a list.
        let digits = key.strip_prefix('-').unwrap_or(key);
        let int = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        if int || entries.iter().any(|(other, _)| *other == key) {
            return None;
        }
        entries.push((key, pair.value));
    }
    (!entries.is_empty() && matches!(status, 200 | 201)).then_some((entries, status))
}

impl Converter<'_> {
    /// The Rust call of the controller method that `route` names, after every body has
    /// converted: `crate::<module>::<Class>::new().<method>()`, with `request` as the
    /// argument of a method that takes it (P2R-713); `None` for a route outside the form of
    /// P2R-711.
    pub(super) fn route_call(&self, route: &super::app::Route) -> Option<String> {
        if route.parameter {
            return None;
        }
        let index = self
            .classes
            .iter()
            .position(|class| class.key == route.class.as_bytes())?;
        let class = &self.classes[index];
        if class.is_enum || class.model || !class.fields.is_empty() {
            return None;
        }
        let method = class
            .methods
            .iter()
            .find(|method| method.php_name == route.method.as_bytes())?;
        // No parameter, or the request alone (P2R-713).
        let arguments = match method.signature.parameters.as_slice() {
            [] => "",
            [only] if only.ty == RustType::Request => "request",
            _ => return None,
        };
        let fits = method.public
            && !method.is_static
            && method.signature.returns == Some(RustType::Response)
            && !method.signature.throws;
        if !fits {
            return None;
        }
        let mut path = vec!["crate".to_owned()];
        path.extend(
            self.module_paths[*self.class_modules.get(&index)?]
                .iter()
                .cloned(),
        );
        path.push(class.rust_name.clone());
        Some(format!(
            "{}::new().{}({arguments})",
            path.join("::"),
            method.signature.rust_name
        ))
    }

    /// `new JsonResponse(['<key>' => <value>, ..], <status>)` (P2R-710).
    pub(super) fn json_response(
        &mut self,
        instantiation: &Instantiation<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let Some((entries, status)) = parts(instantiation) else {
            self.refuse_expression(node, JSON_RESPONSE);
            return None;
        };
        let mut values = Vec::new();
        for (key, value) in entries {
            let (expr, ty) = self.expression(value)?;
            if !matches!(
                ty.inner(),
                RustType::I64 | RustType::Bool | RustType::String
            ) {
                self.refuse_expression(node, JSON_RESPONSE);
                return None;
            }
            let value = printer::expr(&self.owned(expr, &ty), true);
            values.push(format!(
                "({}, crate::php2rust::http::Json::from({value}))",
                printer::quote(key)
            ));
        }
        Some((
            RExpr::Raw(format!(
                "crate::php2rust::http::json_object({status}, [{}])",
                values.join(", ")
            )),
            RustType::Response,
        ))
    }
}
