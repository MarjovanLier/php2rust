//! A `mixed` parameter of a static method, typed by the arguments that the input's own
//! calls pass for it (P2R-870).

use std::collections::HashMap;

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::union::TUnion;
use mago_syntax::cst::*;
use mago_syntax::walker::Walker;

use super::Converter;
use super::classes::ARRAY_ACCESS_METHODS;
use super::lists::unparenthesized;

/// A `mixed` parameter: its class key, lowercase method name and position.
pub(super) type Slot = (Vec<u8>, Vec<u8>, usize);

/// A `mixed` parameter with its PHP name without `$`.
type Wanted = (Slot, Vec<u8>);

/// Why a call gives a `mixed` parameter no type. The signature reads it where it would
/// report P2R-22, on the parameter, so a method the tool leaves out reports nothing, and
/// a call of a method whose parameter has no type is refused with a span that contains
/// the argument's, so a problem on the argument would never print (P2R-03).
const SPREAD: &str =
    "a call passes this mixed parameter a spread argument, which gives it no type (P2R-870)";
const MIXED: &str =
    "a call passes this mixed parameter an argument that Mago types mixed (P2R-870)";
const NO_CALL: &str =
    "no call of the input passes this mixed parameter, so it has no type (P2R-870)";

/// Collects the static method calls under a node.
struct StaticCalls;

impl<'ast, 'arena> Walker<'ast, 'arena, Vec<&'ast StaticMethodCall<'arena>>> for StaticCalls {
    fn walk_in_static_method_call(
        &self,
        call: &'ast StaticMethodCall<'arena>,
        found: &mut Vec<&'ast StaticMethodCall<'arena>>,
    ) {
        found.push(call);
    }
}

impl Converter<'_> {
    /// Joins, for each `mixed` parameter of a static method of a class or enum of the
    /// input, the types of the arguments the input's calls pass for it, and records the
    /// joined type, or why there is none, for the method's signature (P2R-870).
    pub(super) fn decide_mixed_parameters(&mut self, program: &Program<'_>) {
        let wanted = self.mixed_slots(program);
        if wanted.is_empty() {
            return;
        }
        let mut joined: Vec<Vec<TAtomic>> = vec![Vec::new(); wanted.len()];
        let mut failed: HashMap<usize, &'static str> = HashMap::new();
        for statement in program.statements.iter() {
            let (name, members) = match statement {
                Statement::Class(declaration) => (&declaration.name, &declaration.members),
                Statement::Enum(declaration) => (&declaration.name, &declaration.members),
                _ => {
                    let mut found = Vec::new();
                    StaticCalls.walk_statement(statement, &mut found);
                    for call in found {
                        self.join_call(call, None, &wanted, (&mut joined, &mut failed));
                    }
                    continue;
                }
            };
            let class = self.name_key(name, name.value);
            for member in members.iter() {
                let ClassLikeMember::Method(method) = member else {
                    continue;
                };
                let MethodBody::Concrete(block) = &method.body else {
                    continue;
                };
                let mut found = Vec::new();
                for inner in block.statements.iter() {
                    StaticCalls.walk_statement(inner, &mut found);
                }
                for call in found {
                    self.join_call(
                        call,
                        Some((&class, method)),
                        &wanted,
                        (&mut joined, &mut failed),
                    );
                }
            }
        }
        for (at, (slot, _)) in wanted.into_iter().enumerate() {
            let atomics = std::mem::take(&mut joined[at]);
            let joined = match failed.get(&at) {
                Some(problem) => Err(*problem),
                None if atomics.is_empty() => Err(NO_CALL),
                None => Ok(TUnion::from_vec(atomics)),
            };
            self.mixed_parameters.insert(slot, joined);
        }
    }

    /// The parameters declared `mixed` of the static methods of the input's classes and
    /// enums.
    fn mixed_slots(&self, program: &Program<'_>) -> Vec<Wanted> {
        let mut wanted = Vec::new();
        for statement in program.statements.iter() {
            let (name, members) = match statement {
                Statement::Class(declaration) => (&declaration.name, &declaration.members),
                Statement::Enum(declaration) => (&declaration.name, &declaration.members),
                _ => continue,
            };
            let class = self.name_key(name, name.value);
            for member in members.iter() {
                let ClassLikeMember::Method(method) = member else {
                    continue;
                };
                let is_static = method
                    .modifiers
                    .iter()
                    .any(|modifier| matches!(modifier, Modifier::Static(_)));
                let Some(meta) = self.codebase.get_method(&class, method.name.value) else {
                    continue;
                };
                if !is_static {
                    continue;
                }
                for (at, (parameter, meta)) in method
                    .parameter_list
                    .parameters
                    .iter()
                    .zip(meta.parameters.iter())
                    .enumerate()
                {
                    if meta
                        .get_type_metadata()
                        .is_some_and(|t| t.type_union.is_mixed())
                    {
                        let slot = (class.clone(), method.name.value.to_ascii_lowercase(), at);
                        let name = parameter.variable.name[1..].to_vec();
                        wanted.push((slot, name));
                    }
                }
            }
        }
        wanted
    }

    /// Adds the type of each argument that `call` passes for a parameter of `wanted` to
    /// that parameter's atomics, or records why it gives none. `context` is the class key
    /// and method around the call, which `self::` names and whose `ArrayAccess` parameters
    /// have K or V.
    fn join_call(
        &self,
        call: &StaticMethodCall<'_>,
        context: Option<(&[u8], &Method<'_>)>,
        wanted: &[Wanted],
        (joined, failed): (&mut [Vec<TAtomic>], &mut HashMap<usize, &'static str>),
    ) {
        let class = match call.class {
            Expression::Identifier(identifier) => self.identifier_key(identifier),
            Expression::Self_(_) | Expression::Static(_) => match context {
                Some((class, _)) => class.to_vec(),
                None => return,
            },
            _ => return,
        };
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return;
        };
        let method = name.value.to_ascii_lowercase();
        for (at, ((owner, called, position), php)) in wanted.iter().enumerate() {
            if *owner != class || *called != method {
                continue;
            }
            let arguments = &call.argument_list.arguments;
            if arguments
                .iter()
                .any(|a| matches!(a, Argument::Positional(p) if p.ellipsis.is_some()))
            {
                failed.entry(at).or_insert(SPREAD);
                continue;
            }
            let value = arguments
                .iter()
                .find_map(|argument| match argument {
                    Argument::Named(named) if named.name.value == php.as_slice() => {
                        Some(named.value)
                    }
                    _ => None,
                })
                .or_else(|| match arguments.get(*position) {
                    Some(Argument::Positional(positional)) => Some(positional.value),
                    _ => None,
                });
            let Some(value) = value else {
                continue;
            };
            match self.argument_union(value, context) {
                Some(union) => joined[at].extend(union.types.iter().cloned()),
                None => {
                    failed.entry(at).or_insert(MIXED);
                }
            }
        }
    }

    /// The type of an argument for a `mixed` parameter: K or V for a read of a parameter of
    /// an `ArrayAccess` method around the call, otherwise Mago's type, `None` for `mixed`.
    fn argument_union(
        &self,
        value: &Expression<'_>,
        context: Option<(&[u8], &Method<'_>)>,
    ) -> Option<TUnion> {
        if let Expression::Variable(Variable::Direct(variable)) = unparenthesized(value)
            && let Some((class, method)) = context
        {
            let name = method.name.value.to_ascii_lowercase();
            let position = method
                .parameter_list
                .parameters
                .iter()
                .position(|parameter| parameter.variable.name == variable.name);
            if ARRAY_ACCESS_METHODS.contains(&name.as_slice())
                && let Some((key, item)) = self.array_access_template(class)
            {
                match position {
                    Some(0) => return Some(key),
                    Some(1) if name == b"offsetset" => return Some(item),
                    _ => {}
                }
            }
        }
        self.expression_type(value)
            .filter(|union| !union.is_mixed())
            .cloned()
    }
}
