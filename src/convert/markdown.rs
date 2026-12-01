//! `Str::markdown()` in a site (P2R-900) and the league release it needs (P2R-901).

use mago_span::HasSpan;
use mago_syntax::cst::*;

use super::Converter;
use crate::printer::RExpr;
use crate::types::RustType;

/// The module `php2rust/markdown.rs` of a site crate that calls it (P2R-900).
pub const MODULE: &str = include_str!("helper_code/markdown.rs");

/// The path a converted call names, which also tells the crate to hold the module.
pub const FUNCTION: &str = "crate::php2rust::markdown::markdown";

/// The league/commonmark releases that the fuzz of P2R-900 compares (P2R-901).
const RELEASES: [&str; 2] = ["2.10.7", "2.10.10"];

/// The problem of a site whose `vendor/composer/installed.php` gives another league
/// release than those of `RELEASES`, or none (P2R-901).
pub fn release_problem(installed: Option<&str>) -> Option<String> {
    let version = installed.and_then(|text| {
        let at = text.find("'league/commonmark' => array(")?;
        let rest = &text[at..];
        let key = "'pretty_version' => '";
        let start = rest.find(key)? + key.len();
        let end = rest[start..].find('\'')?;
        Some(rest[start..start + end].to_owned())
    });
    match version {
        Some(version) if RELEASES.contains(&version.as_str()) => None,
        found => Some(format!(
            "Str::markdown converts only with league/commonmark 2.10.7 or 2.10.10, which the fuzz of P2R-900 compares, and the site has {} (P2R-901)",
            found.unwrap_or_else(|| "none".to_owned())
        )),
    }
}

impl Converter<'_> {
    /// `Str::markdown(<value>)` of P2R-900; `None` when `call` is no call of it.
    pub(super) fn markdown_call(
        &mut self,
        call: &StaticMethodCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, RustType)>> {
        let named = matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(b"markdown"));
        if !named || self.class_key(call.class).as_deref() != Some(b"illuminate\\support\\str") {
            return None;
        }
        const FORM: &str =
            "Str::markdown converts only with one string argument in a site (P2R-900)";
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
        // Laravel's `(string)` cast reads null as the empty text.
        let text = match ty {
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
            RExpr::Call(FUNCTION.to_owned(), vec![text]),
            RustType::String,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::release_problem;

    #[test]
    fn only_the_fuzzed_releases_pass() {
        let installed = |version: &str| {
            format!(
                "<?php return array(\n    'versions' => array(\n        'league/commonmark' => array(\n            'pretty_version' => '{version}',\n            'version' => '{version}.0',\n        ),\n    ),\n);\n"
            )
        };
        assert_eq!(release_problem(Some(&installed("2.10.7"))), None);
        assert_eq!(release_problem(Some(&installed("2.10.10"))), None);
        assert!(
            release_problem(Some(&installed("2.10.8")))
                .is_some_and(|problem| problem.contains("the site has 2.10.8"))
        );
        assert!(
            release_problem(Some("<?php return array();"))
                .is_some_and(|problem| problem.contains("the site has none"))
        );
        assert!(release_problem(None).is_some_and(|problem| problem.contains("the site has none")));
    }
}
