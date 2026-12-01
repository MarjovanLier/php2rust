//! `Storage::url()` in a site (P2R-785).

use mago_span::HasSpan;
use mago_syntax::cst::*;

use super::Converter;
use crate::printer::RExpr;
use crate::types::RustType;

impl Converter<'_> {
    /// `Storage::url(<path>)` of P2R-785; `None` when `call` is no call of it.
    pub(super) fn storage_call(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, RustType)>> {
        let named = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"url"));
        let storage =
            self.class_key(call.class).as_deref() == Some(b"illuminate\\support\\facades\\storage");
        if !named || !storage {
            return None;
        }
        const FORM: &str =
            "Storage::url converts only with one string argument in a site (P2R-785)";
        let argument = match call.argument_list.arguments.as_slice() {
            [Argument::Positional(argument)] if argument.ellipsis.is_none() && self.site => {
                argument.value
            }
            _ => {
                self.refuse(node, FORM);
                return Some(None);
            }
        };
        let Some((value, ty)) = self.expression(argument) else {
            self.record_refused(node);
            return Some(None);
        };
        // PHP's string operations read null as the empty text.
        let path = match ty {
            RustType::String => self.borrowed(value, &RustType::String),
            RustType::Option(inner) if *inner == RustType::String => {
                self.waived.push((super::NULL_MARKDOWN, node.span()));
                RExpr::MethodCall(
                    Box::new(RExpr::MethodCall(
                        Box::new(value),
                        "as_deref".to_owned(),
                        Vec::new(),
                    )),
                    "unwrap_or".to_owned(),
                    vec![RExpr::Str(String::new())],
                )
            }
            _ => {
                self.refuse(argument, FORM);
                return Some(None);
            }
        };
        Some(Some((
            RExpr::Call("crate::php2rust::web::storage_url".to_owned(), vec![path]),
            RustType::String,
        )))
    }
}
