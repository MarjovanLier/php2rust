//! The nullsafe operator: `$o?->p` and `$o?->m(args)` as a `map` over the lent value
//! (P2R-234).

use mago_syntax::cst::*;
use mago_syntax::walker::Walker;

use super::Converter;
use crate::names;
use crate::printer::{self, RExpr};
use crate::types::RustType;

impl Converter<'_> {
    /// `$o?->p` or `$o?->m(args)`, where `$o` is a variable, parameter or property read of
    /// type `Option<S>` for a class, or `Option<E>` for `->name` and `->value` of an enum:
    /// `o.as_ref().map(|o| ..)`, or `and_then` when the member is itself an `Option`
    /// (P2R-234). `None` means a problem was recorded.
    pub(super) fn nullsafe(&mut self, node: &Expression<'_>) -> Option<(RExpr, RustType)> {
        let (object, member, arguments) = match node {
            Expression::Access(Access::NullSafeProperty(access)) => {
                (access.object, &access.property, None)
            }
            Expression::Call(Call::NullSafeMethod(call)) => {
                (call.object, &call.method, Some(&call.argument_list))
            }
            _ => return None,
        };
        let refused = |converter: &mut Self, message: &str| {
            converter.refuse_expression(node, message);
            None
        };
        let Some((receiver, ty)) = self.expression(object) else {
            self.record_refused(node);
            return None;
        };
        let RustType::Option(inner) = &ty else {
            return refused(
                self,
                "?-> needs a value that may be null; write -> (P2R-234)",
            );
        };
        // A model's date that may be null holds null, not false (P2R-405).
        if super::nulls::date_or_false(&ty) && !self.carbon_read(object) {
            return refused(self, super::nulls::DATE_NOT_NULL);
        }
        // A call or an earlier `?->` gives a value of its own, which borrows no variable
        // (P2R-830).
        let owned = matches!(
            super::lists::unparenthesized(object),
            Expression::Call(_) | Expression::Access(Access::NullSafeProperty(_))
        ) || self.carbon_read(object);
        let binding = match self.nullsafe_binding(&receiver, inner, arguments, owned) {
            Ok(binding) => binding,
            Err(problem) => return refused(self, problem),
        };
        let ClassLikeMemberSelector::Identifier(name) = member else {
            return refused(self, "a member name must be a plain identifier (P2R-134)");
        };
        let bound = RExpr::Var(binding.clone());
        let (body, member_type) = match (&**inner, arguments) {
            (RustType::Class(class), None) => {
                let Some((field, field_type)) = self.property_type_of(class, name.value) else {
                    self.refuse(node, "this class has no property of that name (P2R-134)");
                    return None;
                };
                let read = RExpr::Field(Box::new(bound), field);
                (copied(read, &field_type), field_type)
            }
            (RustType::Enum(_), None) => {
                let (read, value_type) =
                    self.enum_member(name.value, node, (bound, (**inner).clone()))?;
                (copied(read, &value_type), value_type)
            }
            // A model's date that may be null (P2R-405).
            (RustType::DateTime, Some(list)) => {
                let Expression::Call(Call::NullSafeMethod(call)) = node else {
                    return None;
                };
                self.date_call(&call.method, list, node, bound)?
            }
            // An enum value has the methods of its enum (P2R-155, P2R-830).
            (RustType::Class(class) | RustType::Enum(class), Some(list)) => {
                match self.nullsafe_call(node, class, name.value, list, bound) {
                    Ok(converted) => converted,
                    Err(Some(problem)) => return refused(self, problem),
                    Err(None) => return None,
                }
            }
            _ => {
                return refused(
                    self,
                    "?-> converts only on an object of a class of this file, or ->name and ->value of an enum (P2R-234)",
                );
            }
        };
        // Mago types the read as `T|Optional|null`, which has no Rust form here (P2R-362).
        if matches!(member_type, RustType::Optional(_)) {
            return refused(self, super::optionals::OPTIONAL_USE);
        }
        // An owned `Option` lends its value; a parameter already holds a reference, and a
        // Copy enum is passed by value.
        let lent = inner.is_copy()
            || owned
            || matches!(&receiver, RExpr::Var(name) if self.variables.is_borrowed(name));
        let receiver = if lent {
            receiver
        } else {
            RExpr::Method(Box::new(receiver), "as_ref")
        };
        let (combinator, result) = match member_type {
            RustType::Option(_) => ("and_then", member_type),
            other => ("map", RustType::Option(Box::new(other))),
        };
        let closure = RExpr::Raw(format!("|{binding}| {}", printer::expr(&body, false)));
        Some((
            RExpr::MethodCall(Box::new(receiver), combinator.into(), vec![closure]),
            result,
        ))
    }

    /// The Rust name and type of the property with the PHP name `php` of the class `class`.
    fn property_type_of(&self, class: &str, php: &[u8]) -> Option<(String, RustType)> {
        let index = self.class_named(class)?;
        self.properties(index)
            .find(|f| f.php_name == php)
            .map(|f| (f.rust_name.clone(), f.ty.clone()))
    }

    /// The name the closure of `?->` binds, the snake_case name of the variable or last
    /// property `receiver` reads, or of the type of an `owned` receiver, a call or an
    /// earlier `?->`; or the problem that stops the `?->` (P2R-234, P2R-830).
    fn nullsafe_binding(
        &self,
        receiver: &RExpr,
        inner: &RustType,
        arguments: Option<&ArgumentList<'_>>,
        owned: bool,
    ) -> Result<String, &'static str> {
        let binding = match (receiver, inner) {
            (RExpr::Var(binding) | RExpr::Field(_, binding), _) => binding.clone(),
            (_, RustType::Class(name) | RustType::Enum(name)) if owned => names::rust_name(name)
                .ok_or("?-> needs a type whose name Rust can use (P2R-830)")?,
            // A model's date, read from its stored text (P2R-405).
            (_, RustType::DateTime) if owned => "date".to_owned(),
            _ => {
                return Err(
                    "?-> converts only on a variable, parameter or property read, a call or another ?-> (P2R-234, P2R-830)",
                );
            }
        };
        if self.is_changing(inner) {
            return Err("?-> on a class that changes its objects is not supported (P2R-234)");
        }
        if arguments.is_some_and(|list| reads_rust_name(list, &binding)) {
            return Err(
                "an argument of ?-> cannot read a variable of the name the closure binds (P2R-234)",
            );
        }
        // An argument runs inside the closure, where a call could borrow what the closure
        // borrows. An owned receiver borrows nothing, and the conversion of the arguments
        // stops a call that throws (P2R-830).
        if !owned && arguments.is_some_and(|list| !list.arguments.iter().all(|a| simple(a.value())))
        {
            return Err(
                "an argument of ?-> must be a literal, a constant, a variable or a property read on one (P2R-234)",
            );
        }
        Ok(binding)
    }

    /// The call `bound.m(args)` of the method `method` of the class `class` inside the
    /// closure of `?->`, with its return type. `Err(Some(problem))` is a problem for the
    /// caller to record; `Err(None)` means one was recorded (P2R-234). A class that has a
    /// method that changes its object is a changing class, which the caller refuses.
    fn nullsafe_call(
        &mut self,
        node: &Expression<'_>,
        class: &str,
        method: &[u8],
        list: &ArgumentList<'_>,
        bound: RExpr,
    ) -> Result<(RExpr, RustType), Option<&'static str>> {
        let found = self
            .class_named(class)
            .and_then(|index| Some((index, self.method_index(index, method)?)));
        let Some((index, at)) = found else {
            return Err(Some("this class has no method of that name (P2R-135)"));
        };
        let info = &self.classes[index].methods[at];
        if info.is_static {
            return Err(Some(
                "a static method is called with ::, not through an object (P2R-153)",
            ));
        }
        if info.signature.throws {
            return Err(Some(
                "?-> on a method that throws is not supported (P2R-234)",
            ));
        }
        let signature = info.signature.clone();
        let Some(returns) = signature.returns else {
            return Err(Some("?-> on a void method is not supported (P2R-234)"));
        };
        // The arguments run inside the closure, where the `?` of a call that throws would
        // leave the closure (P2R-830).
        let outer = (self.raise.take(), self.nullsafe_arguments);
        self.nullsafe_arguments = true;
        let arguments = self.arguments(list, &signature.parameters, node);
        (self.raise, self.nullsafe_arguments) = outer;
        let arguments = arguments.ok_or(None)?;
        self.record_trait_use(index, at);
        Ok((
            RExpr::MethodCall(Box::new(bound), signature.rust_name, arguments),
            returns,
        ))
    }
}

/// True for a literal, a constant, a variable, or a property read on one of them.
fn simple(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Parenthesized(inner) => simple(inner.expression),
        Expression::Literal(_) | Expression::ConstantAccess(_) => true,
        Expression::Variable(Variable::Direct(_)) => true,
        Expression::Access(Access::ClassConstant(_)) => true,
        Expression::Access(Access::Property(access)) => simple(access.object),
        _ => false,
    }
}

/// The owned value of `read`, of type `ty`, that the closure gives (P2R-26).
fn copied(read: RExpr, ty: &RustType) -> RExpr {
    match ty {
        _ if ty.is_copy() => read,
        RustType::String if matches!(read, RExpr::Method(_, "name" | "value")) => {
            RExpr::Method(Box::new(read), "to_string")
        }
        _ => RExpr::Method(Box::new(read), "clone"),
    }
}

/// True when an argument in `list` reads or writes a variable whose Rust name is `rust`.
fn reads_rust_name(list: &ArgumentList<'_>, rust: &str) -> bool {
    let mut found = Vec::new();
    for argument in list.arguments.iter() {
        Variables.walk_expression(argument.value(), &mut found);
    }
    found.iter().any(|php| {
        std::str::from_utf8(&php[1..])
            .ok()
            .and_then(names::rust_name)
            .is_some_and(|name| name.trim_start_matches("r#") == rust.trim_start_matches("r#"))
    })
}

/// Collects the name of every plain variable an expression holds.
pub(super) struct Variables;

impl<'ast, 'arena> Walker<'ast, 'arena, Vec<Vec<u8>>> for Variables {
    fn walk_in_direct_variable(
        &self,
        variable: &'ast DirectVariable<'arena>,
        found: &mut Vec<Vec<u8>>,
    ) {
        found.push(variable.name.to_vec());
    }
}
