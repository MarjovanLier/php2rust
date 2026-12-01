//! `json_encode()` of a document: a list, or a map of literal string keys, whose leaves are
//! strings, ints, bools and null, written by the helper `php_json_encode` (P2R-890).

use heck::ToSnakeCase;
use mago_span::HasSpan;
use mago_syntax::cst::*;
use mago_syntax::walker::Walker;

use super::Converter;
use super::helpers::Helper;
use super::lists::unparenthesized;
use crate::printer::RExpr;
use crate::types::RustType;

/// The stop of a document outside the forms of P2R-890.
pub(super) const DOCUMENT: &str = "json_encode() converts only a list or a map of string keys of strings, ints, bools, null and such arrays (P2R-890)";

/// The stop of flags other than the three P2R-890 reads.
const FLAGS: &str = "json_encode() converts only with JSON_UNESCAPED_SLASHES, JSON_PRETTY_PRINT and JSON_UNESCAPED_UNICODE as its flags (P2R-890)";

/// The documents of one function body: each variable that holds one, by its PHP name, with
/// true for a map, and the start of each array literal assigned to such a variable (P2R-890).
#[derive(Clone, Debug, Default)]
pub(super) struct Documents {
    variables: Vec<(Vec<u8>, bool)>,
    literals: Vec<(u32, bool)>,
}

impl Documents {
    /// True for a map, false for a list, `None` for a variable that holds no document.
    pub(super) fn kind(&self, name: &[u8]) -> Option<bool> {
        self.variables
            .iter()
            .find(|(other, _)| other == name)
            .map(|(_, map)| *map)
    }

    pub(super) fn literal(&self, start: u32) -> Option<bool> {
        self.literals
            .iter()
            .find(|(other, _)| *other == start)
            .map(|(_, map)| *map)
    }
}

/// The writes and `json_encode()` calls of a body, which decide its documents.
#[derive(Default)]
struct Writes<'ast, 'arena> {
    encoded: Vec<&'ast Expression<'arena>>,
    /// Each write `$v = ..` (`None`), `$v[] = ..` (`Some(false)`) or `$v['k'] = ..`
    /// (`Some(true)`), with its variable and value.
    writes: Vec<(&'ast [u8], Option<bool>, &'ast Expression<'arena>)>,
}

struct Collect;

impl<'ast, 'arena> Walker<'ast, 'arena, Writes<'ast, 'arena>> for Collect {
    fn walk_in_function_call(
        &self,
        call: &'ast FunctionCall<'arena>,
        found: &mut Writes<'ast, 'arena>,
    ) {
        if matches!(call.function, Expression::Identifier(name)
            if name.value().eq_ignore_ascii_case(b"json_encode") || name.value().eq_ignore_ascii_case(b"\\json_encode"))
            && let Some(Argument::Positional(first)) = call.argument_list.arguments.first()
        {
            found.encoded.push(first.value);
        }
    }

    fn walk_in_assignment(
        &self,
        assignment: &'ast Assignment<'arena>,
        found: &mut Writes<'ast, 'arena>,
    ) {
        if !matches!(assignment.operator, AssignmentOperator::Assign(_)) {
            return;
        }
        let written = match assignment.lhs {
            Expression::Variable(Variable::Direct(variable)) => Some((variable.name, None)),
            Expression::ArrayAppend(append) => match append.array {
                Expression::Variable(Variable::Direct(variable)) => {
                    Some((variable.name, Some(false)))
                }
                _ => None,
            },
            Expression::ArrayAccess(access) => match access.array {
                Expression::Variable(Variable::Direct(variable)) => {
                    Some((variable.name, Some(true)))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some((name, kind)) = written {
            found.writes.push((name, kind, assignment.rhs));
        }
    }
}

/// The variables whose values `value` takes into a document: a variable itself, the values
/// and spreads of an array literal, and the list `array_map()` maps.
fn document_variables<'a>(value: &Expression<'a>, into: &mut Vec<&'a [u8]>) {
    match unparenthesized(value) {
        Expression::Variable(Variable::Direct(variable)) => into.push(variable.name),
        Expression::Array(array) => {
            for element in array.elements.iter() {
                match element {
                    ArrayElement::Value(item) => document_variables(item.value, into),
                    ArrayElement::KeyValue(pair) => document_variables(pair.value, into),
                    ArrayElement::Variadic(spread) => document_variables(spread.value, into),
                    ArrayElement::Missing(_) => {}
                }
            }
        }
        Expression::Call(Call::Function(call))
            if matches!(call.function, Expression::Identifier(name)
                if name.value().eq_ignore_ascii_case(b"array_map")) =>
        {
            if let Some(Argument::Positional(list)) = call.argument_list.arguments.get(1) {
                document_variables(list.value, into);
            }
        }
        _ => {}
    }
}

/// The documents of a function body: the variables whose values reach a `json_encode()`,
/// directly or through other documents, each a map where a literal or a write names keys
/// and a list otherwise; a variable written both ways holds none (P2R-890).
pub(super) fn documents(statements: &[&Statement<'_>]) -> Documents {
    let mut found = Writes::default();
    for statement in statements {
        Collect.walk_statement(statement, &mut found);
    }
    let mut names: Vec<&[u8]> = Vec::new();
    for value in &found.encoded {
        document_variables(value, &mut names);
    }
    let mut at = 0;
    while at < names.len() {
        let name = names[at];
        for (written, _, value) in &found.writes {
            if *written == name {
                let mut more = Vec::new();
                document_variables(value, &mut more);
                for other in more {
                    if !names.contains(&other) {
                        names.push(other);
                    }
                }
            }
        }
        at += 1;
    }
    let mut documents = Documents::default();
    for name in names {
        let keyed_literal = |value: &Expression<'_>| match unparenthesized(value) {
            Expression::Array(array) => array
                .elements
                .iter()
                .any(|element| matches!(element, ArrayElement::KeyValue(_))),
            _ => false,
        };
        let mut map = false;
        let mut list = false;
        for (written, kind, value) in &found.writes {
            if *written != name {
                continue;
            }
            match kind {
                Some(true) => map = true,
                Some(false) => list = true,
                None if keyed_literal(value) => map = true,
                None => {
                    if matches!(unparenthesized(value), Expression::Array(array) if !array.elements.is_empty())
                    {
                        list = true;
                    }
                }
            }
        }
        // A variable written as a map and as a list holds no document, so its uses stop.
        if map && list {
            continue;
        }
        documents.variables.push((name.to_vec(), map));
        for (written, kind, value) in &found.writes {
            if *written == name
                && kind.is_none()
                && let Expression::Array(array) = unparenthesized(value)
            {
                documents.literals.push((array.span().start.offset, map));
            }
        }
    }
    documents
}

/// True for a string that PHP turns into an int key: `0`, or a decimal integer without a
/// leading zero or `+` that fits in an int.
fn int_key(key: &str) -> bool {
    let digits = key.strip_prefix('-').unwrap_or(key);
    let canonical = key == "0"
        || (!digits.is_empty()
            && !digits.starts_with('0')
            && digits.bytes().all(|byte| byte.is_ascii_digit()));
    canonical && key.parse::<i64>().is_ok()
}

impl Converter<'_> {
    /// `json_encode(<document>)` or `json_encode(<document>, <flags>)` (P2R-890).
    pub(super) fn json_encode(
        &mut self,
        call: &FunctionCall<'_>,
        node: &Expression<'_>,
    ) -> Option<(RExpr, RustType)> {
        let arguments = self.list_arguments(&call.argument_list, node, (1, 2), DOCUMENT)?;
        let flags = match arguments.get(1) {
            Some(flags) => match json_flags(flags) {
                Some(flags) => flags,
                None => {
                    self.refuse(*flags, FLAGS);
                    return None;
                }
            },
            None => 0,
        };
        // A literal, or a variable that holds a document.
        let document = match unparenthesized(arguments[0]) {
            Expression::Array(_) => self.json_document(arguments[0], None)?,
            _ => {
                let (value, ty) = self.expression(arguments[0])?;
                if ty != RustType::Json {
                    self.refuse(arguments[0], DOCUMENT);
                    return None;
                }
                value
            }
        };
        Some((
            self.helper_call(
                Helper::PhpJsonEncode,
                vec![
                    RExpr::Raw(format!("&{}", crate::printer::expr(&document, false))),
                    RExpr::Raw(flags.to_string()),
                ],
            ),
            RustType::String,
        ))
    }

    /// The array literal that a document variable takes (P2R-890), with its kind.
    pub(super) fn json_literal(
        &mut self,
        expression: &Expression<'_>,
        map: bool,
    ) -> Option<(RExpr, RustType)> {
        self.json_document(expression, Some(map))
            .map(|document| (document, RustType::Json))
    }

    /// An array literal as a `PhpJson` list or map; `map` gives the kind of an empty one
    /// (P2R-890).
    fn json_document(&mut self, expression: &Expression<'_>, map: Option<bool>) -> Option<RExpr> {
        let Expression::Array(array) = unparenthesized(expression) else {
            self.refuse(expression, DOCUMENT);
            return None;
        };
        let keyed = map.unwrap_or(false)
            || array
                .elements
                .iter()
                .any(|element| matches!(element, ArrayElement::KeyValue(_)));
        let mut items = Vec::new();
        let mut keys: Vec<&str> = Vec::new();
        // A spread splits a list into groups that `concat()` joins.
        let mut groups: Vec<String> = Vec::new();
        for element in array.elements.iter() {
            match element {
                ArrayElement::Value(value) if !keyed => {
                    items.push(self.json_value(value.value)?);
                }
                ArrayElement::Variadic(spread) if !keyed => {
                    let (value, ty) = self.expression(spread.value)?;
                    let list = matches!(unparenthesized(spread.value), Expression::Variable(Variable::Direct(variable))
                        if self.json.kind(variable.name) == Some(false));
                    if ty != RustType::Json || !list {
                        self.refuse(spread.value, DOCUMENT);
                        return None;
                    }
                    let before: Vec<String> = items
                        .drain(..)
                        .map(|item| crate::printer::expr(&item, false))
                        .collect();
                    groups.push(format!("vec![{}]", before.join(", ")));
                    groups.push(format!("{}.items()", crate::printer::expr(&value, true)));
                }
                ArrayElement::KeyValue(pair) if keyed => {
                    let key = match unparenthesized(pair.key) {
                        Expression::Literal(Literal::String(text)) => {
                            text.value.and_then(|text| std::str::from_utf8(text).ok())
                        }
                        _ => None,
                    };
                    let Some(key) = key.filter(|key| !int_key(key) && !keys.contains(key)) else {
                        self.refuse(pair.key, DOCUMENT);
                        return None;
                    };
                    keys.push(key);
                    let value = self.json_value(pair.value)?;
                    items.push(RExpr::Raw(format!(
                        "({}.to_owned(), {})",
                        crate::printer::quote(key),
                        crate::printer::expr(&value, false)
                    )));
                }
                _ => {
                    self.refuse(expression, DOCUMENT);
                    return None;
                }
            }
        }
        let kind = if keyed { "Map" } else { "List" };
        let items: Vec<String> = items
            .iter()
            .map(|item| crate::printer::expr(item, false))
            .collect();
        if groups.is_empty() {
            return Some(RExpr::Raw(format!(
                "PhpJson::{kind}(vec![{}])",
                items.join(", ")
            )));
        }
        groups.push(format!("vec![{}]", items.join(", ")));
        Some(RExpr::Raw(format!(
            "PhpJson::List([{}].concat())",
            groups.join(", ")
        )))
    }

    /// `$v['<key>']` of a map variable or of the item of `array_map()`, as the key's value
    /// (P2R-890); `None` for any other expression.
    fn json_element(&mut self, expression: &Expression<'_>) -> Option<Option<RExpr>> {
        let Expression::ArrayAccess(access) = unparenthesized(expression) else {
            return None;
        };
        let Expression::Variable(Variable::Direct(variable)) = unparenthesized(access.array) else {
            return None;
        };
        let item = self
            .json_item
            .as_ref()
            .filter(|(name, _)| name.as_slice() == variable.name)
            .map(|(_, rust)| rust.clone());
        if item.is_none() && self.json.kind(variable.name) != Some(true) {
            return None;
        }
        let key = match unparenthesized(access.index) {
            Expression::Literal(Literal::String(text)) => {
                text.value.and_then(|text| std::str::from_utf8(text).ok())
            }
            _ => None,
        };
        let Some(key) = key else {
            self.refuse(expression, DOCUMENT);
            return Some(None);
        };
        let holder = match item {
            Some(rust) => rust,
            None => {
                let Some((value, _)) = self.expression(access.array) else {
                    return Some(None);
                };
                crate::printer::expr(&value, true)
            }
        };
        Some(Some(RExpr::Raw(format!(
            "{holder}.get({})",
            crate::printer::quote(key)
        ))))
    }

    /// `array_map(fn($x) => <document>, $list)` of a list variable (P2R-890).
    fn json_map(&mut self, expression: &Expression<'_>) -> Option<Option<RExpr>> {
        let Expression::Call(Call::Function(call)) = unparenthesized(expression) else {
            return None;
        };
        if !self.calls_built_in(call, b"array_map") {
            return None;
        }
        let arguments: Vec<&Expression<'_>> = call
            .argument_list
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Positional(argument) if argument.ellipsis.is_none() => {
                    Some(argument.value)
                }
                _ => None,
            })
            .collect();
        let (Some(Expression::ArrowFunction(arrow)), Some(list), 2) = (
            arguments.first().map(|first| unparenthesized(first)),
            arguments.get(1),
            call.argument_list.arguments.len(),
        ) else {
            self.refuse(expression, DOCUMENT);
            return Some(None);
        };
        let list_variable = matches!(unparenthesized(list), Expression::Variable(Variable::Direct(variable))
            if self.json.kind(variable.name) == Some(false));
        let [parameter] = arrow.parameter_list.parameters.as_slice() else {
            self.refuse(expression, DOCUMENT);
            return Some(None);
        };
        if !list_variable
            || parameter.hint.is_some()
            || parameter.default_value.is_some()
            || parameter.ampersand.is_some()
            || parameter.ellipsis.is_some()
            || arrow.ampersand.is_some()
            || arrow.r#static.is_some()
        {
            self.refuse(expression, DOCUMENT);
            return Some(None);
        }
        let Some((list, _)) = self.expression(list) else {
            return Some(None);
        };
        let rust = String::from_utf8_lossy(&parameter.variable.name[1..]).to_snake_case();
        let outer = self
            .json_item
            .replace((parameter.variable.name.to_vec(), rust.clone()));
        let mapped = self.json_document(arrow.expression, None);
        self.json_item = outer;
        let Some(mapped) = mapped else {
            return Some(None);
        };
        Some(Some(RExpr::Raw(format!(
            "PhpJson::List({}.items().into_iter().map(|{rust}| {}).collect())",
            crate::printer::expr(&list, true),
            crate::printer::expr(&mapped, false)
        ))))
    }

    /// `$v[] = <value>` on a list document and `$v['<key>'] = <value>` on a map document
    /// (P2R-890); `None` for any other target.
    pub(super) fn json_write(
        &mut self,
        expression: &Expression<'_>,
        target: &Expression<'_>,
        operator: Option<&str>,
        value: Option<&Expression<'_>>,
    ) -> Option<Option<String>> {
        let (variable, index) = match target {
            Expression::ArrayAppend(append) => match unparenthesized(append.array) {
                Expression::Variable(Variable::Direct(variable)) => (variable, None),
                _ => return None,
            },
            Expression::ArrayAccess(access) => match unparenthesized(access.array) {
                Expression::Variable(Variable::Direct(variable)) => (variable, Some(access.index)),
                _ => return None,
            },
            _ => return None,
        };
        let map = self.json.kind(variable.name)?;
        let key = match index {
            None => None,
            Some(index) => match unparenthesized(index) {
                Expression::Literal(Literal::String(text)) => text
                    .value
                    .and_then(|text| std::str::from_utf8(text).ok())
                    .filter(|key| !int_key(key)),
                _ => None,
            },
        };
        let (Some("="), Some(value), Some(var)) = (operator, value, self.lookup(variable)) else {
            self.refuse(expression, DOCUMENT);
            return Some(None);
        };
        if map != key.is_some() || (index.is_some() && key.is_none()) {
            self.refuse(expression, DOCUMENT);
            return Some(None);
        }
        let value = self.json_value(value);
        // The write reads the document and changes it in place, a method call that Rust
        // never reports as an unused value, so the changed document counts as read too
        // (P2R-35).
        self.variables.read(var, variable.span);
        self.record_write(variable);
        self.variables.read(var, variable.span);
        // The value's own stop is the problem.
        let Some(value) = value else {
            return Some(None);
        };
        let value = crate::printer::expr(&value, false);
        let name = self.variables.name_of(var).to_owned();
        Some(Some(match key {
            Some(key) => format!("{name}.set({}, {value});", crate::printer::quote(key)),
            None => format!("{name}.push({value});"),
        }))
    }

    /// A value inside a document: an array literal, null, or a string, int or bool, also one
    /// that may be null (P2R-890).
    fn json_value(&mut self, expression: &Expression<'_>) -> Option<RExpr> {
        match unparenthesized(expression) {
            Expression::Array(_) => return self.json_document(expression, None),
            Expression::Literal(Literal::Null(_)) => {
                return Some(RExpr::Raw("PhpJson::Null".to_owned()));
            }
            _ => {}
        }
        if let Some(element) = self.json_element(expression) {
            return element;
        }
        if let Some(mapped) = self.json_map(expression) {
            return mapped;
        }
        let (value, ty) = self.expression(expression)?;
        let wrap =
            |variant: &str, value: RExpr| RExpr::Call(format!("PhpJson::{variant}"), vec![value]);
        let map_or = |value: RExpr, null_or: &str| {
            RExpr::MethodCall(
                Box::new(value),
                "map_or".into(),
                vec![
                    RExpr::Path("PhpJson::Null".to_owned()),
                    RExpr::Raw(null_or.to_owned()),
                ],
            )
        };
        Some(match &ty {
            // PHP copies an array where it goes into another (P2R-890).
            RustType::Json => RExpr::Method(Box::new(value), "clone"),
            RustType::String => wrap("Text", RExpr::Method(Box::new(value), "to_string")),
            RustType::I64 => wrap("Int", value),
            RustType::Bool => wrap("Bool", value),
            RustType::Option(inner) => match **inner {
                RustType::String => map_or(
                    RExpr::Method(Box::new(value), "as_ref"),
                    "|text| PhpJson::Text(text.to_string())",
                ),
                RustType::I64 => map_or(value, "PhpJson::Int"),
                RustType::Bool => map_or(value, "PhpJson::Bool"),
                _ => {
                    self.refuse(expression, DOCUMENT);
                    return None;
                }
            },
            _ => {
                self.refuse(expression, DOCUMENT);
                return None;
            }
        })
    }
}

/// The bits of `JSON_UNESCAPED_SLASHES` (1), `JSON_PRETTY_PRINT` (2) and
/// `JSON_UNESCAPED_UNICODE` (4) that `flags` names with `|`, or `0`; `None` for anything else.
fn json_flags(flags: &Expression<'_>) -> Option<u8> {
    match unparenthesized(flags) {
        Expression::Literal(Literal::Integer(integer)) if integer.value == Some(0) => Some(0),
        Expression::ConstantAccess(access) => {
            let name = String::from_utf8_lossy(access.name.value());
            match name.trim_start_matches('\\') {
                "JSON_UNESCAPED_SLASHES" => Some(1),
                "JSON_PRETTY_PRINT" => Some(2),
                "JSON_UNESCAPED_UNICODE" => Some(4),
                _ => None,
            }
        }
        Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::BitwiseOr(_)) => {
            Some(json_flags(binary.lhs)? | json_flags(binary.rhs)?)
        }
        _ => None,
    }
}
