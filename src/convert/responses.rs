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
    /// The arm of `dispatch` for the controller method that `route` names, after every body
    /// has converted: `crate::<module>::<Class>::new().<method>(..)`, given `request` when
    /// the method takes it (P2R-713) and each model that a path parameter binds, read first
    /// with Laravel's 404 when it is missing (P2R-714); `None` for a route outside the form
    /// of P2R-711.
    pub(super) fn route_call(&self, route: &super::app::Route) -> Option<super::app::RouteCall> {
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
        let fits = method.public
            && !method.is_static
            && method.signature.returns == Some(RustType::Response)
            && !method.signature.throws;
        if !fits {
            return None;
        }
        let mut parameters = method.signature.parameters.as_slice();
        let mut arguments = Vec::new();
        let mut form = None;
        if let [first, rest @ ..] = parameters
            && let RustType::Request | RustType::FormRequest(_) = &first.ty
        {
            if let RustType::FormRequest(name) = &first.ty {
                form = Some(self.rust_path(self.class_named(name)?)?);
            }
            arguments.push("request".to_owned());
            parameters = rest;
        }
        if parameters.len() != route.parameters.len() {
            return None;
        }
        let mut reads = Vec::new();
        for (at, (parameter, name)) in parameters.iter().zip(&route.parameters).enumerate() {
            let RustType::Class(model) = &parameter.ty else {
                return None;
            };
            let model_index = self.class_named(model)?;
            let (path, php_name) = self.bound_model(model_index)?;
            if parameter.php_name != name.as_bytes() {
                return None;
            }
            let missing = printer::quote(&format!("No query results for model [{php_name}] "));
            // A controller that writes the model takes it as `&mut` (P2R-718).
            let (binding, lent) = match parameter.mode {
                super::Mode::Shared => ("", "&"),
                super::Mode::Mut => ("mut ", "&mut "),
                super::Mode::Owned => ("", ""),
            };
            reads.push(format!(
                "let Some({binding}bound{at}) = {path}::store_bound(&parameters[{at}]) else {{ return crate::php2rust::http::message(404, &format!(\"{{}}{{}}\", {missing}, parameters[{at}])); }};"
            ));
            arguments.push(format!("{lent}bound{at}"));
        }
        // Laravel validates once the models are bound, inside the middleware and before the
        // controller runs (P2R-715, P2R-717).
        let validation = form.map_or_else(String::new, |form| {
            format!(
                "if let Err(answer) = crate::php2rust::http::validate(request, {form}::RULES) {{ return answer; }} "
            )
        });
        let call = format!(
            "{}::new().{}({})",
            self.rust_path(index)?,
            method.signature.rust_name,
            arguments.join(", ")
        );
        let piped = format!("piped(|| {{ {validation}{call} }})");
        Some(super::app::RouteCall {
            text: if reads.is_empty() {
                piped
            } else {
                format!("{{ {} {piped} }}", reads.join(" "))
            },
            request: arguments.first().is_some_and(|first| first == "request"),
            parameters: !route.parameters.is_empty(),
        })
    }

    /// The Rust path and the PHP name of the model at `index` when a route can bind it: a
    /// model with the SQLite store, no `getRouteKeyName`, no observer and no `SoftDeletes`,
    /// whose binding skips a deleted row (P2R-714).
    fn bound_model(&self, index: usize) -> Option<(String, String)> {
        let class = &self.classes[index];
        let model = self.models.iter().find(|model| model.key == class.key)?;
        let binds = class.model
            && model.store.as_ref().is_ok_and(|rules| !rules.soft_deletes)
            && model.fields.is_ok()
            && model.observers.is_empty()
            && !model.relations.contains_key(b"getroutekeyname".as_slice());
        binds.then(|| Some((self.rust_path(index)?, model.name.clone())))?
    }

    /// `crate::<module>::<Name>` of the class at `index`.
    pub(super) fn rust_path(&self, index: usize) -> Option<String> {
        let mut path = vec!["crate".to_owned()];
        path.extend(
            self.module_paths[*self.class_modules.get(&index)?]
                .iter()
                .cloned(),
        );
        path.push(self.classes[index].rust_name.clone());
        Some(path.join("::"))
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
