//! `match` as the whole value of a `return` or an assignment (P2R-120 to P2R-124), and
//! `?:` as an `if` (P2R-180).

use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;

use super::control::emit;
use super::lists::unparenthesized;
use super::variables;
use super::{Converter, nulls};
use crate::printer::{self, RExpr};
use crate::types::RustType;

/// Writes the opening line, one line per arm one level deeper (conditions joined with
/// ` | `, P2R-157) and the closing line, `};` (P2R-123).
fn push_match(
    open: String,
    arms: Vec<(Vec<String>, String)>,
    depth: usize,
    close: &str,
    body: &mut Vec<String>,
) {
    body.push(open);
    for (pattern, value) in arms {
        body.push(emit(
            depth + 1,
            format!("{} => {value},", pattern.join(" | ")),
        ));
    }
    body.push(emit(depth, close.to_owned()));
}

/// True when an arm of type `ty` converts to `expected`: the same type, a value where an
/// `Option` of it is needed, an int where a float is, or a member value where a union is
/// (P2R-25, P2R-102, P2R-231).
fn fits(ty: &RustType, expected: &RustType) -> bool {
    let inner = expected.inner();
    ty == expected
        || ty == inner
        || (*ty.inner() == RustType::I64 && *inner == RustType::F64)
        || nulls::member_path(ty, expected).is_some()
}

/// An arm whose value has converted, before the `return` or assignment finishes it.
struct Arm<'a, 'arena> {
    /// The conditions, `["1", "2"]` for `1 | 2`, or `["_"]` for `default`.
    pattern: Vec<String>,
    node: &'a Expression<'arena>,
    expr: RExpr,
    ty: RustType,
}

/// A converted `match`: its subject as Rust text and its arms, `_` last.
struct Converted<'a, 'arena> {
    subject: String,
    arms: Vec<Arm<'a, 'arena>>,
}

impl Converter<'_> {
    /// `return match (...) {...}` in a function that returns `returns` (P2R-120).
    pub(super) fn match_return(
        &mut self,
        node: &Match<'_>,
        returns: &RustType,
        depth: usize,
        body: &mut Vec<String>,
    ) {
        let Some(converted) = self.match_arms(node, Some(returns)) else {
            return;
        };
        let mut lines = Vec::new();
        let mut fine = true;
        for arm in converted.arms {
            if let RExpr::Raw(text) = arm.expr {
                lines.push((arm.pattern, text));
                continue;
            }
            if nulls::null_for_plain(&arm.ty, returns) {
                self.refuse(
                    arm.node,
                    "a value that may be null cannot be returned where the return type is not nullable (P2R-106)",
                );
                fine = false;
                continue;
            }
            let rendered = self
                .declared_value(arm.node, arm.expr, &arm.ty, returns)
                .and_then(|expr| self.kept(arm.node, expr, &arm.ty))
                .map(|expr| printer::expr(&nulls::wrapped(expr, &arm.ty, returns), false));
            match rendered {
                Some(text) => lines.push((arm.pattern, text)),
                None => fine = false,
            }
        }
        if fine {
            // A function that throws returns `Ok(..)` (P2R-211).
            let (open, close) = if self.throwing {
                (format!("return Ok(match {} {{", converted.subject), "});")
            } else {
                (format!("return match {} {{", converted.subject), "};")
            };
            push_match(emit(depth, open), lines, depth, close, body);
        }
    }

    /// `$v = match (...) {...}` as a statement (P2R-120). False when `expression` is not
    /// one, so it converts as any other assignment.
    pub(super) fn match_assignment(
        &mut self,
        expression: &Expression<'_>,
        depth: usize,
        body: &mut Vec<String>,
    ) -> bool {
        let Expression::Assignment(assignment) = expression else {
            return false;
        };
        let (
            operator @ (AssignmentOperator::Assign(_) | AssignmentOperator::Concat(_)),
            Expression::Variable(Variable::Direct(variable)),
            Expression::Match(node),
        ) = (
            &assignment.operator,
            assignment.lhs,
            unparenthesized(assignment.rhs),
        )
        else {
            return false;
        };
        if matches!(operator, AssignmentOperator::Concat(_)) {
            self.match_concat(expression, variable, node, depth, body);
            return true;
        }
        // A `null` or `[]` arm takes the variable's type, or the type Mago gives the whole
        // `match` for a new variable (P2R-21, P2R-102).
        let expected = self
            .lookup(variable)
            .and_then(|var| self.variables.ty(var).cloned())
            .or_else(|| self.site_type(node).ok());
        let Some(converted) = self.match_arms(node, expected.as_ref()) else {
            self.record_write(variable);
            return true;
        };
        // The value's type for the write: an `Option` arm makes every arm one (P2R-102). A
        // `throw` arm has no value (P2R-215).
        let valued = || {
            converted
                .arms
                .iter()
                .filter(|arm| !matches!(arm.expr, RExpr::Raw(_)))
        };
        let assigned = valued()
            .map(|arm| &arm.ty)
            .find(|ty| matches!(ty, RustType::Option(_)))
            .or(valued().next().map(|arm| &arm.ty))
            .cloned();
        let Some(assigned) = assigned else {
            // A `match` without arms, which Mago reports (P2R-11).
            self.record_write(variable);
            return true;
        };
        let other = valued().find(|arm| arm.ty != assigned && arm.ty != *assigned.inner());
        if let Some(arm) = other {
            self.record_write(variable);
            self.refuse(
                arm.node,
                "the arms of a match must give one Rust type (P2R-122)",
            );
            return true;
        }
        let Some((var, declares)) = self.write(variable, expression, Some(&assigned)) else {
            return true;
        };
        let target = self.variables.ty(var).cloned();
        // rustc works out the value of a `match` with one arm, so the tool keeps it as for a
        // plain assignment, and a later overflow it proves stops (P2R-50).
        if let ([arm], Some(RustType::I64)) = (converted.arms.as_slice(), &target) {
            self.variables
                .set_value(var, printer::literal_value(&arm.expr));
        }
        let mut lines = Vec::new();
        let mut anchored = false;
        for arm in converted.arms {
            if let RExpr::Raw(text) = arm.expr {
                lines.push((arm.pattern, text));
                continue;
            }
            let Some(stored) = self.stored(arm.node, arm.expr, &arm.ty, expression.span()) else {
                return true;
            };
            let expr = match &target {
                Some(target) => nulls::wrapped(stored, &arm.ty, target),
                None => stored,
            };
            anchored |= printer::anchored(&expr);
            lines.push((arm.pattern, printer::expr(&expr, false)));
        }
        let open = format!("match {} {{", converted.subject);
        let open = if declares {
            // No arm fixes the type, so the `let` names it, as for a literal (P2R-49).
            let pending = self.first_write(var, !anchored, open, true);
            emit(depth, pending)
        } else {
            emit(depth, format!("{} = {open}", self.variables.name_of(var)))
        };
        push_match(open, lines, depth, "};", body);
        true
    }

    /// `$v .= match (...) {...};` on a `String` variable as `v += &match .. {..};`, each arm
    /// an owned `String`. PHP runs the `match` before it joins, as Rust does before it adds
    /// (P2R-581).
    fn match_concat(
        &mut self,
        expression: &Expression<'_>,
        variable: &DirectVariable<'_>,
        node: &Match<'_>,
        depth: usize,
        body: &mut Vec<String>,
    ) {
        let converted = self.match_arms(node, Some(&RustType::String));
        let current = self.variable(variable);
        let (Some(converted), Some((_, current))) = (converted, current) else {
            self.record_write(variable);
            return;
        };
        if current != RustType::String {
            self.record_write(variable);
            let message = if matches!(current, RustType::Option(_)) {
                nulls::NULL_JOINED
            } else {
                "a match after .= converts only on a string variable (P2R-581)"
            };
            self.refuse(expression, message);
            return;
        }
        let mut lines = Vec::new();
        for arm in converted.arms {
            // A `throw` arm (P2R-215).
            if let RExpr::Raw(text) = arm.expr {
                lines.push((arm.pattern, text));
                continue;
            }
            if arm.ty != RustType::String {
                self.record_write(variable);
                self.refuse(
                    arm.node,
                    "the arms of a match after .= must give strings (P2R-581)",
                );
                return;
            }
            let Some(stored) = self.stored(arm.node, arm.expr, &arm.ty, expression.span()) else {
                return;
            };
            lines.push((arm.pattern, printer::expr(&stored, false)));
        }
        let Some((var, _)) = self.write(variable, expression, None) else {
            return;
        };
        let open = format!(
            "{} += &match {} {{",
            self.variables.name_of(var),
            converted.subject
        );
        push_match(emit(depth, open), lines, depth, "};", body);
    }

    /// Converts the subject and the arms, with `expected` as the type of a `null` or `[]`
    /// arm. Each arm is its own path of the flow graph (P2R-124). `None` when a problem is
    /// recorded.
    fn match_arms<'a, 'arena>(
        &mut self,
        node: &'a Match<'arena>,
        expected: Option<&RustType>,
    ) -> Option<Converted<'a, 'arena>> {
        let subject = self.match_subject(node.expression);
        let mut fine = subject.is_some();
        let mut patterns: Vec<String> = Vec::new();
        let mut results: Vec<(Vec<String>, &'a Expression<'arena>, bool)> = Vec::new();
        let mut default: Option<&'a Expression<'arena>> = None;
        for arm in node.arms.iter() {
            match arm {
                MatchArm::Default(arm) if default.is_some() => {
                    self.record_refused(arm.expression);
                    self.refuse(
                        arm,
                        "a match can have one default arm only, and PHP rejects a second (P2R-120)",
                    );
                    fine = false;
                }
                MatchArm::Default(arm) => default = Some(arm.expression),
                MatchArm::Expression(arm) => {
                    let mut alternatives = Vec::new();
                    let mut converted = true;
                    for &condition in arm.conditions.iter() {
                        let pattern = subject
                            .as_ref()
                            .and_then(|(_, ty)| self.match_pattern(condition, ty));
                        match pattern {
                            Some(pattern) if patterns.contains(&pattern) => {
                                self.refuse(
                                    condition,
                                    "this condition has the value of an earlier one, and Rust rejects it as unreachable (P2R-121)",
                                );
                                converted = false;
                            }
                            Some(pattern) => {
                                patterns.push(pattern.clone());
                                alternatives.push(pattern);
                            }
                            None => converted = false,
                        }
                    }
                    fine &= converted;
                    results.push((alternatives, arm.expression, converted));
                }
            }
        }
        let covered = subject.as_ref().map(|(_, ty)| self.covered(ty, &patterns));
        match (default, covered) {
            // The other arms cover every value, so Rust rejects `_` and the default never
            // runs: it is not converted and its reads do not count (P2R-121), nor its
            // calls (P2R-50).
            (Some(result), Some(Ok(()))) => self.dropped_defaults.push(result.span()),
            (Some(result), _) => results.push((vec!["_".to_owned()], result, true)),
            (None, Some(Err(message))) => {
                self.refuse(node, message);
                fine = false;
            }
            (None, _) => {}
        }
        let start = self.variables.flow.current();
        let join = self.variables.flow.block();
        let mut arms = Vec::new();
        for (pattern, result, converted) in results {
            let block = self.variables.flow.block();
            self.variables.flow.edge(start, block);
            self.variables.flow.enter(block);
            if converted && let Expression::Throw(throw) = unparenthesized(result) {
                // Mago types a `throw` as `never`; it leaves, so its arm reaches no join
                // (P2R-215).
                match self.throw_text(throw) {
                    Some(text) => arms.push(Arm {
                        pattern,
                        node: result,
                        expr: RExpr::Raw(text),
                        ty: RustType::Bool,
                    }),
                    None => fine = false,
                }
                continue;
            }
            if !converted {
                // The condition's problem is the one reported for this arm.
                self.record_refused(result);
            } else if self.expression_type(result).is_none() {
                self.refuse_expression(
                    result,
                    "Mago finds this arm unreachable and gives its value no type (P2R-120)",
                );
                fine = false;
            } else if let Some((expr, ty)) = self.value(result, expected) {
                arms.push(Arm {
                    pattern,
                    node: result,
                    expr,
                    ty,
                });
            } else {
                fine = false;
            }
            let end = self.variables.flow.current();
            self.variables.flow.edge(end, join);
        }
        self.variables.flow.enter(join);
        if fine && !arms.is_empty() && arms.iter().all(|arm| matches!(arm.expr, RExpr::Raw(_))) {
            self.refuse(
                node,
                "a match whose every arm throws has no value, and rustc rejects the code around it (P2R-215)",
            );
            fine = false;
        }
        let (subject, _) = subject?;
        fine.then_some(Converted { subject, arms })
    }

    /// `$c ? $a : $b` as `if c { a } else { b }`, with `expected` as the type of the place
    /// it stands in. Each arm is its own path of the flow graph, as an arm of a `match` is
    /// (P2R-180). `None` when a problem is recorded.
    pub(super) fn conditional(
        &mut self,
        node: &Conditional<'_>,
        expected: Option<&RustType>,
    ) -> Option<(RExpr, RustType)> {
        let Some(then) = node.then else {
            self.record_refused(node.condition);
            self.record_refused(node.r#else);
            self.refuse(
                node,
                "the short form ?: tests PHP truthiness and is not supported (P2R-180)",
            );
            return None;
        };
        let parts = [node.condition, then, node.r#else];
        // Mago reads an unparenthesized nested `?:` from the left, where PHP rejects it.
        if let Some(&nested) = parts
            .iter()
            .find(|part| matches!(unparenthesized(part), Expression::Conditional(_)))
        {
            for part in parts {
                self.record_refused(part);
            }
            self.refuse(
                nested,
                "a ?: cannot be the condition or an arm of another ?: (P2R-180)",
            );
            return None;
        }
        // A check against null binds the value for the arm that runs when it is not null,
        // which comes first in Rust; `=== null` swaps the arms (P2R-205).
        let mut checked = [(true, then, node.r#else), (false, node.r#else, then)]
            .into_iter()
            .find_map(|(negated, bound, other)| {
                let found = self.null_checked(node.condition, negated)?;
                variables::mentions(bound, found.0.name).then_some((found, bound, other))
            });
        // `$v ? .. : ..` of a variable that may be null and is a string tests PHP's
        // truthiness: not null, not "" and not "0", and the first arm reads the string
        // (P2R-745).
        let mut truthy = false;
        if checked.is_none()
            && let Expression::Variable(Variable::Direct(variable)) =
                unparenthesized(node.condition)
            && let Some(outer) = self.lookup(variable)
            && self.variables.ty(outer) == Some(&RustType::Option(Box::new(RustType::String)))
            && variables::mentions(then, variable.name)
        {
            checked = Some(((variable, outer, RustType::String), then, node.r#else));
            truthy = true;
        }
        let (then, otherwise) = checked
            .as_ref()
            .map_or((then, node.r#else), |&(_, bound, other)| (bound, other));
        let null_checked = checked.is_some();
        // Where nothing else types the `?:`, a `null` arm beside an arm of type T makes it
        // `?T`, read from Mago's type of that arm (P2R-747).
        let is_null = |arm: &Expression<'_>| {
            matches!(unparenthesized(arm), Expression::Literal(Literal::Null(_)))
        };
        let from_arm = match (expected, is_null(then), is_null(otherwise)) {
            (None, true, false) => Some(otherwise),
            (None, false, true) => Some(then),
            _ => None,
        };
        let nullable = from_arm
            .and_then(|arm| self.site_type(arm).ok())
            .map(|ty| match ty {
                RustType::Option(_) => ty,
                ty => RustType::Option(Box::new(ty)),
            });
        let expected = expected.or(nullable.as_ref());
        // The arms convert even when the condition does not, so their problems are reported.
        let mut binding = None;
        let mut chained: Vec<super::flow::Var> = Vec::new();
        let condition = match checked {
            Some(((variable, outer, inner), ..)) => {
                self.variables.read(outer, variable.span);
                // The check reads the variable without a P2R-34 read (P2R-300).
                if self.refused_capture(outer, variable) {
                    None
                } else {
                    let mut pattern = self.pattern(outer, &inner);
                    if truthy {
                        let name = self.variables.name_of(outer).to_owned();
                        pattern.push_str(&format!(" && !{name}.is_empty() && {name} != \"0\""));
                    }
                    binding = Some((variable, inner));
                    Some(RExpr::Let(pattern))
                }
            }
            // A check against null in the top-level `&&` chain binds the value for the rest of
            // the chain and the first arm, as in an `if` (P2R-749).
            None => match self.chain_condition(node.condition, then) {
                Some(Some((expr, bindings))) => {
                    chained = bindings;
                    Some(expr)
                }
                Some(None) => None,
                None => self.condition(node.condition),
            },
        };
        let start = self.variables.flow.current();
        let join = self.variables.flow.block();
        let mut arms = Vec::new();
        // `is_scalar($v) ? (string) $v : ..` holds only a scalar in its first arm, where
        // nothing can assign `$v` (P2R-233).
        let mut guard = self
            .scalar_checked(node.condition, then)
            .filter(|_| !null_checked);
        for arm in [then, otherwise] {
            let block = self.variables.flow.block();
            self.variables.flow.edge(start, block);
            self.variables.flow.enter(block);
            let bound = binding
                .take()
                .map(|(variable, inner)| self.bind_null(variable, inner));
            self.scalar_guard = guard.take();
            let converted = self.conditional_arm(arm, expected, node.span());
            self.scalar_guard = None;
            // A string arm is lent while the binding it may read still holds (P2R-205). A
            // concatenation is owned, and makes the `?:` owned (P2R-746).
            let converted = match converted {
                Some((expr @ RExpr::Format(..), RustType::String)) => {
                    Some((expr, RustType::String))
                }
                // A call gives its string owned or lent; `String::from` takes either and
                // makes the `?:` owned (P2R-746), as does a checked property's value
                // (P2R-748).
                Some((expr, RustType::String))
                    if (matches!(unparenthesized(arm), Expression::Call(_))
                        || matches!(&expr, RExpr::MethodCall(_, method, _) if method == "expect"))
                        && !self.outlives_arm(&expr) =>
                {
                    Some((
                        RExpr::Call("String::from".to_owned(), vec![expr]),
                        RustType::String,
                    ))
                }
                Some((expr, RustType::String)) => self
                    .lent_arm(arm, expr)
                    .map(|expr| (expr, RustType::String)),
                other => other,
            };
            arms.push(converted);
            self.variables.close_bindings(bound.as_slice());
            // The chain's bindings hold for the first arm only.
            let chain_bound = std::mem::take(&mut chained);
            self.variables.close_bindings(&chain_bound);
            let end = self.variables.flow.current();
            self.variables.flow.edge(end, join);
        }
        self.variables.flow.enter(join);
        let (last, first) = (arms.pop().flatten(), arms.pop().flatten());
        let (condition, (then_expr, ty), (else_expr, else_type)) = (condition?, first?, last?);
        if else_type != ty {
            self.refuse(
                otherwise,
                "the arms of a ?: must give one Rust type (P2R-180)",
            );
            return None;
        }
        // A string that may be null is owned: an arm that reads a place copies it (P2R-747).
        let nullable_string = ty == RustType::Option(Box::new(RustType::String));
        if !ty.is_copy() && ty != RustType::String && !ty.inner().is_struct() && !nullable_string {
            self.refuse(
                node,
                "a ?: of lists, or of lists that may be null, is not supported yet (P2R-180)",
            );
            return None;
        }
        let (then_expr, else_expr) = if nullable_string {
            // A place is copied whether it holds the string or lends it.
            let copied = |expr: RExpr| match expr {
                expr if variables::chain_root(&expr).is_some() => RExpr::MethodCall(
                    Box::new(RExpr::MethodCall(Box::new(expr), "as_deref".into(), vec![])),
                    "map".into(),
                    vec![RExpr::Path("ToOwned::to_owned".to_owned())],
                ),
                // A `string` arm, wrapped where `?string` is due (P2R-102), owned: a place
                // copied, any other string, lent or owned, through `String::from`.
                RExpr::Some(inner) if variables::chain_root(&inner).is_some() => {
                    RExpr::Some(Box::new(RExpr::Method(inner, "to_owned")))
                }
                RExpr::Some(inner) => RExpr::Some(Box::new(RExpr::Call(
                    "String::from".to_owned(),
                    vec![*inner],
                ))),
                expr => expr,
            };
            (copied(then_expr), copied(else_expr))
        } else {
            (then_expr, else_expr)
        };
        let owned = |expr: &RExpr| {
            matches!(expr, RExpr::Format(..))
                || matches!(expr, RExpr::Call(name, _) if name == "String::from")
        };
        let (then_expr, else_expr) = match (owned(&then_expr), owned(&else_expr)) {
            (true, false) => (then_expr, RExpr::Method(Box::new(else_expr), "to_owned")),
            (false, true) => (RExpr::Method(Box::new(then_expr), "to_owned"), else_expr),
            _ => (then_expr, else_expr),
        };
        let expr = RExpr::If(
            Box::new(condition),
            Box::new(then_expr),
            Box::new(else_expr),
        );
        Some((expr, ty))
    }

    /// The condition of a `?:` whose top-level `&&` chain holds a check against null of
    /// P2R-104: a let chain that binds the value where a later operand or the first arm
    /// mentions it, and tests `.is_some()` otherwise, with the bindings it made (P2R-749).
    /// `None` for any other condition, `Some(None)` after a stop.
    fn chain_condition(
        &mut self,
        condition: &Expression<'_>,
        then: &Expression<'_>,
    ) -> Option<Option<(RExpr, Vec<super::flow::Var>)>> {
        let operands = nulls::and_operands(condition);
        if operands.len() < 2
            || !operands
                .iter()
                .any(|operand| self.null_checked(operand, true).is_some())
        {
            return None;
        }
        let mut parts = Vec::new();
        let mut bindings = Vec::new();
        for (at, operand) in operands.iter().enumerate() {
            if let Some((variable, outer, inner)) = self.null_checked(operand, true) {
                self.variables.read(outer, variable.span);
                let read_later = operands[at + 1..]
                    .iter()
                    .any(|later| variables::mentions(later, variable.name))
                    || variables::mentions(then, variable.name);
                if read_later {
                    parts.push(self.pattern(outer, &inner));
                    bindings.push(self.bind_null(variable, inner));
                } else {
                    parts.push(format!("{}.is_some()", self.variables.name_of(outer)));
                }
                continue;
            }
            let Some(expr) = self.condition(operand) else {
                self.variables.close_bindings(&bindings);
                return Some(None);
            };
            let text = printer::expr(&expr, false);
            parts.push(if matches!(expr, RExpr::Binary(_, printer::BinOp::Or, _)) {
                format!("({text})")
            } else {
                text
            });
        }
        Some(Some((RExpr::Let(parts.join(" && ")), bindings)))
    }

    /// An arm of `?:` as a value of `expected` where it converts to it: P2R-25 and P2R-102
    /// apply to it as to a returned value (P2R-180). An object or shape arm is owned,
    /// copied as an assigned one is (P2R-132, P2R-205); `statement` is the span of the
    /// `?:`.
    fn conditional_arm(
        &mut self,
        arm: &Expression<'_>,
        expected: Option<&RustType>,
        statement: Span,
    ) -> Option<(RExpr, RustType)> {
        let (expr, ty) = self.value(arm, expected)?;
        // A member value goes into its variant owned (P2R-231).
        let member = expected.is_some_and(|expected| nulls::member_path(&ty, expected).is_some());
        let expr = if ty.inner().is_struct() || member {
            self.stored(arm, expr, &ty, statement)?
        } else {
            expr
        };
        let Some(expected) = expected else {
            return Some((expr, ty));
        };
        if nulls::null_for_plain(&ty, expected) {
            self.refuse(
                arm,
                "a value that may be null cannot stand where the type is not nullable (P2R-106)",
            );
            return None;
        }
        if !fits(&ty, expected) {
            return Some((expr, ty));
        }
        let expr = self.declared_value(arm, expr, &ty, expected)?;
        Some((nulls::wrapped(expr, &ty, expected), expected.clone()))
    }

    /// A string arm of `?:` as a `&str`, so the `if` lends one as `??` does: a `&str` that
    /// outlives the arm as it is, a variable, or a property read or list element on one,
    /// as `v.as_str()` (P2R-180). Rust drops any other string at the end of the arm, a
    /// call result or a new object included, so it stops.
    fn lent_arm(&mut self, arm: &Expression<'_>, expr: RExpr) -> Option<RExpr> {
        if self.outlives_arm(&expr) {
            Some(expr)
        } else if variables::chain_root(&expr).is_some() {
            Some(RExpr::Method(Box::new(expr), "as_str"))
        } else {
            self.refuse(
                arm,
                "a string arm of ?: must be a literal, a variable, a parameter, or a property read or list element on one of them, because Rust drops any other string at the end of the arm (P2R-180)",
            );
            None
        }
    }

    /// True for a `&str` that outlives the arm of `?:` it stands in: a literal, a
    /// constant, an enum's `name()` or `value()`, a `&str` parameter, or `??` on a variable
    /// or parameter with such a default (P2R-180).
    fn outlives_arm(&self, expr: &RExpr) -> bool {
        match expr {
            RExpr::Str(_) | RExpr::Path(_) | RExpr::Method(_, "name" | "value") => true,
            // It borrows only from literals and the variable it matches (P2R-233).
            RExpr::Variants(_, lends) => *lends,
            RExpr::Var(name) => self.variables.is_borrowed(name),
            RExpr::Ref(inner) => variables::chain_root(inner).is_some(),
            RExpr::Unwrap {
                option, default, ..
            } => {
                let option = match &**option {
                    RExpr::Method(inner, "as_deref") => inner,
                    other => other,
                };
                variables::chain_root(option).is_some() && self.outlives_arm(default)
            }
            _ => false,
        }
    }

    /// The subject as Rust text, with its type. A string compares as `&str` (P2R-122).
    fn match_subject(&mut self, subject: &Expression<'_>) -> Option<(String, RustType)> {
        let (expr, ty) = self.expression(subject)?;
        let problem = match &ty {
            RustType::I64 | RustType::Bool | RustType::String => None,
            RustType::Enum(name) if self.case_paths(name).is_empty() => Some(
                "a match on an enum without cases never runs an arm, and rustc rejects the code around it (P2R-120)",
            ),
            RustType::Enum(_) => None,
            RustType::Option(_) => {
                Some("a value that may be null cannot be the subject of a match (P2R-106)")
            }
            _ => Some("the subject of a match must be an int, bool, string or enum (P2R-120)"),
        };
        if let Some(problem) = problem {
            self.refuse(subject, problem);
            return None;
        }
        let expr = if ty == RustType::String && !self.is_reference(&expr) {
            RExpr::Method(Box::new(expr), "as_str")
        } else {
            expr
        };
        // Nothing else types an int subject of literals only, which Rust makes `i32`
        // (P2R-49).
        let anchor = ty == RustType::I64 && !printer::anchored(&expr);
        Some((printer::expr(&expr, anchor), ty))
    }

    /// The Rust pattern of a condition on a subject of type `subject`: a literal of that
    /// type, or a case of its enum (P2R-120).
    fn match_pattern(&mut self, condition: &Expression<'_>, subject: &RustType) -> Option<String> {
        let int = |expression: &Expression<'_>| match unparenthesized(expression) {
            Expression::Literal(Literal::Integer(integer)) => {
                integer.value.and_then(|v| i64::try_from(v).ok())
            }
            _ => None,
        };
        let pattern = match (unparenthesized(condition), subject) {
            (Expression::UnaryPrefix(unary), RustType::I64)
                if matches!(unary.operator, UnaryPrefixOperator::Negation(_)) =>
            {
                int(unary.operand)
                    .and_then(i64::checked_neg)
                    .map(|value| value.to_string())
            }
            (other, RustType::I64) => int(other).map(|value| value.to_string()),
            (Expression::Literal(Literal::True(_)), RustType::Bool) => Some("true".to_owned()),
            (Expression::Literal(Literal::False(_)), RustType::Bool) => Some("false".to_owned()),
            (Expression::Literal(Literal::String(string)), RustType::String) => {
                // A string escape the tool cannot read records its own problem.
                return self
                    .string_literal(string)
                    .map(|text| printer::quote(&text));
            }
            (Expression::Access(Access::ClassConstant(access)), RustType::Enum(name)) => self
                .enum_case_of(access)
                .filter(|(found, _)| found == name)
                .map(|(found, case)| format!("{found}::{case}")),
            _ => None,
        };
        if pattern.is_none() {
            self.refuse(
                condition,
                "a match condition must be a literal of the subject's type or a case of its enum (P2R-120)",
            );
        }
        pattern
    }

    /// Whether the patterns cover every value of the subject's Rust type, judged from the
    /// type and the enum's declared cases, never from the narrowed type Mago gives the
    /// subject (P2R-121). The error is the problem of a `match` without `default`.
    fn covered(&self, subject: &RustType, patterns: &[String]) -> Result<(), String> {
        let has = |pattern: &str| patterns.iter().any(|p| p == pattern);
        match subject {
            RustType::Bool if has("true") && has("false") => Ok(()),
            RustType::Bool => Err(
                "a match on a bool without default must have both true and false (P2R-121)"
                    .to_owned(),
            ),
            RustType::Enum(name) => match self.case_paths(name).into_iter().find(|path| !has(path))
            {
                None => Ok(()),
                Some(path) => Err(format!(
                    "a match on an enum without default must have every case, and {path} is missing (P2R-121)"
                )),
            },
            _ => Err("a match on an int or string must have a default arm (P2R-121)".to_owned()),
        }
    }
}
