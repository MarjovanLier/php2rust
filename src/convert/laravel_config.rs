//! Laravel's own config files in a site: read in closed forms (P2R-750), and the keys the
//! converted server uses written as Rust that evaluates them at start (P2R-751).

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_span::{HasSpan, Span};
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file;

use super::lists::unparenthesized;
use crate::printer;

pub const FORM: &str =
    "this config value is outside the forms the tool reads in Laravel's config files (P2R-750)";

/// The keys of `app`, `session` and `logging` that the converted site evaluates (P2R-751,
/// P2R-752, P2R-910).
pub const EVALUATED: [(&str, &[&str]); 3] = [
    (
        "app",
        &[
            "name",
            "env",
            "debug",
            "key",
            "cipher",
            "previous_keys",
            "asset_url",
            "timezone",
        ],
    ),
    (
        "session",
        &[
            "driver",
            "lifetime",
            "expire_on_close",
            "encrypt",
            "connection",
            "table",
            "store",
            "lottery",
            "cookie",
            "path",
            "domain",
            "secure",
            "http_only",
            "same_site",
            "partitioned",
        ],
    ),
    // The channel that `Log` writes to (P2R-910).
    (
        "logging",
        &[
            "default",
            "channels.stack.driver",
            "channels.stack.channels",
            "channels.single.driver",
            "channels.single.path",
            "channels.single.level",
            "channels.single.replace_placeholders",
        ],
    ),
];

/// The keys the converted site evaluates from the site's own file only, where it has one:
/// Sentry reports to its DSN, which the converted server does not (ADR 0018, P2R-752).
pub const OWN_ONLY: [(&str, &[&str]); 1] = [("sentry", &["dsn"])];

/// A problem of a config file: its span and its message.
pub type Fault = (Span, String);

/// Reads the config file `name` (`app`, `session`, ..): with `checked`, every value must be
/// in the forms of P2R-750; the keys of `EVALUATED` for `name` come back as Rust that gives
/// their value (P2R-751). A key that the file lacks is left out.
pub fn read(file: &File, name: &str, checked: bool) -> Result<Vec<(String, String)>, Fault> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    if let Some(error) = program.errors.first() {
        return Err((error.span(), FORM.to_owned()));
    }
    let mut array = None;
    for statement in program.statements.iter() {
        match statement {
            Statement::OpeningTag(_) | Statement::Use(_) | Statement::Declare(_) => {}
            Statement::Return(Return {
                value: Some(value), ..
            }) if array.is_none() => match unparenthesized(value) {
                Expression::Array(found) => array = Some(found),
                other => return Err((other.span(), FORM.to_owned())),
            },
            other => return Err((other.span(), FORM.to_owned())),
        }
    }
    let Some(array) = array else {
        return Err((program.span(), FORM.to_owned()));
    };
    // Only Octane's own server reads its config, which the Rust server replaces (ADR 0018,
    // decision 11).
    if checked && name != "octane" {
        valid(&Expression::Array(array.clone()))?;
    }
    // The response cache must keep the package's own classes (P2R-772).
    if name == "responsecache" {
        package_classes(program, array, source_text(file))?;
    }
    let wanted = EVALUATED
        .iter()
        .chain(&OWN_ONLY)
        .chain(&PACKAGES.map(|(file, _, keys)| (file, keys)))
        .find(|(file, _)| *file == name)
        .map_or(&[][..], |(_, keys)| *keys);
    // A top-level key in the file's order, then a nested key such as `cache.lifetime_in_seconds`.
    let top: Vec<&str> = array
        .elements
        .iter()
        .filter_map(|element| match element {
            ArrayElement::KeyValue(pair) => match unparenthesized(pair.key) {
                Expression::Literal(Literal::String(key)) => {
                    key.value.and_then(|key| std::str::from_utf8(key).ok())
                }
                _ => None,
            },
            _ => None,
        })
        .filter(|key| wanted.contains(key))
        .collect();
    let nested = wanted.iter().copied().filter(|key| key.contains('.'));
    let mut values = Vec::new();
    for key in top.into_iter().chain(nested) {
        let Some(value) = entry(array, key) else {
            continue;
        };
        let rust = evaluated(value).map_err(|span| {
            (
                span,
                format!(
                    "config key {name}.{key} is outside the forms the converted site evaluates (P2R-751)"
                ),
            )
        })?;
        values.push((format!("{name}.{key}"), rust));
    }
    Ok(values)
}

/// The config files of packages that the converted site evaluates: the name, the
/// package's own copy below the site, and the keys (P2R-772).
pub const PACKAGES: [(&str, &str, &[&str]); 1] = [(
    "responsecache",
    "vendor/spatie/laravel-responsecache/config/responsecache.php",
    &[
        "enabled",
        "cache.store",
        "cache.lifetime_in_seconds",
        "minimum_requests.count",
        "bypass.header_name",
        "bypass.header_value",
        "debug.enabled",
        "excluded_request_headers",
        "ignored_query_parameters",
    ],
)];

/// The top-level string keys of the array a config file returns, in order; empty when the
/// file is not in that form.
pub fn top_keys(file: &File) -> Vec<String> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    program
        .statements
        .iter()
        .find_map(|statement| match statement {
            Statement::Return(Return {
                value: Some(value), ..
            }) => match unparenthesized(value) {
                Expression::Array(array) => Some(
                    array
                        .elements
                        .iter()
                        .filter_map(|element| match element {
                            ArrayElement::KeyValue(pair) => match unparenthesized(pair.key) {
                                Expression::Literal(Literal::String(key)) => key
                                    .value
                                    .map(|key| String::from_utf8_lossy(key).into_owned()),
                                _ => None,
                            },
                            _ => None,
                        })
                        .collect(),
                ),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or_default()
}

/// The options of a config file that Laravel merges one level deeper than its top-level
/// keys, as Laravel 13.44.1's `LoadConfiguration::mergeableOptions` lists them (P2R-753).
pub fn mergeable(name: &str) -> &'static [&'static str] {
    match name {
        "auth" => &["guards", "providers", "passwords"],
        "broadcasting" | "database" | "queue" => &["connections"],
        "cache" => &["stores"],
        "filesystems" => &["disks"],
        "logging" => &["channels"],
        "mail" => &["mailers"],
        _ => &[],
    }
}

/// True when the config file's array holds the dotted `key`, at any value (P2R-753).
/// The text of the string literal under the dotted `key` of a file that returns an array,
/// such as one of Laravel's language files; `None` for another value or a missing key
/// (P2R-796).
pub fn literal_key(file: &File, key: &str) -> Option<String> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    program
        .statements
        .iter()
        .find_map(|statement| match statement {
            Statement::Return(Return {
                value: Some(value), ..
            }) => match unparenthesized(value) {
                Expression::Array(array) => entry(array, key)
                    .and_then(|value| literal_text(value))
                    .map(|text| String::from_utf8_lossy(text).into_owned()),
                _ => None,
            },
            _ => None,
        })
}

/// The string keys of the array under the top-level `key` of a config file, in order, such
/// as the disks of `filesystems.php` (P2R-785).
pub fn nested_keys(file: &File, key: &str) -> Vec<String> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let mut keys = Vec::new();
    for statement in program.statements.iter() {
        let Statement::Return(Return {
            value: Some(value), ..
        }) = statement
        else {
            continue;
        };
        let Expression::Array(array) = unparenthesized(value) else {
            continue;
        };
        let Some(Expression::Array(inner)) = entry(array, key).map(unparenthesized) else {
            continue;
        };
        for element in inner.elements.iter() {
            if let ArrayElement::KeyValue(pair) = element
                && let Some(name) = literal_text(pair.key)
            {
                keys.push(String::from_utf8_lossy(name).into_owned());
            }
        }
    }
    keys
}

/// True when the site keeps Laravel's default class aliases: its `config/app.php` is
/// missing or sets no `aliases` key (P2R-784).
pub fn default_aliases(input: &std::path::Path) -> bool {
    std::fs::read(input.join("config/app.php")).map_or(true, |source| {
        let file = File::ephemeral(
            std::borrow::Cow::Borrowed(b"app.php"),
            std::borrow::Cow::Owned(source),
        );
        !has_key(&file, "aliases")
    })
}

pub fn has_key(file: &File, key: &str) -> bool {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    program.statements.iter().any(|statement| match statement {
        Statement::Return(Return {
            value: Some(value), ..
        }) => match unparenthesized(value) {
            Expression::Array(array) => entry(array, key).is_some(),
            _ => false,
        },
        _ => false,
    })
}

/// The value of the dotted `key` of a config file as Rust that evaluates it: `Ok(None)` when
/// the file lacks it, `Err(())` for an array or a value outside the forms the site
/// evaluates (P2R-753).
#[allow(clippy::result_unit_err)]
pub fn scalar_key(file: &File, key: &str) -> Result<Option<String>, ()> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let array = program
        .statements
        .iter()
        .find_map(|statement| match statement {
            Statement::Return(Return {
                value: Some(value), ..
            }) => match unparenthesized(value) {
                Expression::Array(array) => Some(array),
                _ => None,
            },
            _ => None,
        })
        .ok_or(())?;
    let Some(value) = entry(array, key) else {
        return Ok(None);
    };
    // An array, also as `env()`'s default, which `(string)` writes as `Array`.
    let array =
        |expression: &Expression<'_>| matches!(unparenthesized(expression), Expression::Array(_));
    let default_array = match unparenthesized(value) {
        Expression::Call(Call::Function(call)) => arguments(&call.argument_list)
            .is_some_and(|given| given.iter().any(|argument| array(argument))),
        _ => false,
    };
    if array(value) || default_array {
        return Err(());
    }
    evaluated(value).map(Some).map_err(|_| ())
}

/// The span of `stores.file.path` in a site's `config/cache.php` when it is anything but
/// `storage_path('framework/cache/data')`, where the response cache keeps its entries
/// (P2R-772). A file without the key keeps Laravel's own path.
pub fn moved_file_store(file: &File) -> Option<Span> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let array = program
        .statements
        .iter()
        .find_map(|statement| match statement {
            Statement::Return(Return {
                value: Some(value), ..
            }) => match unparenthesized(value) {
                Expression::Array(array) => Some(array),
                _ => None,
            },
            _ => None,
        })?;
    let path = entry(array, "stores.file.path")?;
    let stock = match unparenthesized(path) {
        Expression::Call(Call::Function(call)) => {
            matches!(call.function, Expression::Identifier(name) if name_of(name) == "storage_path")
                && matches!(arguments(&call.argument_list).as_deref(), Some([argument])
                    if literal_text(argument) == Some(b"framework/cache/data".as_slice()))
        }
        _ => false,
    };
    (!stock).then(|| path.span())
}

/// The value of the dotted key `key` in `array`, through nested arrays.
fn entry<'a>(array: &'a Array<'a>, key: &str) -> Option<&'a Expression<'a>> {
    let (first, rest) = match key.split_once('.') {
        Some((first, rest)) => (first, Some(rest)),
        None => (key, None),
    };
    let value = array.elements.iter().find_map(|element| match element {
        ArrayElement::KeyValue(pair) => match unparenthesized(pair.key) {
            Expression::Literal(Literal::String(text)) if text.value == Some(first.as_bytes()) => {
                Some(pair.value)
            }
            _ => None,
        },
        _ => None,
    })?;
    match (rest, unparenthesized(value)) {
        (None, _) => Some(value),
        (Some(rest), Expression::Array(inner)) => entry(inner, rest),
        _ => None,
    }
}

/// The source of a file, for the text of its `use` statements.
fn source_text(file: &File) -> &str {
    std::str::from_utf8(&file.contents).unwrap_or_default()
}

/// Checks that `config/responsecache.php` keeps the package's profile, hasher, serializer
/// and its one replacer, by the names its `use` statements give them (P2R-772).
fn package_classes(program: &Program<'_>, array: &Array<'_>, source: &str) -> Result<(), Fault> {
    // `use A\B\C;` maps `c` to `a\b\c`.
    let mut imports = Vec::new();
    for statement in program.statements.iter() {
        if let Statement::Use(using) = statement {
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
    }
    let class_of = |expression: &Expression<'_>| -> Option<String> {
        let Expression::Access(Access::ClassConstant(access)) = unparenthesized(expression) else {
            return None;
        };
        let Expression::Identifier(name) = access.class else {
            return None;
        };
        let written = String::from_utf8_lossy(name.value()).to_ascii_lowercase();
        Some(match written.strip_prefix('\\') {
            Some(full) => full.to_owned(),
            None => imports
                .iter()
                .find(|(short, _)| *short == written)
                .map_or(written.clone(), |(_, full)| full.clone()),
        })
    };
    let package = "spatie\\responsecache\\";
    for (key, expected) in [
        (
            "cache_profile",
            "cacheprofiles\\cacheallsuccessfulgetrequests",
        ),
        ("hasher", "hasher\\defaulthasher"),
        ("serializer", "serializers\\jsonserializer"),
    ] {
        if let Some(value) = entry(array, key)
            && class_of(value) != Some(format!("{package}{expected}"))
        {
            return Err((value.span(), PACKAGE_CLASS.to_owned()));
        }
    }
    if let Some(value) = entry(array, "replacers") {
        let one = match unparenthesized(value) {
            Expression::Array(list) => {
                let items: Vec<_> = list.elements.iter().collect();
                matches!(items.as_slice(), [ArrayElement::Value(item)]
                    if class_of(item.value) == Some(format!("{package}replacers\\csrftokenreplacer")))
            }
            _ => false,
        };
        if !one {
            return Err((value.span(), PACKAGE_CLASS.to_owned()));
        }
    }
    Ok(())
}

const PACKAGE_CLASS: &str = "the response cache converts only with the package's own profile, hasher, serializer and token replacer (P2R-772)";

/// The lowercase name a function call or a static call names, without a leading `\`.
fn name_of(identifier: &Identifier<'_>) -> String {
    let text = identifier.value();
    String::from_utf8_lossy(text.strip_prefix(b"\\").unwrap_or(text)).to_ascii_lowercase()
}

/// The positional arguments of a call, or `None` for a named or spread one.
fn arguments<'e, 'a>(list: &'e ArgumentList<'a>) -> Option<Vec<&'e Expression<'a>>> {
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

/// The text of a string literal.
fn literal_text<'a>(expression: &Expression<'a>) -> Option<&'a [u8]> {
    match unparenthesized(expression) {
        Expression::Literal(Literal::String(text)) => text.value,
        _ => None,
    }
}

/// True for `Str`, the facade class of Laravel's string helpers.
fn is_str(class: &Expression<'_>) -> bool {
    matches!(class, Expression::Identifier(name)
        if name_of(name).rsplit('\\').next() == Some("str"))
}

/// Checks that `expression` is in the forms of P2R-750; the error is the span of the first
/// value outside them.
fn valid(expression: &Expression<'_>) -> Result<(), Fault> {
    let fault = || Err((expression.span(), FORM.to_owned()));
    match unparenthesized(expression) {
        Expression::Literal(
            Literal::String(_)
            | Literal::Integer(_)
            | Literal::Float(_)
            | Literal::True(_)
            | Literal::False(_),
        )
        | Expression::Literal(Literal::Null(_)) => Ok(()),
        Expression::Array(array) => {
            for element in array.elements.iter() {
                match element {
                    ArrayElement::KeyValue(pair) => {
                        valid(pair.key)?;
                        valid(pair.value)?;
                    }
                    ArrayElement::Value(value) => valid(value.value)?,
                    ArrayElement::Variadic(spread) => valid(spread.value)?,
                    ArrayElement::Missing(_) => return fault(),
                }
            }
            Ok(())
        }
        Expression::UnaryPrefix(unary) => match unary.operator {
            UnaryPrefixOperator::StringCast(..)
            | UnaryPrefixOperator::IntCast(..)
            | UnaryPrefixOperator::FloatCast(..)
            | UnaryPrefixOperator::BoolCast(..) => valid(unary.operand),
            _ => fault(),
        },
        Expression::Binary(binary) => match binary.operator {
            BinaryOperator::StringConcat(_) => {
                valid(binary.lhs)?;
                valid(binary.rhs)
            }
            // A product of integer literals, such as a lifetime in seconds.
            BinaryOperator::Multiplication(_) => {
                let integer = |side: &Expression<'_>| {
                    matches!(
                        unparenthesized(side),
                        Expression::Literal(Literal::Integer(_)) | Expression::Binary(_)
                    )
                };
                if !integer(binary.lhs) || !integer(binary.rhs) {
                    return fault();
                }
                valid(binary.lhs)?;
                valid(binary.rhs)
            }
            _ => fault(),
        },
        Expression::Conditional(conditional) => {
            let Some(then) = conditional.then else {
                return fault();
            };
            let condition = match unparenthesized(conditional.condition) {
                Expression::Call(Call::Function(call)) => {
                    matches!(call.function, Expression::Identifier(name) if name_of(name) == "extension_loaded")
                        && matches!(arguments(&call.argument_list).as_deref(), Some([name]) if literal_text(name).is_some())
                }
                Expression::Binary(binary) => {
                    let version = matches!(binary.operator, BinaryOperator::GreaterThanOrEqual(_))
                        && matches!(unparenthesized(binary.lhs), Expression::ConstantAccess(constant)
                            if name_of(&constant.name) == "php_version_id")
                        && matches!(
                            unparenthesized(binary.rhs),
                            Expression::Literal(Literal::Integer(_))
                        );
                    // `env('<NAME>') === null` and `!==`, Sentry's test for a rate.
                    let unset = matches!(
                        binary.operator,
                        BinaryOperator::Identical(_) | BinaryOperator::NotIdentical(_)
                    ) && matches!(
                        unparenthesized(binary.rhs),
                        Expression::Literal(Literal::Null(_))
                    ) && matches!(unparenthesized(binary.lhs), Expression::Call(Call::Function(call))
                        if matches!(call.function, Expression::Identifier(name) if name_of(name) == "env")
                            && matches!(arguments(&call.argument_list).as_deref(), Some([name]) if literal_text(name).is_some()));
                    version || unset
                }
                _ => false,
            };
            if !condition {
                return fault();
            }
            valid(then)?;
            valid(conditional.r#else)
        }
        // Laravel's `logging.php` names syslog's facility by PHP's constant.
        Expression::ConstantAccess(constant) if name_of(&constant.name) == "log_user" => Ok(()),
        Expression::Access(Access::ClassConstant(access)) => match access.class {
            Expression::Identifier(_) => Ok(()),
            _ => fault(),
        },
        Expression::Call(Call::StaticMethod(call)) => {
            let method = match &call.method {
                ClassLikeMemberSelector::Identifier(name) => name.value.to_ascii_lowercase(),
                _ => return fault(),
            };
            let Some(given) = arguments(&call.argument_list) else {
                return fault();
            };
            let fits = is_str(call.class)
                && matches!(
                    (method.as_slice(), given.as_slice()),
                    (b"slug", [_] | [_, _]) | (b"snake", [_])
                );
            if !fits || given.get(1).is_some_and(|sep| literal_text(sep).is_none()) {
                return fault();
            }
            valid(given[0])
        }
        Expression::Call(Call::Function(call)) => {
            let Expression::Identifier(name) = call.function else {
                return fault();
            };
            let Some(given) = arguments(&call.argument_list) else {
                return fault();
            };
            match (name_of(name).as_str(), given.as_slice()) {
                ("env", [variable]) if literal_text(variable).is_some() => Ok(()),
                ("env", [variable, default]) if literal_text(variable).is_some() => valid(default),
                (
                    "storage_path" | "database_path" | "public_path" | "base_path"
                    | "resource_path",
                    [] | [_],
                ) if given.iter().all(|path| literal_text(path).is_some()) => Ok(()),
                ("explode", [separator, text]) if literal_text(separator).is_some() => valid(text),
                ("array_filter", [list]) => valid(list),
                ("parse_url", [url, part])
                    if matches!(unparenthesized(part), Expression::ConstantAccess(constant)
                        if name_of(&constant.name) == "php_url_host") =>
                {
                    valid(url)
                }
                _ => fault(),
            }
        }
        _ => fault(),
    }
}

/// The Rust of a key's value that the server evaluates at start, a
/// `Result<crate::php2rust::web::setting::Value, String>` (P2R-751); the error is the span of the
/// first value outside the evaluated forms.
/// The value of a product of integer literals that stays an `int` in PHP.
fn product(expression: &Expression<'_>) -> Option<i64> {
    match unparenthesized(expression) {
        Expression::Literal(Literal::Integer(integer)) => {
            integer.value.and_then(|value| i64::try_from(value).ok())
        }
        Expression::Binary(binary)
            if matches!(binary.operator, BinaryOperator::Multiplication(_)) =>
        {
            product(binary.lhs)?.checked_mul(product(binary.rhs)?)
        }
        _ => None,
    }
}

fn evaluated(expression: &Expression<'_>) -> Result<String, Span> {
    let fault = || Err(expression.span());
    let web = "crate::php2rust::web::setting";
    Ok(match unparenthesized(expression) {
        Expression::Literal(Literal::String(text)) => {
            let text = text.value.and_then(|text| std::str::from_utf8(text).ok());
            let Some(text) = text else {
                return fault();
            };
            format!(
                "Ok::<_, String>({web}::Value::Text({}.to_owned()))",
                printer::quote(text)
            )
        }
        Expression::Literal(Literal::Integer(integer)) => {
            let Some(value) = integer.value.filter(|value| i64::try_from(*value).is_ok()) else {
                return fault();
            };
            format!("Ok::<_, String>({web}::Value::Int({value}))")
        }
        Expression::Literal(Literal::True(_)) => {
            format!("Ok::<_, String>({web}::Value::Bool(true))")
        }
        Expression::Literal(Literal::False(_)) => {
            format!("Ok::<_, String>({web}::Value::Bool(false))")
        }
        Expression::Literal(Literal::Null(_)) => format!("Ok::<_, String>({web}::Value::Null)"),
        // A list of literals, or of the values a spread gives, in order (P2R-751).
        Expression::Array(array) => {
            let mut items = Vec::new();
            for element in array.elements.iter() {
                match element {
                    ArrayElement::Value(value)
                        if matches!(
                            unparenthesized(value.value),
                            Expression::Literal(Literal::String(_) | Literal::Integer(_))
                        ) =>
                    {
                        items.push(format!("items.push({}?);", evaluated(value.value)?));
                    }
                    ArrayElement::Variadic(spread) => items.push(format!(
                        "items.extend({web}::spread({}?)?);",
                        evaluated(spread.value)?
                    )),
                    _ => return fault(),
                }
            }
            format!(
                "{{ let mut items = Vec::new(); {} Ok::<_, String>({web}::Value::List(items)) }}",
                items.join(" ")
            )
        }
        Expression::UnaryPrefix(unary) => {
            let cast = match unary.operator {
                UnaryPrefixOperator::StringCast(..) => "to_text",
                UnaryPrefixOperator::IntCast(..) => "to_int",
                UnaryPrefixOperator::BoolCast(..) => "to_bool",
                _ => return fault(),
            };
            format!("{web}::{cast}({}?)", evaluated(unary.operand)?)
        }
        // A product of integer literals, such as `60 * 60 * 24 * 7` (P2R-772).
        Expression::Binary(binary)
            if matches!(binary.operator, BinaryOperator::Multiplication(_)) =>
        {
            let Some(value) = product(expression) else {
                return fault();
            };
            format!("Ok::<_, String>({web}::Value::Int({value}))")
        }
        Expression::Binary(binary)
            if matches!(binary.operator, BinaryOperator::StringConcat(_)) =>
        {
            format!(
                "{web}::joined({}?, {}?)",
                evaluated(binary.lhs)?,
                evaluated(binary.rhs)?
            )
        }
        Expression::Call(Call::StaticMethod(call)) if is_str(call.class) => {
            let method = match &call.method {
                ClassLikeMemberSelector::Identifier(name) => name.value.to_ascii_lowercase(),
                _ => return fault(),
            };
            let given = arguments(&call.argument_list).unwrap_or_default();
            match (method.as_slice(), given.as_slice()) {
                (b"slug", [text]) => format!("{web}::slug({}?, \"-\")", evaluated(text)?),
                (b"slug", [text, separator]) => {
                    let Some(separator) =
                        literal_text(separator).and_then(|text| std::str::from_utf8(text).ok())
                    else {
                        return fault();
                    };
                    format!(
                        "{web}::slug({}?, {})",
                        evaluated(text)?,
                        printer::quote(separator)
                    )
                }
                (b"snake", [text]) => format!("{web}::snake({}?)", evaluated(text)?),
                _ => return fault(),
            }
        }
        Expression::Call(Call::Function(call)) => {
            let Expression::Identifier(name) = call.function else {
                return fault();
            };
            let given = arguments(&call.argument_list).unwrap_or_default();
            fn text<'a>(expression: &Expression<'a>) -> Option<&'a str> {
                literal_text(expression).and_then(|text| std::str::from_utf8(text).ok())
            }
            match (name_of(name).as_str(), given.as_slice()) {
                ("env", [variable]) => {
                    let Some(variable) = text(variable) else {
                        return fault();
                    };
                    format!(
                        "{web}::laravel_env({}, || Ok({web}::Value::Null))",
                        printer::quote(variable)
                    )
                }
                ("env", [variable, default]) => {
                    let Some(variable) = text(variable) else {
                        return fault();
                    };
                    format!(
                        "{web}::laravel_env({}, || {})",
                        printer::quote(variable),
                        evaluated(default)?
                    )
                }
                ("explode", [separator, value]) => {
                    let Some(separator) = text(separator).filter(|text| !text.is_empty()) else {
                        return fault();
                    };
                    format!(
                        "{web}::explode({}, {}?)",
                        printer::quote(separator),
                        evaluated(value)?
                    )
                }
                ("array_filter", [list]) => {
                    format!("{web}::array_filter({}?)", evaluated(list)?)
                }
                // Where the `single` log channel writes (P2R-910).
                ("storage_path", [path]) => {
                    let Some(path) = text(path) else {
                        return fault();
                    };
                    format!("{web}::storage_path({})", printer::quote(path))
                }
                // Laravel's own `config/mail.php` greets with `APP_URL`'s host (P2R-921).
                ("parse_url", [value, component])
                    if matches!(unparenthesized(component), Expression::ConstantAccess(access)
                        if access.name.value() == b"PHP_URL_HOST") =>
                {
                    format!("{web}::url_host({}?)", evaluated(value)?)
                }
                // Laravel's own `config/filesystems.php` trims `APP_URL` (P2R-785).
                ("rtrim", [value, characters]) => {
                    // PHP reads the characters as bytes, and `..` as a range.
                    let Some(characters) =
                        text(characters).filter(|text| text.is_ascii() && !text.contains(".."))
                    else {
                        return fault();
                    };
                    format!(
                        "{web}::rtrim({}?, {})",
                        evaluated(value)?,
                        printer::quote(characters)
                    )
                }
                _ => return fault(),
            }
        }
        _ => return fault(),
    })
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use mago_database::file::File;

    use super::*;

    fn file(source: &str) -> File {
        File::ephemeral(
            Cow::Borrowed(b"config/session.php"),
            Cow::Owned(source.as_bytes().to_vec()),
        )
    }

    #[test]
    fn a_stock_session_file_reads_and_gives_its_cookie() {
        let source = "<?php\n\nuse Illuminate\\Support\\Str;\n\nreturn [\n    'driver' => env('SESSION_DRIVER', 'database'),\n    'files' => storage_path('framework/sessions'),\n    'cookie' => env('SESSION_COOKIE', Str::snake((string) env('APP_NAME', 'laravel')).'_session'),\n    'lottery' => [2, 100],\n];\n";
        let values = read(&file(source), "session", true).expect("in the forms");
        let keys: Vec<&str> = values.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(
            keys,
            ["session.driver", "session.cookie", "session.lottery"]
        );
        assert!(
            values[1]
                .1
                .contains("crate::php2rust::web::setting::snake("),
            "{}",
            values[1].1
        );
    }

    #[test]
    fn a_value_outside_the_forms_stops_at_its_span() {
        let source = "<?php\n\nreturn [\n    'driver' => strtoupper('x'),\n];\n";
        let (span, message) = read(&file(source), "session", true).expect_err("a stop");
        assert_eq!(message, FORM);
        assert_eq!(
            &source[span.start.offset as usize..span.end.offset as usize],
            "strtoupper('x')"
        );
    }

    #[test]
    fn an_evaluated_key_outside_its_forms_stops() {
        let source = "<?php\n\nreturn [\n    'path' => database_path('x'),\n];\n";
        let (_, message) = read(&file(source), "session", true).expect_err("a stop");
        assert_eq!(
            message,
            "config key session.path is outside the forms the converted site evaluates (P2R-751)"
        );
    }
}
