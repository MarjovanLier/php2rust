//! `Log::<level>(..)` in a site, written as Laravel's `single` channel writes it (P2R-910).

use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use crate::printer::{self, RExpr};
use crate::types::RustType;

/// The problem of a `Log` call outside the form of P2R-910.
const LOG: &str = "Log converts only as a statement Log::<level>('<message>', ['<key>' => <value>, ..]) of a string message and string, int, bool or null values (P2R-910)";

/// The levels of P2R-910, as Monolog names them.
const LEVELS: [&str; 8] = [
    "debug",
    "info",
    "notice",
    "warning",
    "error",
    "critical",
    "alert",
    "emergency",
];

impl Converter<'_> {
    /// `Log::<level>($message, [..])` in a site: `None` for a call on another class, else
    /// the converted statement, which has no value.
    pub(super) fn log_call(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        let Expression::Identifier(class) = call.class else {
            return None;
        };
        if !self.site || self.identifier_key(class) != b"illuminate\\support\\facades\\log" {
            return None;
        }
        Some(self.site_log(call, node))
    }

    fn site_log(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, Option<RustType>)> {
        let level = match &call.method {
            ClassLikeMemberSelector::Identifier(name) => {
                let name = String::from_utf8_lossy(name.value).to_ascii_lowercase();
                LEVELS.iter().find(|level| **level == name).copied()
            }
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
        let (Some(level), Some(arguments)) = (level, arguments) else {
            self.refuse_expression(node, LOG);
            return None;
        };
        let (message, context) = match arguments.as_slice() {
            [message] => (*message, None),
            [message, Expression::Array(context)] => (*message, Some(context)),
            _ => {
                self.refuse_expression(node, LOG);
                return None;
            }
        };
        let (text, ty) = self.expression(message)?;
        if ty != RustType::String {
            self.refuse(message, LOG);
            return None;
        }
        let text = self.borrowed(text, &ty);
        let mut pairs: Vec<String> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        for element in context.map_or(&[][..], |array| array.elements.as_slice()) {
            let ArrayElement::KeyValue(pair) = element else {
                self.refuse(element, LOG);
                return None;
            };
            // A key that PHP reads as an int, or a second use of a key, changes the JSON.
            let key = match unparenthesized(pair.key) {
                Expression::Literal(Literal::String(key)) => key
                    .value
                    .and_then(|value| String::from_utf8(value.to_vec()).ok())
                    .filter(|key| key.parse::<i64>().is_err() && !keys.contains(key)),
                _ => None,
            };
            let Some(key) = key else {
                self.refuse(pair.key, LOG);
                return None;
            };
            let value = if let Expression::Literal(Literal::Null(_)) = unparenthesized(pair.value) {
                "crate::php2rust::web::LogValue::Null".to_owned()
            } else {
                let (value, ty) = self.expression(pair.value)?;
                let written = printer::expr(&value, false);
                match ty {
                    RustType::String => {
                        format!("crate::php2rust::web::LogValue::Text(({written}).to_string())")
                    }
                    RustType::I64 => format!("crate::php2rust::web::LogValue::Int({written})"),
                    RustType::Bool => format!("crate::php2rust::web::LogValue::Bool({written})"),
                    RustType::Option(inner) if *inner == RustType::String => format!(
                        "({written}).map_or(crate::php2rust::web::LogValue::Null, |text| crate::php2rust::web::LogValue::Text(text.to_string()))"
                    ),
                    _ => {
                        self.refuse(pair.value, LOG);
                        return None;
                    }
                }
            };
            pairs.push(format!("({}, {value})", printer::quote(&key)));
            keys.push(key);
        }
        Some((
            RExpr::Raw(format!(
                "crate::php2rust::web::log({}, {}, &[{}])",
                printer::quote(level),
                printer::expr(&text, false),
                pairs.join(", ")
            )),
            None,
        ))
    }
}
