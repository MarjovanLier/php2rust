//! A site controller's redirect with flash data (P2R-903).

use mago_syntax::cst::*;

use super::Converter;
use crate::printer::{self, RExpr};
use crate::types::RustType;

/// The problem of a `with` link outside the form of P2R-903.
const WITH: &str =
    "->with() on a redirect converts only of a string literal key and a string value (P2R-903)";

/// The problem of a `withErrors` pair outside the form of P2R-907.
const ERRORS: &str = "->withErrors() on a redirect converts only of one literal array of string literal keys and string values (P2R-907)";

impl Converter<'_> {
    /// `\BladeViews\flash_with($to, '<key>', $value)`, which the lowering writes for each
    /// `->with('<key>', $value)` of a redirect: the value goes into the session's flash
    /// data, and the call gives `$to` (P2R-903).
    pub(super) fn flash_with(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments: Option<Vec<&Expression<'_>>> = call
            .argument_list
            .arguments
            .iter()
            .map(|argument| match argument {
                Argument::Positional(positional) if positional.ellipsis.is_none() => {
                    Some(positional.value)
                }
                _ => None,
            })
            .collect();
        // `withInput()` flashes the request's input (P2R-907).
        if let Some(&[to_node]) = arguments.as_deref() {
            let (to, _) = self.expression(to_node)?;
            return Some((
                RExpr::Raw(format!(
                    "crate::php2rust::web::flash_input({})",
                    printer::expr(&to, false)
                )),
                RustType::String,
            ));
        }
        // A pair of `withErrors([..])`, with whether it starts the bag (P2R-907).
        let (function, message, first) = match arguments.as_deref() {
            Some(&[_, _, _, Expression::Literal(Literal::True(_))]) => {
                ("flash_error", ERRORS, ", true")
            }
            Some(&[_, _, _, _]) => ("flash_error", ERRORS, ", false"),
            _ => ("flash_with", WITH, ""),
        };
        let Some(&[to_node, key_node, value_node, ..]) = arguments.as_deref() else {
            self.refuse_expression(node, WITH);
            return None;
        };
        let Expression::Literal(Literal::String(_)) = key_node else {
            self.refuse(key_node, message);
            return None;
        };
        let (to, _) = self.expression(to_node)?;
        let (key, _) = self.expression(key_node)?;
        let (value, ty) = self.expression(value_node)?;
        if ty != RustType::String {
            self.refuse(value_node, message);
            return None;
        }
        let value = self.borrowed(value, &ty);
        Some((
            RExpr::Raw(format!(
                "crate::php2rust::web::{function}({}, {}, {}{first})",
                printer::expr(&to, false),
                printer::expr(&key, false),
                printer::expr(&value, false)
            )),
            RustType::String,
        ))
    }
}
