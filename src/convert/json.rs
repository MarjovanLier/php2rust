//! `json_encode()` of a document: a list, or a map of literal string keys, whose leaves are
//! strings, ints, bools and null, written by the helper `php_json_encode` (P2R-890).

use mago_syntax::cst::*;

use super::Converter;
use super::helpers::Helper;
use super::lists::unparenthesized;
use crate::printer::RExpr;
use crate::types::RustType;

/// The stop of a document outside the forms of P2R-890.
const DOCUMENT: &str = "json_encode() converts only a list or a map of string keys of strings, ints, bools, null and such arrays (P2R-890)";

/// The stop of flags other than the three P2R-890 reads.
const FLAGS: &str = "json_encode() converts only with JSON_UNESCAPED_SLASHES, JSON_PRETTY_PRINT and JSON_UNESCAPED_UNICODE as its flags (P2R-890)";

/// True for a string that PHP turns into an int key: `0`, or a decimal integer without a
/// leading zero or `+` that fits in an int.
fn int_key(key: &str) -> bool {
    let digits = key.strip_prefix('-').unwrap_or(key);
    let canonical = key == "0"
        || (!digits.is_empty()
            && !digits.starts_with('0')
            && digits.bytes().all(|byte| byte.is_ascii_digit()));
    canonical && key.parse::<i64>().is_ok()
}

impl Converter<'_> {
    /// `json_encode(<document>)` or `json_encode(<document>, <flags>)` (P2R-890).
    pub(super) fn json_encode(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.list_arguments(&call.argument_list, node, (1, 2), DOCUMENT)?;
        let flags = match arguments.get(1) {
            Some(flags) => match json_flags(flags) {
                Some(flags) => flags,
                None => {
                    self.refuse(*flags, FLAGS);
                    return None;
                }
            },
            None => 0,
        };
        let document = self.json_document(arguments[0])?;
        Some((
            self.helper_call(
                Helper::PhpJsonEncode,
                vec![
                    RExpr::Raw(format!("&{}", crate::printer::expr(&document, false))),
                    RExpr::Raw(flags.to_string()),
                ],
            ),
            RustType::String,
        ))
    }

    /// An array literal as a `PhpJson` list or map (P2R-890).
    fn json_document(&mut self, expression: &Expression<'_>) -> Option<RExpr> {
        let Expression::Array(array) = unparenthesized(expression) else {
            self.refuse(expression, DOCUMENT);
            return None;
        };
        let keyed = array
            .elements
            .iter()
            .any(|element| matches!(element, ArrayElement::KeyValue(_)));
        let mut items = Vec::new();
        let mut keys: Vec<&str> = Vec::new();
        for element in array.elements.iter() {
            match element {
                ArrayElement::Value(value) if !keyed => {
                    items.push(self.json_value(value.value)?);
                }
                ArrayElement::KeyValue(pair) if keyed => {
                    let key = match unparenthesized(pair.key) {
                        Expression::Literal(Literal::String(text)) => {
                            text.value.and_then(|text| std::str::from_utf8(text).ok())
                        }
                        _ => None,
                    };
                    let Some(key) = key.filter(|key| !int_key(key) && !keys.contains(key)) else {
                        self.refuse(pair.key, DOCUMENT);
                        return None;
                    };
                    keys.push(key);
                    let value = self.json_value(pair.value)?;
                    items.push(RExpr::Raw(format!(
                        "({}.to_owned(), {})",
                        crate::printer::quote(key),
                        crate::printer::expr(&value, false)
                    )));
                }
                _ => {
                    self.refuse(expression, DOCUMENT);
                    return None;
                }
            }
        }
        let kind = if keyed { "Map" } else { "List" };
        let items: Vec<String> = items
            .iter()
            .map(|item| crate::printer::expr(item, false))
            .collect();
        Some(RExpr::Raw(format!(
            "PhpJson::{kind}(vec![{}])",
            items.join(", ")
        )))
    }

    /// A value inside a document: an array literal, null, or a string, int or bool, also one
    /// that may be null (P2R-890).
    fn json_value(&mut self, expression: &Expression<'_>) -> Option<RExpr> {
        match unparenthesized(expression) {
            Expression::Array(_) => return self.json_document(expression),
            Expression::Literal(Literal::Null(_)) => {
                return Some(RExpr::Raw("PhpJson::Null".to_owned()));
            }
            _ => {}
        }
        let (value, ty) = self.expression(expression)?;
        let value = crate::printer::expr(&value, false);
        let text = match &ty {
            RustType::String => format!("PhpJson::Text(({value}).to_string())"),
            RustType::I64 => format!("PhpJson::Int({value})"),
            RustType::Bool => format!("PhpJson::Bool({value})"),
            RustType::Option(inner) => match **inner {
                RustType::String => format!(
                    "({value}).as_ref().map_or(PhpJson::Null, |text| PhpJson::Text(text.to_string()))"
                ),
                RustType::I64 => {
                    format!("({value}).map_or(PhpJson::Null, PhpJson::Int)")
                }
                RustType::Bool => {
                    format!("({value}).map_or(PhpJson::Null, PhpJson::Bool)")
                }
                _ => {
                    self.refuse(expression, DOCUMENT);
                    return None;
                }
            },
            _ => {
                self.refuse(expression, DOCUMENT);
                return None;
            }
        };
        Some(RExpr::Raw(text))
    }
}

/// The bits of `JSON_UNESCAPED_SLASHES` (1), `JSON_PRETTY_PRINT` (2) and
/// `JSON_UNESCAPED_UNICODE` (4) that `flags` names with `|`, or `0`; `None` for anything else.
fn json_flags(flags: &Expression<'_>) -> Option<u8> {
    match unparenthesized(flags) {
        Expression::Literal(Literal::Integer(integer)) if integer.value == Some(0) => Some(0),
        Expression::ConstantAccess(access) => {
            let name = String::from_utf8_lossy(access.name.value());
            match name.trim_start_matches('\\') {
                "JSON_UNESCAPED_SLASHES" => Some(1),
                "JSON_PRETTY_PRINT" => Some(2),
                "JSON_UNESCAPED_UNICODE" => Some(4),
                _ => None,
            }
        }
        Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::BitwiseOr(_)) => {
            Some(json_flags(binary.lhs)? | json_flags(binary.rhs)?)
        }
        _ => None,
    }
}
