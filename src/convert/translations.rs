//! `__()` in a site's view (P2R-796).

use mago_syntax::cst::*;

use super::Converter;
use crate::printer::RExpr;
use crate::types::RustType;

impl Converter<'_> {
    /// `__('<key>')` and `__('<key>', ['<name>' => <int>, ..])` of a key the tool read: its
    /// line, with Laravel's `makeReplacements` of each name (P2R-796).
    pub(super) fn translation(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        const FORM: &str = "__() converts only of a single-quoted literal key, with a literal array of int replacements (P2R-796)";
        let literal = |expression: &Expression<'_>| match expression {
            Expression::Literal(Literal::String(text)) => text
                .value
                .and_then(|value| String::from_utf8(value.to_vec()).ok()),
            _ => None,
        };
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
        let line = arguments
            .as_deref()
            .and_then(|arguments| arguments.first())
            .and_then(|key| literal(key))
            .and_then(|key| {
                self.translations
                    .iter()
                    .find(|(known, _)| *known == key)
                    .map(|(_, line)| line.clone())
            });
        let (Some(arguments), Some(line)) = (arguments, line) else {
            self.refuse_expression(node, FORM);
            return None;
        };
        let replace = match arguments.as_slice() {
            [_] => return Some((RExpr::Str(line), RustType::String)),
            [_, Expression::Array(array)] => array,
            _ => {
                self.refuse_expression(node, FORM);
                return None;
            }
        };
        let mut pairs = Vec::new();
        for element in replace.elements.iter() {
            let ArrayElement::KeyValue(pair) = element else {
                self.refuse_expression(node, FORM);
                return None;
            };
            let Some(name) = literal(pair.key) else {
                self.refuse_expression(node, FORM);
                return None;
            };
            let (value, ty) = self.expression(pair.value)?;
            if ty != RustType::I64 {
                self.refuse(pair.value, FORM);
                return None;
            }
            pairs.push(RExpr::Raw(format!(
                "({}, {}.to_string())",
                crate::printer::quote(&name),
                crate::printer::expr(&value, false)
            )));
        }
        Some((
            RExpr::Call(
                "crate::php2rust::web::translated".to_owned(),
                vec![
                    RExpr::Str(line),
                    RExpr::Raw(format!(
                        "&[{}]",
                        pairs
                            .iter()
                            .map(|pair| crate::printer::expr(pair, false))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                ],
            ),
            RustType::String,
        ))
    }
}
