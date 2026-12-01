//! The types of the props of a site's components, from Mago's types of the arguments at
//! each call of a lowered view (P2R-762).

use mago_codex::ttype::TType;
use mago_codex::ttype::union::TUnion;
use mago_names::ResolvedNames;
use mago_syntax::cst::*;
use mago_syntax::walker::Walker;

use super::Analysed;

/// The calls of the lowered views' functions, by the function's lowercase name and the
/// argument's name, with the type of each argument at each call.
type Found = Vec<(String, String, TUnion)>;

/// What the walk reads and what it finds.
struct Context<'a, 'c> {
    names: &'a ResolvedNames<'a>,
    analysed: &'a Analysed<'c>,
    found: Found,
}

struct Calls;

impl<'ast, 'arena> Walker<'ast, 'arena, Context<'_, '_>> for Calls {
    fn walk_in_function_call(
        &self,
        call: &'ast FunctionCall<'arena>,
        context: &mut Context<'_, '_>,
    ) {
        let Expression::Identifier(name) = call.function else {
            return;
        };
        let resolved = context.names.resolve(name).unwrap_or(name.value());
        let function = String::from_utf8_lossy(resolved).to_ascii_lowercase();
        if !function.starts_with("bladeviews\\view_") {
            return;
        }
        for argument in call.argument_list.arguments.iter() {
            let Argument::Named(argument) = argument else {
                continue;
            };
            let Some(ty) = context
                .analysed
                .artifacts
                .get_expression_type(&argument.value)
            else {
                continue;
            };
            let mut ty = ty.clone();
            ty.widen_literals();
            let parameter = String::from_utf8_lossy(argument.name.value).into_owned();
            context.found.push((function.clone(), parameter, ty));
        }
    }
}

/// Each prop's type at each call, as `<function>\t<prop>\t<type>` lines, the type as Mago
/// writes it in a docblock.
pub(super) fn argument_types(
    programs: &[&Program<'_>],
    resolved: &[ResolvedNames<'_>],
    analysed: &[Analysed<'_>],
) -> String {
    let mut found = Found::new();
    for ((program, names), analysed) in programs.iter().zip(resolved).zip(analysed) {
        // A view, or a controller lowered to call one (P2R-782).
        let calls_views = analysed
            .source
            .contents
            .windows(b"\\BladeViews\\view_".len())
            .any(|window| window == b"\\BladeViews\\view_");
        if !analysed.source.name.ends_with(b".blade.php") && !calls_views {
            continue;
        }
        let mut context = Context {
            names,
            analysed,
            found: Vec::new(),
        };
        Calls.walk_program(program, &mut context);
        found.extend(context.found);
    }
    found
        .iter()
        .map(|(function, parameter, ty)| format!("{function}\t{parameter}\t{}\n", ty.get_id()))
        .collect()
}
