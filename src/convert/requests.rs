//! The typed reads of an app's request at their call sites (P2R-713).

use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use crate::printer::{self, RExpr};
use crate::types::{self, RustType};

const INTEGER: &str =
    "integer() converts only on a key that a rule of a form request validates (P2R-713)";
const OTHER: &str =
    "a request is read only through has(), string()->toString() and boolean() (P2R-713)";

/// The name of the method `call` calls, in lower case, as PHP finds a method.
fn method_name(call: &MethodCall<'_>) -> Option<Vec<u8>> {
    match &call.method {
        ClassLikeMemberSelector::Identifier(name) => Some(name.value.to_ascii_lowercase()),
        _ => None,
    }
}

impl Converter<'_> {
    /// True when `object` is an app's request (P2R-713).
    fn is_request(&self, object: &Expression<'_>) -> bool {
        self.expression_type(object)
            .is_some_and(|union| types::rust_type(union, &self.type_names) == Ok(RustType::Request))
    }

    /// `None` when `call` is not a call on an app's request; otherwise its typed read, or
    /// `Some(None)` after a stop.
    pub(super) fn request_call(
        &mut self,
        call: &MethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        // `$r->string(<key>)->toString()`, the one read through `Stringable`.
        if let Expression::Call(Call::Method(inner)) = unparenthesized(call.object)
            && method_name(inner).as_deref() == Some(b"string")
            && self.is_request(inner.object)
        {
            if method_name(call).as_deref() != Some(b"tostring")
                || !call.argument_list.arguments.is_empty()
            {
                self.refuse_expression(node, OTHER);
                return Some(None);
            }
            return Some(self.read(inner, node, "string"));
        }
        if !self.is_request(call.object) {
            return None;
        }
        Some(match method_name(call).as_deref() {
            Some(b"has") => self.read(call, node, "has"),
            Some(b"boolean") => self.read(call, node, "boolean"),
            Some(b"integer") => {
                self.refuse_expression(node, INTEGER);
                None
            }
            _ => {
                self.refuse_expression(node, OTHER);
                None
            }
        })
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
        Some(if read == "string" {
            (
                RExpr::Raw(format!(
                    "{request}.string({key_expr}).expect(\"Laravel answers 500 for an array read as a string (P2R-708)\")"
                )),
                Some(RustType::String),
            )
        } else {
            (
                RExpr::Raw(format!("{request}.{read}({key_expr})")),
                Some(RustType::Bool),
            )
        })
    }
}
