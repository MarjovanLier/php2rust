//! `\BladeViews\mail_send()`, which a lowered mailable's `send()` calls, and the other
//! forms of `Mail` that stop (P2R-918).

use mago_syntax::cst::*;

use super::Converter;
use super::lists::unparenthesized;
use crate::printer::{self, RExpr};
use crate::types::RustType;

/// The problem of a `Mail` call outside P2R-918.
pub(super) const MAIL: &str = "Mail converts only as the statement Mail::to(<address>)->send(new <Mailable>(..)) of P2R-917 (P2R-918)";

/// The facade's resolved, lowercase name.
const FACADE: &[u8] = b"illuminate\\support\\facades\\mail";

/// The function a lowered mailable calls.
const SEND: &[u8] = b"bladeviews\\mail_send";

/// The symfony/mime releases whose messages P2R-918 measures: 7.4.24 against the demo, and
/// 8.1.10 by a diff of its sources, whose writers differ only for a display name `0`
/// (P2R-60).
const RELEASES: [&str; 2] = ["v7.4.24", "v8.1.10"];

/// The problem of a site whose `vendor/composer/installed.php` gives another symfony/mime
/// release than those of `RELEASES`, or none (P2R-918).
pub fn release_problem(installed: Option<&str>) -> Option<String> {
    let version = installed.and_then(|text| {
        let at = text.find("'symfony/mime' => array(")?;
        let rest = &text[at..];
        let key = "'pretty_version' => '";
        let start = rest.find(key)? + key.len();
        let end = rest[start..].find('\'')?;
        Some(rest[start..start + end].to_owned())
    });
    match version {
        Some(version) if RELEASES.contains(&version.as_str()) => None,
        found => Some(format!(
            "Mail converts only with symfony/mime v7.4.24 or v8.1.10, whose messages P2R-918 measures, and the site has {} (P2R-918)",
            found.unwrap_or_else(|| "none".to_owned())
        )),
    }
}

impl Converter<'_> {
    /// True for a static call of the `Mail` facade, which the lowering of P2R-918 leaves
    /// only outside its form.
    pub(super) fn mail_facade(&self, call: &StaticMethodCall<'_>) -> bool {
        matches!(call.class, Expression::Identifier(class) if self.identifier_key(class) == FACADE)
    }

    /// True for `\BladeViews\mail_send(..)` in a site, which throws (P2R-918).
    pub(super) fn mail_send_call(&self, call: &FunctionCall<'_>) -> bool {
        self.site
            && matches!(unparenthesized(call.function), Expression::Identifier(name)
                if self.identifier_key(name) == SEND)
    }

    /// `\BladeViews\mail_send(<to>, <subject>, [<reply-to>, ..], <html>)`: `None` for
    /// another call, else the send through the mail module, which throws Symfony's
    /// exception as a `PhpException`.
    pub(super) fn mail_send(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<Option<(RExpr, Option<RustType>)>> {
        if !self.mail_send_call(call) {
            return None;
        }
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
        let Some([to, subject, Expression::Array(reply_to), html]) = arguments.as_deref() else {
            self.refuse_expression(node, MAIL);
            return Some(None);
        };
        let mut text = |expression: &Expression<'_>| -> Option<String> {
            let (value, ty) = self.expression(expression)?;
            if ty != RustType::String {
                self.refuse_expression(expression, MAIL);
                return None;
            }
            Some(printer::expr(&value, false))
        };
        let to = text(to);
        let subject = text(subject);
        let html = text(html);
        let mut replies = Vec::new();
        for element in reply_to.elements.iter() {
            let ArrayElement::Value(item) = element else {
                self.refuse_expression(node, MAIL);
                return Some(None);
            };
            replies.push(text(item.value));
        }
        let (Some(to), Some(subject), Some(html)) = (to, subject, html) else {
            return Some(None);
        };
        let replies: Option<Vec<String>> = replies
            .into_iter()
            .map(|reply| reply.map(|reply| format!("({reply}).to_string()")))
            .collect();
        let replies = replies?;
        self.uses_exceptions = true;
        self.mail_exceptions = true;
        let send = RExpr::Raw(format!(
            "{}send({}Mail {{ to: &({to}).to_string(), subject: &({subject}).to_string(), reply_to: &[{}], html: &({html}).to_string() }}).map_err(|(class, message)| PhpException::new(class, &message, 0))",
            super::app::MAIL_MODULE,
            super::app::MAIL_MODULE,
            replies.join(", ")
        ));
        Some(self.raised(node, send, true).map(|send| (send, None)))
    }
}

#[cfg(test)]
mod tests {
    use super::release_problem;

    #[test]
    fn only_the_measured_releases_pass() {
        let installed = |version: &str| {
            format!(
                "<?php return array(\n    'versions' => array(\n        'symfony/mime' => array(\n            'pretty_version' => '{version}',\n        ),\n    ),\n);\n"
            )
        };
        assert_eq!(release_problem(Some(&installed("v7.4.24"))), None);
        assert_eq!(release_problem(Some(&installed("v8.1.10"))), None);
        assert!(
            release_problem(Some(&installed("v7.4.25")))
                .is_some_and(|problem| problem.contains("the site has v7.4.25"))
        );
        assert!(release_problem(None).is_some_and(|problem| problem.contains("the site has none")));
    }
}
