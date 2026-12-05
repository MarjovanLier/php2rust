//! A converted value that goes into a declared Rust type: a return, an argument, a
//! property, an arm, a map value, a shape or model field, a default, a list element or an
//! append (ADR 0024). Each place runs the checks it ran before the module, in the same
//! order, so the table below shows where two places differ.

use mago_span::{HasSpan, Span};
use mago_syntax::cst::Expression;

use super::{Converter, maps, nulls, numbers, unions};
use crate::printer::RExpr;
use crate::types::{RustType, TypeNames};

/// Where a converted value goes.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// A returned value, also an arm of a returned `match`.
    Return,
    Argument,
    /// The value assigned to a property.
    Property,
    /// An arm of `?:` (P2R-180).
    ConditionalArm,
    MapValue,
    /// `int` is true for an int value, by its Rust type or by Mago's type.
    ShapeField {
        int: bool,
    },
    /// A value of a model's `create`; the caller compares its PHP type first (P2R-411).
    ModelField,
    /// A parameter or property default; the caller compares its type first (P2R-140,
    /// P2R-168).
    Default,
    ListElement,
    /// `$x->p[] = v`.
    PropertyAppend,
    /// `$list[] = v`.
    VariableAppend,
}

/// What the value of a place becomes after its checks, for `Converter::placed`.
pub(super) enum Own {
    /// `kept`: owned, and refused where it would copy a changing type (P2R-145).
    Kept,
    /// `stored` in the statement of this span, with a copy mark (P2R-26).
    Stored(Span),
    /// `owned`.
    Owned,
}

impl Place {
    /// True for a place where an int that passes the checks becomes a float (P2R-25): every
    /// place but a list element and an append. A map value and a shape field stop an int
    /// for a float first, because PHP keeps the int there (P2R-241, P2R-202).
    fn widens(self) -> bool {
        !matches!(
            self,
            Self::ListElement | Self::PropertyAppend | Self::VariableAppend
        )
    }

    /// The problem of a value that may be null where `declared` is not nullable
    /// (P2R-106), or `None` for a place that does not check it.
    fn null_message(self) -> Option<&'static str> {
        Some(match self {
            Self::Return => {
                "a value that may be null cannot be returned where the return type is not nullable (P2R-106)"
            }
            Self::Argument => {
                "a value that may be null cannot go to a parameter that is not nullable (P2R-106)"
            }
            Self::Property => {
                "a value that may be null cannot be assigned to a property that is not nullable (P2R-106)"
            }
            Self::ConditionalArm => {
                "a value that may be null cannot stand where the type is not nullable (P2R-106)"
            }
            Self::MapValue => {
                "a value that may be null cannot go into a map of values that cannot be null (P2R-106)"
            }
            Self::ShapeField { .. } | Self::ModelField => {
                "a value that may be null cannot go into a field that cannot be null (P2R-106)"
            }
            Self::Default => return None,
            Self::ListElement | Self::PropertyAppend | Self::VariableAppend => nulls::NULL_ELEMENT,
        })
    }
}

/// The first problem of a value of type `found` at `place`, where `declared` is the
/// place's type, or `None` when it goes there.
pub(super) fn fault(
    found: &RustType,
    declared: &RustType,
    place: Place,
    names: &TypeNames,
) -> Option<&'static str> {
    if let Some(message) = place.null_message()
        && nulls::null_for_plain(found, declared)
    {
        return Some(message);
    }
    match place {
        // PHP does not check a docblock map, so the value keeps the int.
        Place::MapValue
            if *found.inner() == RustType::I64 && *declared.inner() == RustType::F64 =>
        {
            Some("an int cannot go into a map of float, because PHP keeps the int (P2R-241)")
        }
        // PHP does not check a docblock shape, so the field keeps the int.
        Place::ShapeField { int: true } if *declared.inner() == RustType::F64 => Some(
            "an int cannot go into a float field of an array shape, because PHP keeps the int (P2R-202)",
        ),
        Place::ListElement => element_fault(found, declared, names),
        Place::PropertyAppend => {
            if unions::misplaced(found, declared) {
                Some(unions::UNION_PLACE)
            } else if *found == RustType::I64 && *declared == RustType::F64 {
                // P2R-25 would make the int a float, where PHP keeps it.
                Some(
                    "an int appended to a list of float keeps its type in PHP, so it is not supported (P2R-142)",
                )
            } else {
                None
            }
        }
        // Mago may narrow a union value with no binding (P2R-232).
        Place::VariableAppend => unions::misplaced(found, declared).then_some(unions::UNION_PLACE),
        _ => declared_fault(found, declared, names),
    }
}

/// The problem of an element of a list literal whose element type is `declared`: Mago may
/// type the element as `T` where it knows more (P2R-104), and each element goes into the
/// union as a member value (P2R-797).
fn element_fault(found: &RustType, declared: &RustType, names: &TypeNames) -> Option<&'static str> {
    if maps::map_clash(found, declared) {
        return Some(maps::MAP_CLASH);
    }
    if unions::misplaced(found, declared) {
        return Some(unions::UNION_PLACE);
    }
    if let RustType::Union(name) = declared
        && found != declared
        && !names
            .union(name)
            .is_some_and(|members| members.contains(found))
    {
        return Some(unions::UNION_ELEMENT);
    }
    None
}

/// The problem of a value passed to a parameter, returned or assigned where `declared` is
/// the declared type. A list of ints where a list of floats is declared has no conversion,
/// so it stops: Mago accepts it, but a `Vec<i64>` is no `&[f64]`. Nor has an int that may
/// be null.
fn declared_fault(
    found: &RustType,
    declared: &RustType,
    names: &TypeNames,
) -> Option<&'static str> {
    // A value of `T` goes into `Present` as it goes where `T` is declared (P2R-361).
    if let RustType::Optional(inner) = declared
        && !matches!(found, RustType::Optional(_))
    {
        return declared_fault(found, inner, names);
    }
    // Mago accepts a list or a shape where a map is declared (P2R-240).
    if maps::map_clash(found, declared) {
        return Some(maps::MAP_CLASH);
    }
    if ints_for_floats(found.inner(), declared.inner()) {
        return Some("a list of int where a list of float is declared is not supported (P2R-25)");
    }
    // A list literal takes the list of `Option` type it flows into; any other list value
    // has no conversion to it (P2R-102).
    if plain_for_nullable(found.inner(), declared.inner()) {
        return Some(
            "a list of values that cannot be null where a list of values that may be null is declared is not supported (P2R-102)",
        );
    }
    if unions::misplaced(found, declared) {
        return Some(unions::UNION_PLACE);
    }
    // PHP makes a float of the int for a native union type and keeps the int for a
    // docblock one (P2R-231).
    if let RustType::Union(name) = declared.inner()
        && *found.inner() == RustType::I64
        && names.union(name).is_some_and(|members| {
            members.contains(&RustType::F64) && !members.contains(&RustType::I64)
        })
    {
        return Some("an int where a union type has float and no int is not supported (P2R-231)");
    }
    // Mago accepts a shape where a union's map member is declared (P2R-270, P2R-271).
    if let RustType::Union(name) = declared.inner()
        && !matches!(found.inner(), RustType::Union(_))
        && names
            .union(name)
            .is_some_and(|members| !members.contains(found.inner()))
    {
        return Some("this value is no member of the union type it goes into (P2R-231)");
    }
    if *found == RustType::Option(Box::new(RustType::I64)) && *declared.inner() == RustType::F64 {
        return Some("an int that may be null where a float is declared is not supported (P2R-25)");
    }
    None
}

/// The type an int value of `found` widens to at a place of type `declared`: the type
/// inside `Optional` for a value that is not one (P2R-361), without `Option`.
fn widened_to<'t>(found: &RustType, declared: &'t RustType) -> &'t RustType {
    match declared {
        RustType::Optional(inner) if !matches!(found, RustType::Optional(_)) => {
            widened_to(found, inner)
        }
        other => other.inner(),
    }
}

/// True for a list of ints, at any depth and also inside `Option`, where the same list of
/// floats is declared.
fn ints_for_floats(found: &RustType, declared: &RustType) -> bool {
    match (found, declared) {
        (RustType::Vec(found), RustType::Vec(wanted)) => {
            (*found.inner() == RustType::I64 && *wanted.inner() == RustType::F64)
                || ints_for_floats(found.inner(), wanted.inner())
        }
        _ => false,
    }
}

/// True for a list of `T`, at any depth, where a list of `Option<T>` is declared.
fn plain_for_nullable(found: &RustType, declared: &RustType) -> bool {
    match (found, declared) {
        (RustType::Vec(found), RustType::Vec(wanted)) => {
            (matches!(**wanted, RustType::Option(_)) && **found == *wanted.inner())
                || plain_for_nullable(found, wanted)
        }
        _ => false,
    }
}

impl Converter<'_> {
    /// `expr`, of type `found`, checked for `place`, where `declared` is the place's type,
    /// with an int made a float where PHP does so (P2R-25, P2R-102). `None`, with a
    /// problem at `at`, when it does not go there. The caller makes the value owned or
    /// lent and wraps it.
    pub(super) fn checked_for(
        &mut self,
        at: &impl HasSpan,
        expr: RExpr,
        found: &RustType,
        declared: &RustType,
        place: Place,
    ) -> Option<RExpr> {
        if let Some(message) = fault(found, declared, place, &self.type_names) {
            self.refuse(at, message);
            return None;
        }
        Some(if place.widens() {
            numbers::widened(expr, found, widened_to(found, declared))
        } else {
            expr
        })
    }

    /// `expr`, converted from `value` with the type `found`, as the Rust that goes into
    /// `place` of type `declared`: checked, made owned by `own`, and wrapped as `Some(..)`
    /// or a union variant where the place needs one (P2R-102, P2R-231).
    pub(super) fn placed(
        &mut self,
        value: &Expression<'_>,
        expr: RExpr,
        found: &RustType,
        declared: &RustType,
        place: Place,
        own: Own,
    ) -> Option<RExpr> {
        let expr = self.checked_for(value, expr, found, declared, place)?;
        let expr = match own {
            Own::Kept => self.kept(value, expr, found)?,
            Own::Stored(statement) => self.stored(value, expr, found, statement)?,
            Own::Owned => self.owned(expr, found),
        };
        Some(nulls::wrapped(expr, found, declared))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::declared_type;
    use mago_codex::ttype::union::TUnion;
    use mago_codex::ttype::{get_float, get_string};

    fn list(ty: RustType) -> RustType {
        RustType::Vec(Box::new(ty))
    }

    fn option(ty: RustType) -> RustType {
        RustType::Option(Box::new(ty))
    }

    /// The type names with the union `float|string`, and that union's Rust type.
    fn float_or_string() -> (TypeNames, RustType) {
        let names = TypeNames::default();
        let union = TUnion::from_vec(
            get_float()
                .types
                .iter()
                .chain(get_string().types.iter())
                .cloned()
                .collect(),
        );
        let ty = declared_type(&union, &names).expect("float|string is a union enum");
        (names, ty)
    }

    #[test]
    fn each_place_names_itself_for_a_value_that_may_be_null() {
        let names = TypeNames::default();
        let message = |place| fault(&option(RustType::I64), &RustType::I64, place, &names);
        assert!(message(Place::Return).is_some_and(|m| m.contains("cannot be returned")));
        assert!(message(Place::Argument).is_some_and(|m| m.contains("to a parameter")));
        assert!(message(Place::Property).is_some_and(|m| m.contains("to a property")));
        assert!(message(Place::ModelField).is_some_and(|m| m.contains("into a field")));
        assert_eq!(message(Place::ListElement), Some(nulls::NULL_ELEMENT));
        assert_eq!(message(Place::VariableAppend), Some(nulls::NULL_ELEMENT));
        // A default's caller compares its type, so no null check runs there.
        assert_eq!(message(Place::Default), None);
    }

    #[test]
    fn an_int_into_a_float_widens_only_where_php_converts_it() {
        let names = TypeNames::default();
        let int_into_float = |place| fault(&RustType::I64, &RustType::F64, place, &names);
        assert_eq!(int_into_float(Place::Return), None);
        assert_eq!(int_into_float(Place::Property), None);
        assert!(int_into_float(Place::MapValue).is_some_and(|m| m.ends_with("(P2R-241)")));
        assert!(
            fault(
                &RustType::F64,
                &RustType::F64,
                Place::ShapeField { int: true },
                &names
            )
            .is_some_and(|m| m.ends_with("(P2R-202)"))
        );
        assert!(int_into_float(Place::PropertyAppend).is_some_and(|m| m.ends_with("(P2R-142)")));
        // A map compares the types inside `Option`, and an append the types as they are.
        let nullable_float = option(RustType::F64);
        assert!(
            fault(&RustType::I64, &nullable_float, Place::MapValue, &names)
                .is_some_and(|m| m.ends_with("(P2R-241)"))
        );
        assert_eq!(
            fault(
                &RustType::I64,
                &nullable_float,
                Place::PropertyAppend,
                &names
            ),
            None
        );
        // A list literal and an append to a variable run no such check, and Mago's type
        // stops the int first (P2R-22).
        assert_eq!(int_into_float(Place::ListElement), None);
        assert_eq!(int_into_float(Place::VariableAppend), None);
        assert!(Place::Return.widens());
        assert!(!Place::ListElement.widens());
    }

    #[test]
    fn a_value_outside_a_union_stops_by_the_rule_of_its_place() {
        let (names, union) = float_or_string();
        // An int where the union has float and no int.
        assert!(
            fault(&RustType::I64, &union, Place::Return, &names)
                .is_some_and(|m| m.starts_with("an int where a union type"))
        );
        assert_eq!(
            fault(&RustType::I64, &union, Place::ListElement, &names),
            Some(unions::UNION_ELEMENT)
        );
        assert_eq!(
            fault(&RustType::F64, &union, Place::ListElement, &names),
            None
        );
        assert_eq!(
            fault(&RustType::String, &union, Place::Return, &names),
            None
        );
    }

    #[test]
    fn a_list_of_ints_or_of_plain_values_has_no_conversion() {
        let names = TypeNames::default();
        assert!(
            fault(
                &list(RustType::I64),
                &list(RustType::F64),
                Place::Argument,
                &names
            )
            .is_some_and(|m| m.ends_with("(P2R-25)"))
        );
        assert!(
            fault(
                &list(RustType::String),
                &list(option(RustType::String)),
                Place::Default,
                &names
            )
            .is_some_and(|m| m.ends_with("(P2R-102)"))
        );
    }

    #[test]
    fn a_value_widens_inside_optional() {
        let optional = RustType::Optional(Box::new(option(RustType::F64)));
        assert_eq!(widened_to(&RustType::I64, &optional), &RustType::F64);
        assert_eq!(widened_to(&optional, &optional), &optional);
    }
}
