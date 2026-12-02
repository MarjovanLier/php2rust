//! A site's mailable of P2R-917, lowered in its file to a plain class whose `send()` gives
//! the message's parts to `\BladeViews\mail_send()` (P2R-918), as a page's controller is
//! lowered (ADR 0018 decision 5). Every piece kept from the file keeps its offset in a map,
//! so a stop prints the mailable's own line and column.

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_span::HasSpan;
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file;

use super::ViewMap;

/// The problem of a mailable outside P2R-917.
pub const FORM: &str = "a mailable converts only as a final class with promoted public readonly properties, envelope(), content() and attachments() of P2R-917 (P2R-917)";

/// A lowered mailable: its file, the map of each kept piece, its view, and each promoted
/// property with its type as the view's data (P2R-917).
pub struct Mailable {
    pub php: String,
    pub map: ViewMap,
    pub view: String,
    pub data: Vec<(String, String)>,
    /// The class's full name in lower case, which a controller's lowering names.
    pub class: String,
}

/// A piece of the lowered file: the span it replaces, its text, and the spans of the file
/// it copies, each as (offset in the text, offset in the file, length).
struct Piece {
    start: usize,
    end: usize,
    text: String,
    copied: Vec<(usize, usize, usize)>,
}

/// The full name in lower case of a name as written, through the file's `use` statements.
fn resolved(imports: &[(String, String)], written: &str) -> String {
    let written = written.to_ascii_lowercase();
    match written.strip_prefix('\\') {
        Some(full) => full.to_owned(),
        None => imports
            .iter()
            .find(|(short, _)| *short == written)
            .map_or(written.clone(), |(_, full)| full.clone()),
    }
}

/// Laravel's default subject: `Str::title(Str::snake(class_basename($this), ' '))`.
fn default_subject(class: &str) -> String {
    let mut snake = String::new();
    let chars: Vec<char> = class.chars().collect();
    for (at, &c) in chars.iter().enumerate() {
        snake.push(c);
        if chars.get(at + 1).is_some_and(char::is_ascii_uppercase) {
            snake.push(' ');
        }
    }
    snake
        .to_ascii_lowercase()
        .split(' ')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or(String::new(), |first| {
                first.to_ascii_uppercase().to_string() + letters.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The one returned expression of a method's body, when the body is one `return`.
fn returned<'a, 'arena>(method: &'a Method<'arena>) -> Option<&'a Expression<'arena>> {
    let MethodBody::Concrete(block) = &method.body else {
        return None;
    };
    match block.statements.as_slice() {
        [Statement::Return(statement)] => statement.value,
        _ => None,
    }
}

/// `new <class>(<named arguments>)` of the class `wanted`: each named argument.
fn named_arguments<'a, 'arena>(
    expression: &'a Expression<'arena>,
    imports: &[(String, String)],
    wanted: &str,
) -> Option<Vec<(String, &'a Expression<'arena>)>> {
    let Expression::Instantiation(new) = expression else {
        return None;
    };
    let Expression::Identifier(class) = new.class else {
        return None;
    };
    if resolved(imports, &String::from_utf8_lossy(class.value())) != wanted {
        return None;
    }
    new.argument_list
        .as_ref()?
        .arguments
        .iter()
        .map(|argument| match argument {
            Argument::Named(named) => Some((
                String::from_utf8_lossy(named.name.value).into_owned(),
                named.value,
            )),
            _ => None,
        })
        .collect()
}

/// Lowers the mailable of `source`, when the file declares one; `views` names the site's
/// own views. `Err` holds the offset of the class's name that P2R-917 stops at.
pub fn lower(source: &str, views: &[String]) -> Result<Option<Mailable>, usize> {
    let file = File::ephemeral(
        Cow::Borrowed(b"mailable.php"),
        Cow::Owned(source.as_bytes().to_vec()),
    );
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    if !program.errors.is_empty() {
        return Ok(None);
    }
    let mut statements: Vec<&Statement<'_>> = program.statements.iter().collect();
    let mut imports: Vec<(String, String)> = Vec::new();
    let mut class = None;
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
            Statement::Class(declaration) => {
                let mailable = declaration.extends.as_ref().is_some_and(|extends| {
                    matches!(extends.types.as_slice(), [parent]
                        if resolved(&imports, &String::from_utf8_lossy(parent.value())) == "illuminate\\mail\\mailable")
                });
                if mailable {
                    class = Some(declaration);
                }
            }
            _ => {}
        }
        at += 1;
    }
    let Some(class) = class else {
        return Ok(None);
    };
    let stop = class.name.span().start.offset as usize;
    let full = format!(
        "{space}{}",
        String::from_utf8_lossy(class.name.value).to_ascii_lowercase()
    );
    lowered(source, class, &imports, views)
        .ok_or(stop)
        .map(|mailable| {
            Some(Mailable {
                class: full,
                ..mailable
            })
        })
}

/// The lowered file of the mailable `class`, `None` outside P2R-917.
fn lowered(
    source: &str,
    class: &Class<'_>,
    imports: &[(String, String)],
    views: &[String],
) -> Option<Mailable> {
    let span_of = |span: mago_span::Span| (span.start.offset as usize, span.end.offset as usize);
    let final_only = class
        .modifiers
        .iter()
        .all(|modifier| matches!(modifier, Modifier::Final(_)))
        && class
            .modifiers
            .iter()
            .any(|modifier| matches!(modifier, Modifier::Final(_)));
    if !final_only || class.implements.is_some() || !class.attribute_lists.is_empty() {
        return None;
    }
    let mut pieces = Vec::new();
    // `extends Mailable` goes; the class keeps its name.
    let (start, end) = span_of(class.extends.as_ref()?.span());
    pieces.push(Piece {
        start,
        end,
        text: String::new(),
        copied: Vec::new(),
    });
    let mut data: Vec<(String, String)> = Vec::new();
    let (mut subject, mut reply_to, mut view) = (None, Vec::new(), None);
    let (mut envelope_span, mut seen) = (None, Vec::new());
    for member in class.members.iter() {
        match member {
            ClassLikeMember::TraitUse(using) => {
                for name in using.trait_names.iter() {
                    let full = resolved(imports, &String::from_utf8_lossy(name.value()));
                    if full != "illuminate\\bus\\queueable"
                        && full != "illuminate\\queue\\serializesmodels"
                    {
                        return None;
                    }
                }
                let (start, end) = span_of(using.span());
                pieces.push(Piece {
                    start,
                    end,
                    text: String::new(),
                    copied: Vec::new(),
                });
            }
            ClassLikeMember::Method(method) => {
                let name = String::from_utf8_lossy(method.name.value).to_ascii_lowercase();
                if seen.contains(&name) {
                    return None;
                }
                seen.push(name.clone());
                match name.as_str() {
                    "__construct" => {
                        for parameter in method.parameter_list.parameters.iter() {
                            let promoted = parameter
                                .modifiers
                                .iter()
                                .any(|m| matches!(m, Modifier::Public(_)))
                                && parameter
                                    .modifiers
                                    .iter()
                                    .any(|m| matches!(m, Modifier::Readonly(_)))
                                && parameter.modifiers.len() == 2;
                            let hint = parameter.hint.as_ref()?;
                            let (start, end) = span_of(hint.span());
                            let written = &source[start..end];
                            let full = if written == "string" {
                                "string".to_owned()
                            } else {
                                format!("\\{}", resolved(imports, written))
                            };
                            if !promoted || parameter.default_value.is_some() {
                                return None;
                            }
                            let key = String::from_utf8_lossy(parameter.variable.name)
                                .trim_start_matches('$')
                                .to_owned();
                            data.push((key, full));
                        }
                    }
                    "envelope" => {
                        envelope_span = Some(span_of(method.span()));
                        let arguments = named_arguments(
                            returned(method)?,
                            imports,
                            "illuminate\\mail\\mailables\\envelope",
                        )?;
                        for (argument, value) in arguments {
                            match argument.as_str() {
                                "subject" if subject.is_none() => subject = Some(value),
                                "replyTo" if reply_to.is_empty() => {
                                    let Expression::Array(list) = value else {
                                        return None;
                                    };
                                    for element in list.elements.iter() {
                                        let ArrayElement::Value(item) = element else {
                                            return None;
                                        };
                                        reply_to.push(item.value);
                                    }
                                }
                                _ => return None,
                            }
                        }
                    }
                    "content" => {
                        let arguments = named_arguments(
                            returned(method)?,
                            imports,
                            "illuminate\\mail\\mailables\\content",
                        )?;
                        let [(argument, Expression::Literal(Literal::String(name)))] =
                            arguments.as_slice()
                        else {
                            return None;
                        };
                        if argument != "view" {
                            return None;
                        }
                        let name = String::from_utf8_lossy(name.value?).into_owned();
                        if !views.contains(&name) {
                            return None;
                        }
                        view = Some(name);
                        let (start, end) = span_of(method.span());
                        pieces.push(Piece {
                            start,
                            end,
                            text: String::new(),
                            copied: Vec::new(),
                        });
                    }
                    "attachments" => {
                        let Expression::Array(list) = returned(method)? else {
                            return None;
                        };
                        if !list.elements.is_empty() {
                            return None;
                        }
                        let (start, end) = span_of(method.span());
                        pieces.push(Piece {
                            start,
                            end,
                            text: String::new(),
                            copied: Vec::new(),
                        });
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    let view = view?;
    let (start, end) = envelope_span?;
    if !seen.iter().any(|name| name == "attachments") {
        return None;
    }
    // The `send()` that takes the envelope's place.
    let mut text = "public function send(string $to, \\Illuminate\\Http\\Request $request): void\n    {\n        \\BladeViews\\mail_send($to, ".to_owned();
    let mut copied = Vec::new();
    match subject {
        Some(value) => {
            let (from, to) = span_of(value.span());
            copied.push((text.len(), from, to - from));
            text.push_str(&source[from..to]);
        }
        None => {
            let name = String::from_utf8_lossy(class.name.value);
            text.push('\'');
            text.push_str(&default_subject(&name));
            text.push('\'');
        }
    }
    text.push_str(", [");
    for (at, item) in reply_to.iter().enumerate() {
        if at > 0 {
            text.push_str(", ");
        }
        let (from, to) = span_of(item.span());
        copied.push((text.len(), from, to - from));
        text.push_str(&source[from..to]);
    }
    text.push_str("], \\BladeViews\\");
    text.push_str(&super::blade_lower::function_name(&view));
    text.push_str("($request");
    for (key, _) in &data {
        text.push_str(&format!(", {key}: $this->{key}"));
    }
    text.push_str("));\n    }");
    pieces.push(Piece {
        start,
        end,
        text,
        copied,
    });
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
    Some(Mailable {
        php,
        map,
        view,
        data,
        class: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::default_subject;

    #[test]
    fn the_default_subject_is_laravels() {
        assert_eq!(default_subject("NoteReceived"), "Note Received");
        assert_eq!(default_subject("HTMLMail"), "H T M L Mail");
        assert_eq!(default_subject("Mail"), "Mail");
    }
}
