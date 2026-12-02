//! A site's controller method that a web route names and that returns a view, lowered in
//! its file the way a view is lowered (ADR 0018 decision 5, P2R-780 to P2R-782): the
//! request becomes its parameter, the return type `string`, and the `return` calls the
//! view's function with each data key as a named argument. Every piece kept from the file
//! keeps its offset in a map, so a stop prints the controller's own line and column.

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file;
use mago_syntax::walker::Walker;

use super::ViewMap;

/// The message of a method outside the form of P2R-781.
pub const FORM: &str = "a page of a controller converts only as one return of view('<name>', compact(..)) or view('<name>', ['<key>' => ..]), or as returns of redirect()->route('<name>') (P2R-781, P2R-903)";

/// A call of a view: its name, the keys it passes and the call's offset in the source.
pub type ViewCall = (String, Vec<String>, usize);

/// A lowered controller: its source, the map of the pieces it keeps, its view calls, and
/// its text answers.
pub struct Lowered {
    pub php: String,
    pub map: ViewMap,
    pub calls: Vec<ViewCall>,
    pub answers: Vec<TextAnswer>,
    /// Each routed method that answers with a redirect, as (class, method) in lower case
    /// (P2R-903).
    pub redirects: Vec<(String, String)>,
}

/// A routed method that returns `response(<text>, status: <n>, headers: [..])`: its
/// class's full name and its name in lower case, the status, and each header with its
/// value (P2R-792).
pub type TextAnswer = (String, String, u16, Vec<(String, String)>);

/// What a routed method returns (P2R-781, P2R-792).
enum Returned {
    View(ViewCall),
    Text(u16, Vec<(String, String)>),
    /// A method that answers with Laravel's `RedirectResponse` (P2R-903).
    Redirect,
}

/// The pieces of the source that a replacement copies: (offset in the text, offset in the
/// source, length).
type Copied = Vec<(usize, usize, usize)>;

/// A link of a redirect that flashes: the helper that lowers it, its key and value, and
/// whether it starts a `withErrors` bag (P2R-903, P2R-907).
type Link<'n, 'a> = (
    &'static str,
    Option<(&'n Expression<'a>, &'n Expression<'a>)>,
    bool,
);

/// The lowering of `redirect()->route('<name>')` with any number of `->with('<key>',
/// <value>)` after it: the URL of the route, through `\BladeViews\flash_with` for each
/// `with`, which flashes its value; with the pieces of the source it copies (P2R-903).
fn redirect_form(value: &Expression<'_>, source: &str) -> Option<(String, Copied)> {
    let named = |selector: &ClassLikeMemberSelector<'_>, name: &[u8]| {
        matches!(selector, ClassLikeMemberSelector::Identifier(method)
            if method.value.eq_ignore_ascii_case(name))
    };
    // The links that flash, outermost first: a `with` pair, `withInput()` (no pair), and
    // each pair of a `withErrors([..])`, whose first pair starts its bag (P2R-907).
    let mut withs: Vec<Link<'_, '_>> = Vec::new();
    let mut at = value;
    let route = loop {
        let Expression::Call(Call::Method(call)) = at else {
            return None;
        };
        if named(&call.method, b"with") {
            let arguments = positional(&call.argument_list)?;
            let [key, flashed] = arguments.as_slice() else {
                return None;
            };
            literal(key)?;
            withs.push(("flash_with", Some((*key, *flashed)), false));
            at = call.object;
        } else if named(&call.method, b"withinput") {
            if !call.argument_list.arguments.is_empty() {
                return None;
            }
            withs.push(("flash_input", None, false));
            at = call.object;
        } else if named(&call.method, b"witherrors") {
            let arguments = positional(&call.argument_list)?;
            let [Expression::Array(errors)] = arguments.as_slice() else {
                return None;
            };
            let pairs: Vec<(&Expression<'_>, &Expression<'_>)> = errors
                .elements
                .iter()
                .map(|element| match element {
                    ArrayElement::KeyValue(pair) => {
                        literal(pair.key)?;
                        Some((pair.key, pair.value))
                    }
                    _ => None,
                })
                .collect::<Option<_>>()?;
            if pairs.is_empty() {
                return None;
            }
            // Outermost first, so the call's last pair comes first here.
            for (at_pair, pair) in pairs.iter().enumerate().rev() {
                withs.push(("flash_error", Some(*pair), at_pair == 0));
            }
            at = call.object;
        } else if named(&call.method, b"route") {
            break call;
        } else {
            return None;
        }
    };
    let arguments = positional(&route.argument_list)?;
    let [name] = arguments.as_slice() else {
        return None;
    };
    let name = *name;
    literal(name)?;
    let Expression::Call(Call::Function(redirect)) = route.object else {
        return None;
    };
    let Expression::Identifier(function) = redirect.function else {
        return None;
    };
    let written = function.value();
    let global = written.eq_ignore_ascii_case(b"redirect")
        || written
            .strip_prefix(b"\\")
            .is_some_and(|rest| rest.eq_ignore_ascii_case(b"redirect"));
    if !global || !redirect.argument_list.arguments.is_empty() {
        return None;
    }
    let mut copied = Vec::new();
    let mut text = String::new();
    let mut copy = |text: &mut String, expression: &Expression<'_>| {
        let span = expression.span();
        let (start, end) = (span.start.offset as usize, span.end.offset as usize);
        copied.push((text.len(), start, end - start));
        text.push_str(&source[start..end]);
    };
    for (function, ..) in &withs {
        text.push_str("\\BladeViews\\");
        text.push_str(function);
        text.push('(');
    }
    text.push_str("\\route(");
    copy(&mut text, name);
    text.push(')');
    for (function, pair, first) in withs.iter().rev() {
        if let Some((key, flashed)) = pair {
            text.push_str(", ");
            copy(&mut text, key);
            text.push_str(", ");
            copy(&mut text, flashed);
        }
        if *function == "flash_error" {
            text.push_str(if *first { ", true" } else { ", false" });
        }
        text.push(')');
    }
    Some((text, copied))
}

/// The positional arguments of `list`, `None` with a named or unpacked one.
fn positional<'l, 'a>(list: &'l ArgumentList<'a>) -> Option<Vec<&'l Expression<'a>>> {
    list.arguments
        .iter()
        .map(|argument| match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                Some(positional.value)
            }
            _ => None,
        })
        .collect()
}

/// Finds each `return` of a method's body, also inside blocks.
struct Returns;

impl<'ast, 'arena> Walker<'ast, 'arena, Vec<&'ast Return<'arena>>> for Returns {
    fn walk_in_return(
        &self,
        statement: &'ast Return<'arena>,
        found: &mut Vec<&'ast Return<'arena>>,
    ) {
        found.push(statement);
    }
}

/// What a method's body holds of `Validator::make(..)` and `->fails()` (P2R-908).
#[derive(Default)]
struct Checks<'ast, 'arena> {
    /// Each assignment, which may give a `Validator::make` to a variable.
    assignments: Vec<&'ast Assignment<'arena>>,
    /// Each `->fails()` without arguments.
    fails: Vec<&'ast MethodCall<'arena>>,
    /// Each method call (P2R-911).
    calls: Vec<&'ast MethodCall<'arena>>,
    /// Each static call.
    statics: Vec<&'ast StaticMethodCall<'arena>>,
    /// Each variable by name.
    variables: Vec<&'ast DirectVariable<'arena>>,
}

/// Collects a method's `Checks`.
struct CheckWalker;

impl<'ast, 'arena> Walker<'ast, 'arena, Checks<'ast, 'arena>> for CheckWalker {
    fn walk_in_assignment(&self, node: &'ast Assignment<'arena>, found: &mut Checks<'ast, 'arena>) {
        found.assignments.push(node);
    }

    fn walk_in_method_call(
        &self,
        node: &'ast MethodCall<'arena>,
        found: &mut Checks<'ast, 'arena>,
    ) {
        found.calls.push(node);
        if matches!(&node.method, ClassLikeMemberSelector::Identifier(name)
            if name.value.eq_ignore_ascii_case(b"fails"))
            && node.argument_list.arguments.is_empty()
        {
            found.fails.push(node);
        }
    }

    fn walk_in_static_method_call(
        &self,
        node: &'ast StaticMethodCall<'arena>,
        found: &mut Checks<'ast, 'arena>,
    ) {
        found.statics.push(node);
    }

    fn walk_in_direct_variable(
        &self,
        node: &'ast DirectVariable<'arena>,
        found: &mut Checks<'ast, 'arena>,
    ) {
        found.variables.push(node);
    }
}

/// The pieces that lower each `Validator::make(<data>, <rules>)` of a method to
/// `\BladeViews\validator_fails(<data>, <rules>)`: the call with `->fails()` after it, or a
/// variable that takes the call once and is read only by `->fails()`, which then reads the
/// variable; `None` for any other use (P2R-908).
fn check_pieces(
    method: &Method<'_>,
    source: &str,
    resolve: &dyn Fn(&[u8]) -> String,
) -> Option<Vec<Piece>> {
    let mut found = Checks::default();
    CheckWalker.walk_method(method, &mut found);
    let makes: Vec<&StaticMethodCall<'_>> = found
        .statics
        .iter()
        .copied()
        .filter(|call| {
            matches!(call.class, Expression::Identifier(name)
                if resolve(name.value()) == "illuminate\\support\\facades\\validator")
                && matches!(&call.method, ClassLikeMemberSelector::Identifier(name)
                    if name.value.eq_ignore_ascii_case(b"make"))
        })
        .collect();
    let span_of = |span: mago_span::Span| (span.start.offset as usize, span.end.offset as usize);
    let lowered = |call: &StaticMethodCall<'_>| -> Option<(String, Copied)> {
        let arguments = positional(&call.argument_list)?;
        let [data, rules] = arguments.as_slice() else {
            return None;
        };
        let mut text = "\\BladeViews\\validator_fails(".to_owned();
        let mut copied = Vec::new();
        for (at, argument) in [data, rules].into_iter().enumerate() {
            if at > 0 {
                text.push_str(", ");
            }
            let (start, end) = span_of(argument.span());
            copied.push((text.len(), start, end - start));
            text.push_str(&source[start..end]);
        }
        text.push(')');
        Some((text, copied))
    };
    let mut pieces = Vec::new();
    for make in makes {
        let span = span_of(make.span());
        // `Validator::make(..)->fails()`.
        if let Some(fails) = found
            .fails
            .iter()
            .find(|fails| span_of(fails.object.span()) == span)
        {
            let (text, copied) = lowered(make)?;
            let (start, end) = span_of(fails.span());
            pieces.push(Piece {
                start,
                end,
                text,
                copied,
            });
            continue;
        }
        // `$v = Validator::make(..);` with `$v->fails()` as the variable's only read.
        let assignment = found.assignments.iter().find(|assignment| {
            span_of(assignment.rhs.span()) == span
                && matches!(assignment.operator, AssignmentOperator::Assign(_))
        })?;
        let Expression::Variable(Variable::Direct(variable)) = assignment.lhs else {
            return None;
        };
        let name = variable.name;
        let reads = found
            .variables
            .iter()
            .filter(|other| other.name == name && !std::ptr::eq(**other, variable));
        let objects: Vec<&&MethodCall<'_>> = found
            .fails
            .iter()
            .filter(|fails| matches!(fails.object, Expression::Variable(Variable::Direct(read)) if read.name == name))
            .collect();
        if reads.count() != objects.len()
            || found
                .assignments
                .iter()
                .filter(|other| matches!(other.lhs, Expression::Variable(Variable::Direct(written)) if written.name == name))
                .count()
                != 1
        {
            return None;
        }
        let (text, copied) = lowered(make)?;
        let (start, end) = span;
        pieces.push(Piece {
            start,
            end,
            text,
            copied,
        });
        for fails in objects {
            let (start, end) = span_of(fails.span());
            pieces.push(Piece {
                start,
                end,
                text: String::from_utf8_lossy(name).into_owned(),
                copied: Vec::new(),
            });
        }
    }
    Some(pieces)
}

/// The pieces that lower each `Mail::to(<address>)->send(new <C>(..))` of a method, with
/// `<C>` one of `mailables` that lowered (P2R-917), to `(new <C>(..))->send(<address>,
/// $request)`, which sends with the request its view reads (P2R-918); any other `Mail` call
/// stays as it is, and its own conversion names it.
fn mail_pieces(
    method: &Method<'_>,
    source: &str,
    resolve: &dyn Fn(&[u8]) -> String,
    mailables: &[String],
) -> Vec<Piece> {
    let mut found = Checks::default();
    CheckWalker.walk_method(method, &mut found);
    let span_of = |span: mago_span::Span| (span.start.offset as usize, span.end.offset as usize);
    let mut pieces = Vec::new();
    for send in &found.calls {
        let named = |selector: &ClassLikeMemberSelector<'_>, name: &[u8]| matches!(selector, ClassLikeMemberSelector::Identifier(found) if found.value.eq_ignore_ascii_case(name));
        let Expression::Call(Call::StaticMethod(to)) = send.object else {
            continue;
        };
        let facade = matches!(to.class, Expression::Identifier(name)
            if resolve(name.value()) == "illuminate\\support\\facades\\mail");
        if !facade || !named(&send.method, b"send") || !named(&to.method, b"to") {
            continue;
        }
        let (Some(to_arguments), Some(send_arguments)) = (
            positional(&to.argument_list),
            positional(&send.argument_list),
        ) else {
            continue;
        };
        let ([address], [mailable]) = (to_arguments.as_slice(), send_arguments.as_slice()) else {
            continue;
        };
        let lowered = matches!(mailable, Expression::Instantiation(new)
            if matches!(new.class, Expression::Identifier(class)
                if mailables.contains(&resolve(class.value()))));
        if !lowered {
            continue;
        }
        let mut text = "(".to_owned();
        let mut copied = Vec::new();
        let (start, end) = span_of(mailable.span());
        copied.push((text.len(), start, end - start));
        text.push_str(&source[start..end]);
        text.push_str(")->send(");
        let (start, end) = span_of(address.span());
        copied.push((text.len(), start, end - start));
        text.push_str(&source[start..end]);
        text.push_str(", $request)");
        let (start, end) = span_of(send.span());
        pieces.push(Piece {
            start,
            end,
            text,
            copied,
        });
    }
    pieces
}

/// The pieces that lower `$v = $request->validate([<rules>]);` whose `$v` only
/// `->create($v)` reads: the assignment keeps the call alone, and the argument becomes the
/// map of each rule's key to the typed read its rules fix, `$request->string('<key>')
/// ->toString()`, or null for an empty nullable key; `None` for any other use (P2R-911).
fn validated_pieces(method: &Method<'_>) -> Option<Vec<Piece>> {
    let mut found = Checks::default();
    CheckWalker.walk_method(method, &mut found);
    let span_of = |span: mago_span::Span| (span.start.offset as usize, span.end.offset as usize);
    let is_request = |expression: &Expression<'_>| matches!(expression, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$request");
    let mut pieces = Vec::new();
    for assignment in &found.assignments {
        let Expression::Call(Call::Method(validate)) = assignment.rhs else {
            continue;
        };
        let named = matches!(&validate.method, ClassLikeMemberSelector::Identifier(name)
            if name.value.eq_ignore_ascii_case(b"validate"));
        if !named || !is_request(validate.object) {
            continue;
        }
        let Expression::Variable(Variable::Direct(variable)) = assignment.lhs else {
            return None;
        };
        if !matches!(assignment.operator, AssignmentOperator::Assign(_)) {
            return None;
        }
        // The rules' keys, each with the typed read that its rules fix.
        let arguments = positional(&validate.argument_list)?;
        let [Expression::Array(rules)] = arguments.as_slice() else {
            return None;
        };
        // A key whose rules fix no string type, or rules outside P2R-905, are not lowered:
        // the call's own stop or P2R-20's names the problem.
        let entries = (|| {
            let mut entries = Vec::new();
            for element in rules.elements.iter() {
                let ArrayElement::KeyValue(pair) = element else {
                    return None;
                };
                let key = literal(pair.key)?;
                let names: Vec<String> = match pair.value {
                    Expression::Array(list) => list
                        .elements
                        .iter()
                        .map(|element| match element {
                            ArrayElement::Value(value) => literal(value.value),
                            _ => None,
                        })
                        .collect::<Option<_>>()?,
                    other => literal(other)?.split('|').map(str::to_owned).collect(),
                };
                let typed = names
                    .iter()
                    .any(|name| name == "string" || name == "email" || name.starts_with("in:"));
                if !typed {
                    return None;
                }
                let quoted = format!("'{}'", key.replace('\\', "\\\\").replace('\'', "\\'"));
                let read = format!("$request->string({quoted})->toString()");
                let value = if names.iter().any(|name| name == "nullable") {
                    format!("($request->filled({quoted}) ? {read} : null)")
                } else {
                    read
                };
                entries.push(format!("{quoted} => {value}"));
            }
            Some(entries)
        })();
        let Some(entries) = entries else {
            continue;
        };
        let name = variable.name;
        let reads: Vec<&&DirectVariable<'_>> = found
            .variables
            .iter()
            .filter(|other| other.name == name && !std::ptr::eq(**other, variable))
            .collect();
        let creates: Vec<&&MethodCall<'_>> = found
            .calls
            .iter()
            .filter(|call| {
                matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
                    if method.value.eq_ignore_ascii_case(b"create"))
                    && matches!(positional(&call.argument_list).as_deref(),
                        Some([Expression::Variable(Variable::Direct(read))]) if read.name == name)
            })
            .collect();
        if reads.len() != creates.len()
            || found
                .assignments
                .iter()
                .filter(|other| matches!(other.lhs, Expression::Variable(Variable::Direct(written)) if written.name == name))
                .count()
                != 1
        {
            return None;
        }
        // `$v = ` goes, and the call stays as the statement.
        let (start, _) = span_of(assignment.span());
        let (end, _) = span_of(validate.span());
        pieces.push(Piece {
            start,
            end,
            text: String::new(),
            copied: Vec::new(),
        });
        let record = format!("[{}]", entries.join(", "));
        for read in reads {
            let (start, end) = span_of(read.span());
            pieces.push(Piece {
                start,
                end,
                text: record.clone(),
                copied: Vec::new(),
            });
        }
    }
    Some(pieces)
}

/// One replacement of the source: the span it replaces and the text that takes its place,
/// with the pieces of the text copied from the source (offset in the text, offset in the
/// source, length).
struct Piece {
    start: usize,
    end: usize,
    text: String,
    copied: Vec<(usize, usize, usize)>,
}

/// A local scope of P2R-474: the model's full name and the scope's name after `scope`, both
/// in lower case, and the links that replace a call of it.
pub type Scope = (String, String, String);

/// The local scopes of the models in `sources` (P2R-474). A scope that holds `now()` is
/// left out when a file declares a function `now`, which PHP could resolve the call to.
pub fn scopes(sources: &[&str]) -> Vec<Scope> {
    let mut found = Vec::new();
    let mut own_now = false;
    for source in sources {
        let file = File::ephemeral(
            Cow::Borrowed(b"model.php"),
            Cow::Owned(source.as_bytes().to_vec()),
        );
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        if !program.errors.is_empty() {
            continue;
        }
        let names = NameResolver::new(&arena).resolve(program);
        let mut statements: Vec<&Statement<'_>> = program.statements.iter().collect();
        let mut space = String::new();
        let mut at = 0;
        while at < statements.len() {
            match statements[at] {
                Statement::Namespace(namespace) => {
                    space = namespace
                        .name
                        .as_ref()
                        .map(|name| {
                            format!(
                                "{}\\",
                                String::from_utf8_lossy(name.value()).to_ascii_lowercase()
                            )
                        })
                        .unwrap_or_default();
                    statements.extend(namespace.statements().iter());
                }
                Statement::Function(function) => {
                    own_now |= function.name.value.eq_ignore_ascii_case(b"now");
                }
                Statement::Class(class) => {
                    let full = format!(
                        "{space}{}",
                        String::from_utf8_lossy(class.name.value).to_ascii_lowercase()
                    );
                    for member in class.members.iter() {
                        let ClassLikeMember::Method(method) = member else {
                            continue;
                        };
                        if let Some(links) = super::models::scope_links(method, &names) {
                            let name = String::from_utf8_lossy(&method.name.value[5..])
                                .to_ascii_lowercase();
                            found.push((full.clone(), name, links));
                        }
                    }
                }
                _ => {}
            }
            at += 1;
        }
    }
    if own_now {
        found.retain(|(_, _, links)| !links.contains("now()"));
    }
    found
}

/// Each relation method `return $this->belongsToMany(<C>::class)` (also with links after
/// it) of the models in `sources`, by its lowercase name, with the full lowercase name of
/// `<C>`. A name whose relations lead to two classes is left out, because the lowering
/// reads no variable's type (P2R-799).
pub fn relations(sources: &[&str]) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut clashing: Vec<String> = Vec::new();
    for source in sources {
        let file = File::ephemeral(
            Cow::Borrowed(b"model.php"),
            Cow::Owned(source.as_bytes().to_vec()),
        );
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        if !program.errors.is_empty() {
            continue;
        }
        let names = NameResolver::new(&arena).resolve(program);
        let mut statements: Vec<&Statement<'_>> = program.statements.iter().collect();
        let mut at = 0;
        while at < statements.len() {
            match statements[at] {
                Statement::Namespace(namespace) => statements.extend(namespace.statements().iter()),
                Statement::Class(class) => {
                    for member in class.members.iter() {
                        let ClassLikeMember::Method(method) = member else {
                            continue;
                        };
                        let Some(target) = belongs_to_many_target(method, &names) else {
                            continue;
                        };
                        let name = String::from_utf8_lossy(method.name.value).to_ascii_lowercase();
                        match found.iter().find(|(known, _)| *known == name) {
                            Some((_, other)) if *other != target => clashing.push(name),
                            Some(_) => {}
                            None => found.push((name, target)),
                        }
                    }
                }
                _ => {}
            }
            at += 1;
        }
    }
    found.retain(|(name, _)| !clashing.contains(name));
    found
}

/// The full lowercase name of `<C>` where `method`'s body is `return
/// $this->belongsToMany(<C>::class)`, with any links after the call.
fn belongs_to_many_target(
    method: &Method<'_>,
    names: &mago_names::ResolvedNames<'_>,
) -> Option<String> {
    let MethodBody::Concrete(block) = &method.body else {
        return None;
    };
    let [
        Statement::Return(Return {
            value: Some(value), ..
        }),
    ] = block.statements.as_slice()
    else {
        return None;
    };
    let mut call: &Expression<'_> = value;
    loop {
        let Expression::Call(Call::Method(inner)) = call else {
            return None;
        };
        let named = matches!(&inner.method, ClassLikeMemberSelector::Identifier(name)
            if name.value == b"belongsToMany");
        if named
            && matches!(inner.object, Expression::Variable(Variable::Direct(this)) if this.name == b"$this")
        {
            let [Argument::Positional(argument)] = inner.argument_list.arguments.as_slice() else {
                return None;
            };
            let Expression::Access(Access::ClassConstant(access)) = argument.value else {
                return None;
            };
            let Expression::Identifier(class) = access.class else {
                return None;
            };
            return Some(String::from_utf8_lossy(names.get(class)).to_ascii_lowercase());
        }
        call = inner.object;
    }
}

/// The lowercase names of the methods of Laravel's Eloquent `Builder` and of the traits it
/// uses, read from the site's `vendor/` through Laravel's PSR-4 layout. PHP calls such a
/// method itself, so a scope of that name is never reached through `__call` (P2R-474).
pub fn builder_methods(input: &std::path::Path) -> Vec<String> {
    let source_of = |class: &str| {
        let path = input
            .join("vendor/laravel/framework/src")
            .join(format!("{}.php", class.replace('\\', "/")));
        std::fs::read_to_string(path).ok()
    };
    let mut methods = Vec::new();
    let mut pending = vec!["Illuminate\\Database\\Eloquent\\Builder".to_owned()];
    let mut seen: Vec<String> = Vec::new();
    while let Some(class) = pending.pop() {
        if seen.contains(&class) {
            continue;
        }
        seen.push(class.clone());
        let Some(source) = source_of(&class) else {
            continue;
        };
        let file = File::ephemeral(
            Cow::Borrowed(b"builder.php"),
            Cow::Owned(source.into_bytes()),
        );
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let names = NameResolver::new(&arena).resolve(program);
        let mut statements: Vec<&Statement<'_>> = program.statements.iter().collect();
        let mut at = 0;
        while at < statements.len() {
            match statements[at] {
                Statement::Namespace(namespace) => {
                    statements.extend(namespace.statements().iter());
                }
                Statement::Class(found) => found.members.iter().for_each(|member| {
                    collect_member(member, &names, &mut methods, &mut pending);
                }),
                Statement::Trait(found) => found.members.iter().for_each(|member| {
                    collect_member(member, &names, &mut methods, &mut pending);
                }),
                _ => {}
            }
            at += 1;
        }
    }
    methods
}

/// A method's lowercase name, or the full names of the traits a `use` names.
fn collect_member(
    member: &ClassLikeMember<'_>,
    names: &mago_names::ResolvedNames<'_>,
    methods: &mut Vec<String>,
    pending: &mut Vec<String>,
) {
    match member {
        ClassLikeMember::Method(method) => {
            methods.push(String::from_utf8_lossy(method.name.value).to_ascii_lowercase());
        }
        ClassLikeMember::TraitUse(used) => {
            for name in used.trait_names.iter() {
                let full = names.resolve(&name.span().start).unwrap_or(name.value());
                let full = String::from_utf8_lossy(full);
                pending.push(full.trim_start_matches('\\').to_owned());
            }
        }
        _ => {}
    }
}

/// Lowers the methods that `routed` names, as (class, method) with the class's full name
/// in lower case and the method as declared, of the classes in `source`; `None` when the file declares none of
/// them. `views` names the site's own views. `Err` holds the offset of the method's name
/// that P2R-781 stops at.
#[cfg(test)]
pub fn lower(
    source: &str,
    routed: &[super::app::ControllerRoute],
    views: &[String],
    every_key: &dyn Fn(&str) -> Vec<String>,
    scopes: &[Scope],
) -> Result<Option<Lowered>, usize> {
    lower_with(source, routed, (views, &[]), every_key, scopes)
}

/// `lower` in a site whose `mailables` lowered (P2R-917), as full names in lower case.
pub fn lower_with(
    source: &str,
    routed: &[super::app::ControllerRoute],
    (views, mailables): (&[String], &[String]),
    every_key: &dyn Fn(&str) -> Vec<String>,
    scopes: &[Scope],
) -> Result<Option<Lowered>, usize> {
    let file = File::ephemeral(
        Cow::Borrowed(b"controller.php"),
        Cow::Owned(source.as_bytes().to_vec()),
    );
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    if !program.errors.is_empty() {
        return Ok(None);
    }
    let mut statements: Vec<&Statement<'_>> = program.statements.iter().collect();
    let mut imports: Vec<(String, String)> = Vec::new();
    let mut methods: Vec<(&Method<'_>, &[String], String)> = Vec::new();
    let mut space = String::new();
    let mut at = 0;
    while at < statements.len() {
        match statements[at] {
            Statement::Namespace(namespace) => {
                space = namespace
                    .name
                    .as_ref()
                    .map(|name| {
                        format!(
                            "{}\\",
                            String::from_utf8_lossy(name.value()).to_ascii_lowercase()
                        )
                    })
                    .unwrap_or_default();
                statements.extend(namespace.statements().iter());
            }
            Statement::Use(using) => {
                let span = using.span();
                let text = &source[span.start.offset as usize..span.end.offset as usize];
                if let Some(full) = text
                    .strip_prefix("use ")
                    .and_then(|rest| rest.strip_suffix(';'))
                {
                    let full = full.trim().trim_start_matches('\\').to_ascii_lowercase();
                    let short = full.rsplit('\\').next().unwrap_or_default().to_owned();
                    imports.push((short, full));
                }
            }
            Statement::Class(class) => {
                let full = format!(
                    "{space}{}",
                    String::from_utf8_lossy(class.name.value).to_ascii_lowercase()
                );
                for member in class.members.iter() {
                    if let ClassLikeMember::Method(method) = member {
                        // The route names the method as declared, which its Rust name
                        // follows.
                        let name = String::from_utf8_lossy(method.name.value);
                        if let Some((_, _, parameters)) = routed
                            .iter()
                            .find(|(class, method, _)| *class == full && *method == name)
                        {
                            methods.push((method, parameters.as_slice(), full.clone()));
                        }
                    }
                }
                // The route builds the controller with no arguments, so a routed class
                // holds no constructor and no property (P2R-781).
                let routed_here = routed.iter().any(|(class, _, _)| *class == full);
                let built = class.members.iter().any(|member| match member {
                    ClassLikeMember::Property(_) => true,
                    ClassLikeMember::Method(method) => {
                        method.name.value.eq_ignore_ascii_case(b"__construct")
                    }
                    _ => false,
                });
                if routed_here && built {
                    return Err(class.name.span().start.offset as usize);
                }
            }
            _ => {}
        }
        at += 1;
    }
    if methods.is_empty() {
        return Ok(None);
    }
    let resolve = |written: &[u8]| resolve_class(&imports, written);
    let mut pieces = Vec::new();
    let mut calls = Vec::new();
    let mut answers = Vec::new();
    let mut redirects = Vec::new();
    for (method, parameters, class) in methods {
        let name_at = method.name.span().start.offset as usize;
        let (method_pieces, returned) = method_pieces(
            method,
            parameters,
            source,
            &resolve,
            (views, mailables),
            every_key,
        )
        .ok_or(name_at)?;
        pieces.extend(method_pieces);
        match returned {
            Returned::View(call) => calls.push(call),
            Returned::Text(status, headers) => answers.push((
                class,
                String::from_utf8_lossy(method.name.value).to_ascii_lowercase(),
                status,
                headers,
            )),
            Returned::Redirect => redirects.push((
                class,
                String::from_utf8_lossy(method.name.value).to_ascii_lowercase(),
            )),
        }
        // A call of a model's local scope becomes the scope's links (P2R-474).
        let mut found = Vec::new();
        ScopeCalls {
            imports: &imports,
            scopes,
        }
        .walk_method(method, &mut found);
        pieces.extend(found);
        // A Mago suppression is blanked: Mago then reports what it hid (P2R-501).
        let span = method.span();
        for trivia in program.trivia.iter() {
            let inside = trivia.span.start.offset >= span.start.offset
                && trivia.span.end.offset <= span.end.offset;
            let text = String::from_utf8_lossy(trivia.value);
            if inside
                && trivia.kind.is_comment()
                && (text.contains("@mago-expect") || text.contains("@mago-ignore"))
            {
                pieces.push(Piece {
                    start: trivia.span.start.offset as usize,
                    end: trivia.span.end.offset as usize,
                    text: text
                        .chars()
                        .map(|c| if c == '\n' { '\n' } else { ' ' })
                        .collect(),
                    copied: Vec::new(),
                });
            }
        }
    }
    pieces.sort_by_key(|piece| piece.start);
    let mut php = String::new();
    let mut map = Vec::new();
    let mut copied_to = 0;
    for piece in pieces {
        map.push((php.len(), copied_to, piece.start - copied_to));
        php.push_str(&source[copied_to..piece.start]);
        for &(at, from, length) in &piece.copied {
            map.push((php.len() + at, from, length));
        }
        php.push_str(&piece.text);
        copied_to = piece.end;
    }
    map.push((php.len(), copied_to, source.len() - copied_to));
    php.push_str(&source[copied_to..]);
    Ok(Some(Lowered {
        php,
        map,
        calls,
        answers,
        redirects,
    }))
}

/// Finds each call `-><name>()` on a chain from `<M>::query()` where `<M>` is a model with
/// the local scope `scope<Name>`, and replaces the call with the scope's links (P2R-474).
struct ScopeCalls<'r, 's> {
    imports: &'r [(String, String)],
    scopes: &'s [Scope],
}

/// The full name in lower case of a class name as written, through the file's `use`
/// statements, each as (short name, full name) in lower case.
fn resolve_class(imports: &[(String, String)], written: &[u8]) -> String {
    let written = String::from_utf8_lossy(written).to_ascii_lowercase();
    match written.strip_prefix('\\') {
        Some(full) => full.to_owned(),
        None => imports
            .iter()
            .find(|(short, _)| *short == written)
            .map_or(written.clone(), |(_, full)| full.clone()),
    }
}

impl<'ast, 'arena> Walker<'ast, 'arena, Vec<Piece>> for ScopeCalls<'_, '_> {
    fn walk_in_method_call(&self, call: &'ast MethodCall<'arena>, found: &mut Vec<Piece>) {
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return;
        };
        if !call.argument_list.arguments.is_empty() {
            return;
        }
        let mut root = call.object;
        let mut relation = None;
        while let Expression::Call(Call::Method(inner)) = root {
            // A relation of a variable, `$x-><relation>()`, is the chain's root (P2R-799).
            if let (
                Expression::Variable(Variable::Direct(_)),
                ClassLikeMemberSelector::Identifier(name),
            ) = (inner.object, &inner.method)
                && inner.argument_list.arguments.is_empty()
            {
                relation = Some(format!(
                    "->{}",
                    String::from_utf8_lossy(name.value).to_ascii_lowercase()
                ));
            }
            root = inner.object;
        }
        if let Some(owner) = relation {
            let wanted = String::from_utf8_lossy(name.value).to_ascii_lowercase();
            if let Some((_, _, links)) = self
                .scopes
                .iter()
                .find(|(other, scope, _)| *other == owner && *scope == wanted)
            {
                found.push(Piece {
                    start: name.span().start.offset as usize,
                    end: call.argument_list.span().end.offset as usize,
                    text: links.clone(),
                    copied: Vec::new(),
                });
            }
            return;
        }
        let Expression::Call(Call::StaticMethod(query)) = root else {
            return;
        };
        let (Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) =
            (query.class, &query.method)
        else {
            return;
        };
        if !method.value.eq_ignore_ascii_case(b"query") || !query.argument_list.arguments.is_empty()
        {
            return;
        }
        let model = resolve_class(self.imports, class.value());
        let wanted = String::from_utf8_lossy(name.value).to_ascii_lowercase();
        if let Some((_, _, links)) = self
            .scopes
            .iter()
            .find(|(owner, scope, _)| *owner == model && *scope == wanted)
        {
            found.push(Piece {
                start: name.span().start.offset as usize,
                end: call.argument_list.span().end.offset as usize,
                text: links.clone(),
                copied: Vec::new(),
            });
        }
    }
}

/// The replacements of one routed method and the view it calls with its keys, or `None`
/// when the method is outside the form of P2R-781.
fn method_pieces(
    method: &Method<'_>,
    path_parameters: &[String],
    source: &str,
    resolve: &dyn Fn(&[u8]) -> String,
    (views, mailables): (&[String], &[String]),
    every_key: &dyn Fn(&str) -> Vec<String>,
) -> Option<(Vec<Piece>, Returned)> {
    let text =
        |span: mago_span::Span| &source[span.start.offset as usize..span.end.offset as usize];
    let public = matches!(
        method.modifiers.iter().collect::<Vec<_>>().as_slice(),
        [Modifier::Public(_)]
    );
    if !public || !method.attribute_lists.is_empty() || method.ampersand.is_some() {
        return None;
    }
    let returns = |class: &str| {
        method.return_type_hint.as_ref().is_some_and(
            |hint| matches!(&hint.hint, Hint::Identifier(name) if resolve(name.value()) == class),
        )
    };
    let returns_view = returns("illuminate\\contracts\\view\\view");
    // A text with a literal status and headers (P2R-792).
    let returns_text = returns("illuminate\\http\\response");
    // A redirect with flash data, from any return (P2R-903).
    let returns_redirect = returns("illuminate\\http\\redirectresponse");
    if !returns_view && !returns_text && !returns_redirect {
        return None;
    }
    let mut pieces = Vec::new();
    // An optional `Request $request`, then one `string $<name>` per path parameter in the
    // path's order (P2R-781).
    let bare = |parameter: &FunctionLikeParameter<'_>| {
        parameter.default_value.is_none()
            && parameter.ellipsis.is_none()
            && parameter.ampersand.is_none()
            && parameter.modifiers.is_empty()
            && parameter.attribute_lists.is_empty()
    };
    let declared: Vec<&FunctionLikeParameter<'_>> =
        method.parameter_list.parameters.iter().collect();
    let has_request = declared.first().is_some_and(|parameter| {
        matches!(&parameter.hint, Some(Hint::Identifier(name)) if resolve(name.value()) == "illuminate\\http\\request")
            && parameter.variable.name == b"$request"
            && bare(parameter)
    });
    let rest = if has_request {
        &declared[1..]
    } else {
        &declared[..]
    };
    let matches_path = rest.len() == path_parameters.len()
        && rest.iter().zip(path_parameters).all(|(parameter, name)| {
            bare(parameter)
                && matches!(&parameter.hint, Some(Hint::String(_)))
                && parameter.variable.name == format!("${name}").as_bytes()
        });
    if !matches_path {
        return None;
    }
    // The request, which the view's helpers read, comes first.
    if !has_request {
        match declared.first() {
            None => {
                let span = method.parameter_list.span();
                pieces.push(Piece {
                    start: span.start.offset as usize,
                    end: span.end.offset as usize,
                    text: "(\\Illuminate\\Http\\Request $request)".to_owned(),
                    copied: Vec::new(),
                });
            }
            Some(first) => {
                let at = first.span().start.offset as usize;
                pieces.push(Piece {
                    start: at,
                    end: at,
                    text: "\\Illuminate\\Http\\Request $request, ".to_owned(),
                    copied: Vec::new(),
                });
            }
        }
    }
    let hint = method.return_type_hint.as_ref()?.hint.span();
    pieces.push(Piece {
        start: hint.start.offset as usize,
        end: hint.end.offset as usize,
        text: "string".to_owned(),
        copied: Vec::new(),
    });
    let MethodBody::Concrete(block) = &method.body else {
        return None;
    };
    // Each return gives a redirect's URL, through the flash data of its `with` links
    // (P2R-903); one that does not stops.
    if returns_redirect {
        pieces.extend(check_pieces(method, source, resolve)?);
        pieces.extend(validated_pieces(method)?);
        pieces.extend(mail_pieces(method, source, resolve, mailables));
        let mut found = Vec::new();
        Returns.walk_method(method, &mut found);
        if found.is_empty() {
            return None;
        }
        for statement in found {
            let value = statement.value.as_ref()?;
            let (text, copied) = redirect_form(value, source)?;
            pieces.push(Piece {
                start: value.span().start.offset as usize,
                end: value.span().end.offset as usize,
                text,
                copied,
            });
        }
        return Some((pieces, Returned::Redirect));
    }
    let (last, earlier) = block.statements.as_slice().split_last()?;
    // One return, at the end: an earlier statement holds no `return` (also not in a
    // closure, which the check stops too, to keep the form closed).
    if earlier.iter().any(|statement| {
        let words = text(statement.span());
        words
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word.eq_ignore_ascii_case("return"))
    }) {
        return None;
    }
    let Statement::Return(Return {
        value: Some(value), ..
    }) = last
    else {
        return None;
    };
    let Expression::Call(Call::Function(call)) = value else {
        return None;
    };
    let Expression::Identifier(function) = call.function else {
        return None;
    };
    // A function name resolves through `use function` only, not the class imports.
    let global = |written: &[u8], name: &[u8]| {
        written.eq_ignore_ascii_case(name)
            || written
                .strip_prefix(b"\\")
                .is_some_and(|rest| rest.eq_ignore_ascii_case(name))
    };
    if returns_text {
        if !global(function.value(), b"response") {
            return None;
        }
        let (status, headers, body) = text_answer(&call.argument_list)?;
        let span = body.span();
        pieces.push(Piece {
            start: value.span().start.offset as usize,
            end: value.span().end.offset as usize,
            text: text(span).to_owned(),
            copied: vec![(
                0,
                span.start.offset as usize,
                (span.end.offset - span.start.offset) as usize,
            )],
        });
        return Some((pieces, Returned::Text(status, headers)));
    }
    if !global(function.value(), b"view") {
        return None;
    }
    let arguments: Vec<&Expression<'_>> = call
        .argument_list
        .arguments
        .iter()
        .map(|argument| match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => {
                Some(positional.value)
            }
            _ => None,
        })
        .collect::<Option<_>>()?;
    let [name, data] = arguments.as_slice() else {
        return None;
    };
    let view = literal(name)?;
    if !views.contains(&view) {
        return None;
    }
    let mut keys = Vec::new();
    let mut out = format!(
        "\\BladeViews\\{}($request",
        super::blade_lower::function_name(&view)
    );
    let mut copied = Vec::new();
    match data {
        Expression::Call(Call::Function(compact)) if matches!(compact.function, Expression::Identifier(name) if global(name.value(), b"compact")) => {
            for argument in compact.argument_list.arguments.iter() {
                let Argument::Positional(positional) = argument else {
                    return None;
                };
                let key = literal(positional.value).filter(|key| plain(key))?;
                out.push_str(&format!(", {key}: ${key}"));
                keys.push(key);
            }
        }
        Expression::Array(array) => {
            for element in array.elements.iter() {
                let ArrayElement::KeyValue(pair) = element else {
                    return None;
                };
                let key = literal(pair.key).filter(|key| plain(key))?;
                out.push_str(&format!(", {key}: "));
                let span = pair.value.span();
                copied.push((
                    out.len(),
                    span.start.offset as usize,
                    (span.end.offset - span.start.offset) as usize,
                ));
                out.push_str(text(span));
                keys.push(key);
            }
        }
        _ => return None,
    }
    // A key that another call of the view passes and this one leaves unset is null here,
    // which every read under `isset` takes as unset (P2R-782).
    for key in every_key(&view) {
        if !keys.contains(&key) {
            out.push_str(&format!(", {key}: null"));
        }
    }
    out.push(')');
    let span = value.span();
    pieces.push(Piece {
        start: span.start.offset as usize,
        end: span.end.offset as usize,
        text: out,
        copied,
    });
    Some((
        pieces,
        Returned::View((view, keys, span.start.offset as usize)),
    ))
}

/// The status, headers and text of `response(<text>, <status>, [<headers>])`, the status
/// and headers positional or named `status` and `headers`: a status of 100 to 599 and a
/// literal array of string keys and string values that names `Content-Type` (P2R-792).
#[allow(clippy::type_complexity)]
fn text_answer<'l, 'a>(
    list: &'l ArgumentList<'a>,
) -> Option<(u16, Vec<(String, String)>, &'l Expression<'a>)> {
    let mut body = None;
    let mut status = None;
    let mut headers = None;
    for (at, argument) in list.arguments.iter().enumerate() {
        let (name, value) = match argument {
            Argument::Positional(positional) if positional.ellipsis.is_none() => (
                match at {
                    0 => "content",
                    1 => "status",
                    2 => "headers",
                    _ => return None,
                },
                positional.value,
            ),
            Argument::Named(named) => (
                match named.name.value {
                    b"content" => "content",
                    b"status" => "status",
                    b"headers" => "headers",
                    _ => return None,
                },
                named.value,
            ),
            Argument::Positional(_) => return None,
        };
        let slot = match name {
            "content" => &mut body,
            "status" => &mut status,
            _ => &mut headers,
        };
        if slot.replace(value).is_some() {
            return None;
        }
    }
    let status = match status? {
        Expression::Literal(Literal::Integer(integer)) => integer
            .value
            .and_then(|value| u16::try_from(value).ok())
            .filter(|value| (100..600).contains(value))?,
        _ => return None,
    };
    let Expression::Array(array) = headers? else {
        return None;
    };
    let mut pairs = Vec::new();
    for element in array.elements.iter() {
        let ArrayElement::KeyValue(pair) = element else {
            return None;
        };
        pairs.push((literal(pair.key)?, literal(pair.value)?));
    }
    let typed = pairs
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    typed.then_some((status, pairs, body?))
}

/// The text of a string literal without escapes beyond P2R-49's, or `None`.
fn literal(expression: &Expression<'_>) -> Option<String> {
    match expression {
        Expression::Literal(Literal::String(text)) => text
            .value
            .and_then(|value| String::from_utf8(value.to_vec()).ok()),
        _ => None,
    }
}

/// A key that is a variable name PHP's `compact` and a named argument both take.
fn plain(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(key, "request" | "slot" | "this")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROLLER: &str = "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Page;\nuse Illuminate\\Contracts\\View\\View;\n\nfinal class PageController extends Controller\n{\n    public function hours(): View\n    {\n        $page = Page::findBySlug('hours');\n\n        return view('pages.page', compact('page'));\n    }\n\n    public function prices(): View\n    {\n        return view('pages.page', ['page' => Page::findBySlug('prices')]);\n    }\n}\n";

    #[test]
    fn a_routed_method_lowers_with_its_keys() {
        let views = ["pages.page".to_owned()];
        let class = "app\\http\\controllers\\pagecontroller".to_owned();
        let routed = [
            (class.clone(), "hours".to_owned(), Vec::new()),
            (class, "prices".to_owned(), Vec::new()),
        ];
        let lowered = lower(CONTROLLER, &routed, &views, &|_| Vec::new(), &[])
            .expect("form")
            .expect("lowered");
        assert!(
            lowered
                .php
                .contains("public function hours(\\Illuminate\\Http\\Request $request): string\n"),
            "{}",
            lowered.php
        );
        assert!(
            lowered
                .php
                .contains("return \\BladeViews\\view_pages_page($request, page: $page);"),
            "{}",
            lowered.php
        );
        assert!(
            lowered.php.contains(
                "return \\BladeViews\\view_pages_page($request, page: Page::findBySlug('prices'));"
            ),
            "{}",
            lowered.php
        );
        let views_called: Vec<(&str, &[String])> = lowered
            .calls
            .iter()
            .map(|(view, keys, _)| (view.as_str(), keys.as_slice()))
            .collect();
        let page = ["page".to_owned()];
        assert_eq!(
            views_called,
            [("pages.page", &page[..]), ("pages.page", &page[..])]
        );
        let first = CONTROLLER.find("view('pages.page', compact").expect("call");
        assert_eq!(lowered.calls[0].2, first);
        // A key that another call passes is null where this one leaves it unset (P2R-782).
        let every = |_: &str| vec!["page".to_owned(), "note".to_owned()];
        let noted = lower(CONTROLLER, &routed, &views, &every, &[])
            .expect("form")
            .expect("lowered");
        assert!(
            noted.php.contains(
                "return \\BladeViews\\view_pages_page($request, page: $page, note: null);"
            ),
            "{}",
            noted.php
        );
        // Every kept piece keeps its text.
        for &(php, view, length) in &lowered.map {
            assert_eq!(
                &lowered.php[php..php + length],
                &CONTROLLER[view..view + length]
            );
        }
    }

    #[test]
    fn a_method_outside_the_form_stops_at_its_name() {
        let views = ["pages.page".to_owned()];
        let class = "app\\http\\controllers\\pagecontroller".to_owned();
        let hours = [(class.clone(), "hours".to_owned(), Vec::new())];
        let early = CONTROLLER.replace(
            "$page = Page::findBySlug('hours');",
            "if (true) { return view('pages.page', compact('page')); }",
        );
        let at = early.find("hours(").expect("name");
        assert_eq!(
            lower(&early, &hours, &views, &|_| Vec::new(), &[]).err(),
            Some(at)
        );
        let unknown = CONTROLLER.replace("'pages.page', compact", "'pages.gone', compact");
        assert_eq!(
            lower(&unknown, &hours, &views, &|_| Vec::new(), &[]).err(),
            Some(at)
        );
        let other = [(class.clone(), "other".to_owned(), Vec::new())];
        assert!(
            lower(CONTROLLER, &other, &views, &|_| Vec::new(), &[])
                .expect("form")
                .is_none()
        );
        // The route builds the class with no arguments (P2R-781).
        let built = CONTROLLER.replace(
            "{\n    public function hours",
            "{\n    public function __construct(private int $n) {}\n\n    public function hours",
        );
        let class_at = built.find("PageController").expect("class");
        assert_eq!(
            lower(&built, &hours, &views, &|_| Vec::new(), &[]).err(),
            Some(class_at)
        );
    }

    const MODEL: &str = "<?php\n\nnamespace App\\Models;\n\nuse Illuminate\\Database\\Eloquent\\Builder;\nuse Illuminate\\Database\\Eloquent\\Model;\n\nfinal class Page extends Model\n{\n    public function scopeWritten(Builder $query): Builder\n    {\n        return $query->whereNotNull('content')\n            ->where('created_at', '<=', now());\n    }\n\n    public function scopeEither(Builder $query): Builder\n    {\n        return $query->orWhere('slug', 'a');\n    }\n}\n";

    #[test]
    fn a_scope_gives_its_links_written_on_one_line() {
        assert_eq!(
            scopes(&[MODEL]),
            [(
                "app\\models\\page".to_owned(),
                "written".to_owned(),
                "whereNotNull('content')->where('created_at', '<=', now())".to_owned()
            )]
        );
        // A function `now` in any file keeps a scope that calls now() out.
        let own_now = "<?php\n\nnamespace App;\n\nfunction now(): int\n{\n    return 1;\n}\n";
        assert_eq!(scopes(&[MODEL, own_now]), []);
    }

    #[test]
    fn a_builder_method_hides_a_scope_of_its_name() {
        let demo =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
        if !demo.join("vendor/autoload.php").is_file() {
            return;
        }
        let methods = builder_methods(&demo);
        // `latest` comes from a trait of the Builder, measured to win over a scope.
        for name in ["latest", "where", "first", "with"] {
            assert!(methods.iter().any(|method| method == name), "{name}");
        }
        for name in ["written", "published"] {
            assert!(!methods.iter().any(|method| method == name), "{name}");
        }
    }

    #[test]
    fn a_scope_call_inlines_and_a_suppression_blanks() {
        let views = ["pages.page".to_owned()];
        let class = "app\\http\\controllers\\pagecontroller".to_owned();
        let routed = [(class, "show".to_owned(), vec!["slug".to_owned()])];
        let comment = "// @mago-expect analysis:mixed-assignment -- a scope";
        let source = format!(
            "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Page;\nuse Illuminate\\Contracts\\View\\View;\n\nfinal class PageController extends Controller\n{{\n    public function show(string $slug): View\n    {{\n        {comment}\n        $page = Page::query()->Written()->where('slug', $slug)->firstOrFail();\n        $other = Other::query()->written()->first();\n\n        return view('pages.page', compact('page'));\n    }}\n}}\n"
        );
        let lowered = lower(&source, &routed, &views, &|_| Vec::new(), &scopes(&[MODEL]))
            .expect("form")
            .expect("lowered");
        assert!(
            lowered.php.contains(
                "Page::query()->whereNotNull('content')->where('created_at', '<=', now())->where('slug', $slug)"
            ),
            "{}",
            lowered.php
        );
        // Only a model with the scope inlines it.
        assert!(
            lowered.php.contains("Other::query()->written()"),
            "{}",
            lowered.php
        );
        assert!(!lowered.php.contains("@mago-expect"), "{}", lowered.php);
        assert!(
            lowered
                .php
                .contains(&format!("\n        {}\n", " ".repeat(comment.len()))),
            "{}",
            lowered.php
        );
    }
}
