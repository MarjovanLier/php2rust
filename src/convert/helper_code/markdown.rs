//! `Str::markdown()`: the HTML that league/commonmark's `GithubFlavoredMarkdownConverter`
//! writes with Laravel's options, through comrak (P2R-900).

use comrak::nodes::{AstNode, NodeValue};

/// The HTML of `text`. It panics where league and comrak read the text differently
/// (P2R-60): a link reference definition that is followed by a line, or holds more than a
/// destination and one title, and an HTML line of CommonMark's seventh kind right after a
/// paragraph or a table inside a list or a quote.
pub fn markdown(text: &str) -> String {
    let mut text = text.to_owned();
    // league ends an unclosed fenced block's last line with a newline.
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let arena = comrak::Arena::new();
    let mut options = comrak::Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.render.r#unsafe = true;
    let root = comrak::parse_document(&arena, &text, &options);
    let lines: Vec<&str> = text.split('\n').collect();
    references_alone(root, &lines);
    let nodes: Vec<&AstNode<'_>> = root.descendants().collect();
    for node in nodes {
        lazy_html(node);
        task_marker(&arena, node, &lines);
        let mut data = node.data.borrow_mut();
        match &mut data.value {
            NodeValue::HtmlBlock(block) => block.literal = filtered(&block.literal),
            NodeValue::HtmlInline(html) => *html = filtered(html),
            _ => {}
        }
    }
    let mut html = String::new();
    comrak::format_html(root, &options, &mut html).expect("comrak writes into a String");
    html
}

/// league's task list marker: `[ ]`, `[x]` or `[X]` at the start of a paragraph of a list
/// item, followed by whitespace and then by something other than spaces. league's marker
/// parser runs before links, so `[x]` that a reference defines is a marker too.
fn task_marker<'a>(arena: &'a comrak::Arena<'a>, paragraph: &'a AstNode<'a>, lines: &[&str]) {
    let in_item = matches!(paragraph.data.borrow().value, NodeValue::Paragraph)
        && paragraph
            .parent()
            .is_some_and(|parent| matches!(parent.data.borrow().value, NodeValue::Item(_)));
    if !in_item {
        return;
    }
    // The source holds the bracket itself, not `\[`, which the tree shows as `[`.
    let span = paragraph.data.borrow().sourcepos;
    let source = lines
        .get(span.start.line.saturating_sub(1))
        .and_then(|line| line.get(span.start.column.saturating_sub(1)..))
        .unwrap_or_default();
    let Some(first) = paragraph.first_child().filter(|_| source.starts_with('[')) else {
        return;
    };
    let breaks = |node: Option<&'a AstNode<'a>>| {
        node.is_some_and(|node| {
            matches!(
                node.data.borrow().value,
                NodeValue::SoftBreak | NodeValue::LineBreak
            )
        })
    };
    let linked = {
        let data = first.data.borrow();
        let span = data.sourcepos;
        let short =
            span.start.line == span.end.line && span.end.column + 1 - span.start.column == 3;
        match (&data.value, first.first_child()) {
            (NodeValue::Link(_), Some(label)) if short => match &label.data.borrow().value {
                NodeValue::Text(text) if text.eq_ignore_ascii_case("x") => true,
                _ => return,
            },
            (NodeValue::Link(_), _) => return,
            _ => false,
        }
    };
    let (checked, rest, after) = if linked {
        let after = first.next_sibling();
        let rest = after
            .and_then(|node| match &node.data.borrow().value {
                NodeValue::Text(text) => Some(text.to_string()),
                _ => None,
            })
            .unwrap_or_default();
        (true, rest, after)
    } else {
        let data = first.data.borrow();
        let NodeValue::Text(text) = &data.value else {
            return;
        };
        let checked = if text.starts_with("[ ]") {
            false
        } else if text.starts_with("[x]") || text.starts_with("[X]") {
            true
        } else {
            return;
        };
        (checked, text[3..].to_string(), first.next_sibling())
    };
    let whitespace = rest.starts_with([' ', '\t', '\n']) || (rest.is_empty() && breaks(after));
    let next = if linked {
        after.and_then(|node| node.next_sibling())
    } else {
        after
    };
    let more = !rest.trim_start_matches([' ', '\t']).is_empty()
        || next.is_some()
        || (linked && breaks(after));
    if !whitespace || !more {
        return;
    }
    let input = if checked {
        "<input checked=\"\" disabled=\"\" type=\"checkbox\">"
    } else {
        "<input disabled=\"\" type=\"checkbox\">"
    };
    let marker = arena.alloc(
        comrak::nodes::Ast::new(NodeValue::HtmlInline(input.to_owned()), (0, 0).into()).into(),
    );
    first.insert_before(marker);
    if linked {
        first.detach();
    } else {
        first.data.borrow_mut().value = NodeValue::Text(rest.into());
    }
}

/// Panics at a line that starts a link reference definition (`[label]:`) outside a code or
/// HTML block, unless it holds one destination and at most one title and the next line is
/// blank: league and comrak read the rest of such a definition differently.
fn references_alone<'a>(root: &'a AstNode<'a>, lines: &[&str]) {
    let literal: Vec<(usize, usize)> = root
        .descendants()
        .filter_map(|node| {
            let data = node.data.borrow();
            matches!(data.value, NodeValue::CodeBlock(_) | NodeValue::HtmlBlock(_))
                .then_some((data.sourcepos.start.line, data.sourcepos.end.line))
        })
        .collect();
    for (at, line) in lines.iter().enumerate() {
        let number = at + 1;
        if literal
            .iter()
            .any(|(start, end)| (*start..=*end).contains(&number))
        {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let rest = line.trim_start_matches(' ');
        let Some(end) = rest
            .find("]:")
            .filter(|end| indent <= 3 && rest.starts_with('[') && *end > 1)
        else {
            continue;
        };
        let after = rest[end + 2..].trim();
        let title = after
            .split_once([' ', '\t'])
            .map_or("", |(_, title)| title.trim());
        let quoted = title.is_empty()
            || [('"', '"'), ('\'', '\''), ('(', ')')]
                .iter()
                .any(|(open, close)| {
                    title.len() >= 2
                        && title.starts_with(*open)
                        && title.ends_with(*close)
                        && !title[1..title.len() - 1].contains([*open, *close])
                });
        let next = lines.get(at + 1).is_some_and(|next| !next.trim().is_empty());
        assert!(
            quoted && !next,
            "league/commonmark and php2rust read the link reference on line {number} differently"
        );
    }
}

/// Panics at an HTML block of CommonMark's seventh kind on the line after a paragraph or a
/// table inside a list or a quote: comrak, as cmark, starts the block there, and league, as
/// commonmark.js, keeps the line in the paragraph or the table.
fn lazy_html<'a>(node: &'a AstNode<'a>) {
    let start = {
        let data = node.data.borrow();
        match &data.value {
            NodeValue::HtmlBlock(block) if block.block_type == 7 => data.sourcepos.start.line,
            _ => return,
        }
    };
    let Some(before) = node.previous_sibling() else {
        return;
    };
    if matches!(before.data.borrow().value, NodeValue::Paragraph) {
        return;
    }
    let lazy = before.descendants().any(|inner| {
        let data = inner.data.borrow();
        matches!(data.value, NodeValue::Paragraph | NodeValue::Table(_))
            && data.sourcepos.end.line + 1 == start
    });
    assert!(
        !lazy,
        "league/commonmark and php2rust read the HTML on line {start} differently"
    );
}

/// league's `DisallowedRawHtml` filter: `<` of these tags, opening or closing, becomes
/// `&lt;` when whitespace, `/`, `>` or the end follows the name.
fn filtered(html: &str) -> String {
    const TAGS: [&str; 9] = [
        "title",
        "textarea",
        "style",
        "xmp",
        "iframe",
        "noembed",
        "noframes",
        "script",
        "plaintext",
    ];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let name = after.strip_prefix('/').unwrap_or(after);
        let hit = TAGS.iter().any(|tag| {
            name.len() >= tag.len()
                && name.as_bytes()[..tag.len()].eq_ignore_ascii_case(tag.as_bytes())
                && name
                    .as_bytes()
                    .get(tag.len())
                    .is_none_or(|byte| b" \t\n\r\x0b\x0c/>".contains(byte))
        });
        out.push_str(if hit { "&lt;" } else { "<" });
        rest = after;
    }
    out.push_str(rest);
    out
}
