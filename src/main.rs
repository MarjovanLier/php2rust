mod convert;
mod names;
mod printer;
mod problem;
mod types;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{ColorChoice, Parser};

use crate::convert::Failure;

/// Convert typed PHP into normal, readable Rust, without AI.
#[derive(Parser)]
#[command(version, color = ColorChoice::Never)]
struct Cli {
    /// The PHP file to convert, or a directory of PHP files to convert into one crate.
    input: PathBuf,
    /// Write the Rust source to this file instead of stdout. For a directory input, the
    /// directory to create for the crate; it must not exist yet.
    #[arg(short = 'o', value_name = "OUTPUT")]
    output: Option<PathBuf>,
    /// Read the PHP files under this path for their classes, functions and constants only,
    /// such as Composer's vendor folder; they are not converted. May be given more than once.
    #[arg(long = "include", value_name = "PATH")]
    include: Vec<PathBuf>,
    /// Read the Laravel migrations in this directory for the columns of the models' tables;
    /// they are not converted.
    #[arg(long = "migrations", value_name = "DIR")]
    migrations: Option<PathBuf>,
    /// A PHP version to convert for, so the Rust behaves as PHP does on it. May be given
    /// more than once; without it, the versions are 8.3, 8.4, 8.5 and 8.6.
    #[arg(long = "php", value_name = "VERSION", value_parser = ["8.3", "8.4", "8.5", "8.6"])]
    php: Vec<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Ascending, each once, all four by default (P2R-01, P2R-10).
    let targets: Vec<_> = convert::TARGETS
        .into_iter()
        .filter(|version| cli.php.is_empty() || cli.php.contains(&convert::label(*version)))
        .collect();
    if cli.input.is_dir()
        && cli.input.join("artisan").is_file()
        && cli.input.join("bootstrap/app.php").is_file()
    {
        return convert_app(&cli, &targets);
    }
    let included = match included_files(&cli.include) {
        Ok(included) => included,
        Err(reason) => return invalid(reason),
    };
    let migrations = match cli.migrations.as_deref().map(migration_files).transpose() {
        Ok(migrations) => migrations,
        Err(reason) => return invalid(reason),
    };
    if cli.input.is_dir() {
        return convert_directory(
            &cli.input,
            cli.output.as_deref(),
            (included, migrations),
            &targets,
        );
    }
    let path = cli.input.display().to_string();
    let source = match fs::read(&cli.input) {
        Ok(bytes) => bytes,
        Err(err) => return invalid(format!("{path}: cannot read input: {err}")),
    };
    if std::str::from_utf8(&source).is_err() {
        return invalid(format!("{path}: input is not valid UTF-8"));
    }
    if let Some(output) = &cli.output
        && let Err(reason) = check_output(&cli.input, output)
    {
        return invalid(reason);
    }
    let rust = match convert::convert(&path, source, included, migrations, &targets) {
        Ok(rust) => laid_out(&path, vec![("out.rs".to_owned(), rust)], "out.rs"),
        Err(failure) => Err(failure),
    };
    match rust {
        Ok(files) => {
            let rust = &files[0].1;
            match &cli.output {
                None => {
                    print!("{rust}");
                    ExitCode::SUCCESS
                }
                Some(output) => match write_atomically(output, rust) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(err) => {
                        invalid(format!("{}: cannot write output: {err}", output.display()))
                    }
                },
            }
        }
        Err(Failure::Refused(lines)) => {
            eprint!("{lines}");
            ExitCode::from(1)
        }
        Err(Failure::Invalid(text)) => {
            eprint!("{text}");
            ExitCode::from(2)
        }
    }
}

/// Converts every `.php` file under `input` into one crate in the new directory `output`
/// (P2R-170).
fn convert_directory(
    input: &Path,
    output: Option<&Path>,
    (included, migrations): (Vec<convert::Included>, Option<Vec<convert::Migration>>),
    targets: &[mago_php_version::PHPVersion],
) -> ExitCode {
    let Some(output) = output else {
        return invalid(format!(
            "{}: a directory input needs -o with the directory to create for the crate",
            input.display()
        ));
    };
    // `out/` and `out/.` name the directory `out`, so its temporary sits beside it.
    let output: PathBuf = output.components().collect();
    let output = output.as_path();
    if let Err(reason) = check_crate_output(input, output) {
        return invalid(reason);
    }
    let shown = input.display().to_string();
    let mut relative = Vec::new();
    if let Err(err) = php_files(input, Path::new(""), &mut relative) {
        return invalid(format!("{shown}: cannot read the directory: {err}"));
    }
    // Byte order of the relative path (P2R-170).
    relative.sort_by(|a, b| {
        a.as_os_str()
            .as_encoded_bytes()
            .cmp(b.as_os_str().as_encoded_bytes())
    });
    if relative.is_empty() {
        return invalid(format!("{shown}: the directory holds no .php file"));
    }
    let inputs = match read_inputs(input, &shown, &relative) {
        Ok(inputs) => inputs,
        Err(reason) => return invalid(reason),
    };
    let parts = convert::app::Parts::default();
    let converted = convert::convert_crate(inputs, included, migrations, targets, (false, &parts));
    written_crate(output, &shown, converted.map(|(files, _, _)| files))
}

/// The files at the paths `relative` below `input`, each named by its path's parts and
/// shown below `shown`; a file that cannot be read or is not UTF-8 is a wrong input.
fn read_inputs(
    input: &Path,
    shown: &str,
    relative: &[PathBuf],
) -> Result<Vec<convert::Input>, String> {
    let mut inputs = Vec::new();
    for path in relative {
        // Joined from the path's parts, so `x\y.php`, a valid name outside Windows, stays
        // apart from `x/y.php`: the name is also the file's identity in Mago (P2R-171).
        let name = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let shown = if shown.ends_with('/') {
            format!("{shown}{name}")
        } else {
            format!("{shown}/{name}")
        };
        let source = fs::read(input.join(path))
            .map_err(|err| format!("{shown}: cannot read input: {err}"))?;
        if std::str::from_utf8(&source).is_err() {
            return Err(format!("{shown}: input is not valid UTF-8"));
        }
        inputs.push(convert::Input {
            shown,
            name,
            source,
            view: None,
        });
    }
    Ok(inputs)
}

/// True when the site's Livewire sets `data-navigate-track` on `@vite`'s script and style
/// tags and the app leaves Livewire in Laravel's package discovery (P2R-920).
fn vite_track(input: &Path) -> bool {
    let navigate = fs::read_to_string(
        input.join("vendor/livewire/livewire/src/Features/SupportNavigate/SupportNavigate.php"),
    )
    .unwrap_or_default();
    let sets = |call: &str| {
        navigate.split(call).nth(1).is_some_and(|rest| {
            rest.split(']')
                .next()
                .is_some_and(|list| list.contains("'data-navigate-track' => 'reload'"))
        })
    };
    if !sets("Vite::useScriptTagAttributes(") || !sets("Vite::useStyleTagAttributes(") {
        return false;
    }
    // `extra.laravel.dont-discover`, the one list of that name in a Composer file.
    let composer = fs::read_to_string(input.join("composer.json")).unwrap_or_default();
    let left_out = composer
        .split("\"dont-discover\"")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .is_some_and(|list| list.contains("\"livewire/livewire\"") || list.contains("\"*\""));
    !left_out
}

/// The prefix a Filament panel provider gives as `->path('<prefix>')`, one string literal
/// without a backslash or quote (P2R-919).
fn panel_path(source: &str) -> Option<String> {
    let at = source.find("->path('")? + "->path('".len();
    let rest = &source[at..];
    let end = rest.find('\'')?;
    let prefix = &rest[..end];
    (rest[end..].starts_with("')") && !prefix.contains(['\\', '"'])).then(|| prefix.to_owned())
}

/// True for a file that imports Filament's `FilamentUser` and declares a class that
/// implements it, which only the admin panel reads (P2R-919).
fn panel_user(source: &str) -> bool {
    source.contains("use Filament\\Models\\Contracts\\FilamentUser;")
        && source.lines().any(|line| {
            let line = line.trim_start();
            (line.starts_with("class ") || line.starts_with("final class "))
                && line.split_once(" implements ").is_some_and(|(_, names)| {
                    names
                        .split(',')
                        .any(|name| name.trim().trim_end_matches('{').trim() == "FilamentUser")
                })
        })
}

/// The check of a vendor release that a converted part needs: the problem of a site's
/// `installed.php`, if any (P2R-913, P2R-918).
type ReleaseCheck = fn(Option<&str>) -> Option<String>;

/// Lays out and writes a converted crate, or prints why it did not convert.
fn written_crate(
    output: &Path,
    shown: &str,
    converted: Result<Vec<(String, String)>, Failure>,
) -> ExitCode {
    match converted.and_then(|files| laid_out(shown, files, "lib.rs")) {
        Ok(mut files) => {
            // An app's crate holds the database module, so it builds with cargo (P2R-705),
            // and the server of P2R-712.
            if files.iter().any(|(path, _)| path == "php2rust/database.rs") {
                let cargo = convert::app::cargo_toml(&files);
                files.push(("Cargo.toml".to_owned(), cargo));
                // A site app's crate brings its own server (P2R-723).
                if !files.iter().any(|(path, _)| path == "php2rust/main.rs") {
                    files.push(convert::app::server());
                }
            }
            match write_crate(output, &files) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => invalid(format!("{}: cannot write output: {err}", output.display())),
            }
        }
        Err(Failure::Refused(lines)) => {
            eprint!("{lines}");
            ExitCode::from(1)
        }
        Err(Failure::Invalid(text)) => {
            eprint!("{text}");
            ExitCode::from(2)
        }
    }
}

/// Converts a Laravel app whole (P2R-700): reads its `vendor/` and migrations, reads
/// `bootstrap/app.php`, `config/*.php` and `public/index.php` in their closed forms, and
/// converts `app/` and `routes/api.php` into one crate.
fn convert_app(cli: &Cli, targets: &[mago_php_version::PHPVersion]) -> ExitCode {
    let input = cli.input.as_path();
    let shown = input.display().to_string();
    if cli.migrations.is_some() {
        return invalid(format!(
            "{shown}: a Laravel app reads its own migrations from database/migrations; give no --migrations (P2R-700)"
        ));
    }
    let Some(output) = cli.output.as_deref() else {
        return invalid(format!(
            "{shown}: a directory input needs -o with the directory to create for the crate"
        ));
    };
    let output: PathBuf = output.components().collect();
    if let Err(reason) = check_crate_output(input, &output) {
        return invalid(reason);
    }
    let mut include = cli.include.clone();
    // The factories give a model's `HasFactory<XFactory>` its type (P2R-700).
    for dir in ["vendor", "database/factories"] {
        if input.join(dir).is_dir() {
            include.push(input.join(dir));
        }
    }
    let included = match included_files(&include) {
        Ok(included) => included,
        Err(reason) => return invalid(reason),
    };
    let migrations = input.join("database/migrations");
    let migrations = match migrations.is_dir().then(|| migration_files(&migrations)) {
        Some(Err(reason)) => return invalid(reason),
        Some(Ok(migrations)) => Some(migrations),
        None => Some(Vec::new()),
    };
    let mut relative = Vec::new();
    if let Err(err) = php_files(input, Path::new(""), &mut relative) {
        return invalid(format!("{shown}: cannot read the directory: {err}"));
    }
    relative.sort_by(|a, b| {
        a.as_os_str()
            .as_encoded_bytes()
            .cmp(b.as_os_str().as_encoded_bytes())
    });
    let (mut converted, mut read, mut stray) = (Vec::new(), Vec::new(), Vec::new());
    // The route files of a site app, which an API app does not read (P2R-720).
    let mut site_paths = Vec::new();
    let mut views = Vec::new();
    let mut provided = Vec::new();
    for path in relative {
        let parts: Vec<String> = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        match parts.as_slice() {
            ["vendor" | "storage" | "database" | "tests", ..] | ["bootstrap", "cache", ..] => {}
            ["bootstrap", "app.php"]
            | ["public", "index.php"]
            | ["config", _]
            | ["routes", "api.php"] => read.push(path),
            ["routes", "web.php" | "console.php"] => site_paths.push(path),
            // A site's own Blade views lower to PHP (ADR 0018, P2R-760).
            ["resources", "views", .., last] if last.ends_with(".blade.php") => {
                views.push(path);
            }
            // A site reads its providers list and a preload script (P2R-766).
            ["bootstrap", "providers.php"] | ["preload.php"] => provided.push(path),
            ["app", ..] => converted.push(path),
            _ => stray.push(path),
        }
    }
    let read = match read_inputs(input, &shown, &read) {
        Ok(read) => read,
        Err(reason) => return invalid(reason),
    };
    let (routes, read): (Vec<_>, Vec<_>) = read
        .into_iter()
        .map(|file| convert::app::ReadFile {
            shown: file.shown,
            name: file.name,
            source: file.source,
        })
        .partition(|file| file.name == "routes/api.php");
    let mut read = convert::app::read(read);
    // Laravel reads `.env`, which the converted server does not (P2R-702).
    if input.join(".env").exists() {
        let at = if shown.ends_with('/') {
            format!("{shown}.env")
        } else {
            format!("{shown}/.env")
        };
        read.problems.push_str(&format!(
            "{at}: Laravel reads .env, which a converted app does not read; give its values in the environment (P2R-702)\n"
        ));
    }
    if let Some(site) = read.site {
        let site_files = match read_inputs(input, &shown, &site_paths) {
            Ok(files) => files,
            Err(reason) => return invalid(reason),
        };
        // The providers list and a preload script are read in their forms (P2R-766).
        for path in &provided {
            let source = fs::read(input.join(path)).unwrap_or_default();
            let name = path.to_string_lossy().replace('\\', "/");
            let in_form = if name == "preload.php" {
                convert::app::plain_preload(&source)
            } else {
                convert::app::providers_list(&source)
            };
            if !in_form {
                let at = if shown.ends_with('/') {
                    format!("{shown}{name}")
                } else {
                    format!("{shown}/{name}")
                };
                read.problems.push_str(&format!(
                    "{at}:1:1: this is outside the form of {name} that the tool reads (P2R-766)\n"
                ));
            }
        }
        let app = SiteApp {
            shown: &shown,
            input,
            output: &output,
            site,
            read: &read,
            routes,
            site_files,
            converted: &converted,
            stray: &stray,
            views: &views,
            included,
            migrations,
            targets,
        };
        return convert_site(app);
    }
    let mut problems = read.problems.clone();
    stray.extend(site_paths);
    stray.extend(views);
    stray.extend(provided);
    stray.sort_by(|a, b| {
        a.as_os_str()
            .as_encoded_bytes()
            .cmp(b.as_os_str().as_encoded_bytes())
    });
    let table = match routes.into_iter().next() {
        Some(file) => match convert::app::route_table(file) {
            Ok(table) => Some(table),
            Err(lines) => {
                problems.push_str(&lines);
                None
            }
        },
        None => {
            problems.push_str(&format!(
                "{shown}: the app holds no routes/api.php, which bootstrap/app.php names (P2R-706)\n"
            ));
            None
        }
    };
    for path in &stray {
        let name = path.to_string_lossy().replace('\\', "/");
        let at = if shown.ends_with('/') {
            format!("{shown}{name}")
        } else {
            format!("{shown}/{name}")
        };
        problems.push_str(&format!(
            "{at}:1:1: a Laravel app converts no PHP file at this path (P2R-700)\n"
        ));
    }
    let inputs = match read_inputs(input, &shown, &converted) {
        Ok(inputs) if inputs.is_empty() => {
            return invalid(format!("{shown}: the app holds no .php file to convert"));
        }
        Ok(inputs) => inputs,
        Err(reason) => return invalid(reason),
    };
    let parts = convert::app::Parts {
        routes: table
            .as_ref()
            .map_or_else(Vec::new, |table| table.routes.clone()),
        middleware: read
            .middleware
            .iter()
            .map(|(class, _)| class.clone())
            .collect(),
        config: read.config.clone(),
        site: false,
        view_types: false,
        view_config: Vec::new(),
        translations: Vec::new(),
        route_names: Vec::new(),
    };
    let converted = convert::convert_crate(inputs, included, migrations, targets, (true, &parts));
    if let (true, Some(table), Ok((files, calls, middleware))) =
        (problems.is_empty(), &table, &converted)
    {
        // The routes and the middleware count once the rest of the app converts (P2R-711,
        // P2R-717).
        let refused: Vec<usize> = (0..calls.len()).filter(|&at| calls[at].is_none()).collect();
        let foreign: String = middleware
            .iter()
            .zip(&read.middleware)
            .filter(|(path, _)| path.is_none())
            .map(|(_, (_, line))| line.as_str())
            .collect();
        if !refused.is_empty() || !foreign.is_empty() {
            eprint!("{foreign}{}", table.stops(&refused));
            return ExitCode::from(1);
        }
        let calls: Vec<convert::app::RouteCall> = calls.iter().flatten().cloned().collect();
        let paths: Vec<String> = middleware.iter().flatten().cloned().collect();
        let modules = convert::app::with_modules(
            files.clone(),
            &table.with_dispatch(&calls, &paths),
            &convert::app::config_module(&read.config),
        );
        let modules = modules.ok_or_else(|| {
            Failure::Refused(format!(
                "{shown}: a namespace of the app gives a module php2rust, which the crate of an app holds (P2R-705)\n"
            ))
        });
        return written_crate(&output, &shown, modules);
    }
    if problems.is_empty() {
        return written_crate(&output, &shown, converted.map(|(files, _, _)| files));
    }
    eprint!("{problems}");
    match converted {
        Err(Failure::Invalid(text)) => {
            eprint!("{text}");
            ExitCode::from(2)
        }
        Err(Failure::Refused(lines)) => {
            eprint!("{lines}");
            ExitCode::from(1)
        }
        Ok(_) => ExitCode::from(1),
    }
}

/// What `convert_app` knows of a site app when `bootstrap/app.php` gives `web:` (P2R-720).
struct SiteApp<'a> {
    shown: &'a str,
    input: &'a Path,
    output: &'a Path,
    site: convert::app::Site,
    read: &'a convert::app::Read,
    /// `routes/api.php`, which a site app does not read.
    routes: Vec<convert::app::ReadFile>,
    /// `routes/web.php` and `routes/console.php`.
    site_files: Vec<convert::Input>,
    converted: &'a [PathBuf],
    stray: &'a [PathBuf],
    /// The site's own Blade views, which lower to PHP (P2R-760).
    views: &'a [PathBuf],
    included: Vec<convert::Included>,
    migrations: Option<Vec<convert::Migration>>,
    targets: &'a [mago_php_version::PHPVersion],
}

/// The site's own Blade views lowered to PHP inputs in the namespace `BladeViews`, one
/// function each (P2R-760); the error is the problem lines of the views that do not lower.
/// The types each prop of a component takes at its calls, as the parts of Mago's union, by
/// the component's function and the prop (P2R-762).
type PropTypes = std::collections::HashMap<(String, String), std::collections::BTreeSet<String>>;

/// The parts of a union as Mago writes it, split at each `|` outside `<>`, `{}` and `()`.
fn union_parts(text: &str) -> Vec<String> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0i32, 0);
    for (at, c) in text.char_indices() {
        match c {
            '<' | '{' | '(' => depth += 1,
            '>' | '}' | ')' => depth -= 1,
            '|' if depth == 0 => {
                parts.push(text[start..at].trim().to_owned());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim().to_owned());
    parts
}

/// The prop types of the lines that the first pass gives (P2R-762).
fn prop_types(text: &str) -> PropTypes {
    let mut types = PropTypes::new();
    for line in text.lines() {
        let mut fields = line.splitn(3, '\t');
        let (Some(function), Some(prop), Some(ty)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let entry = types
            .entry((function.to_owned(), prop.to_owned()))
            .or_default();
        entry.extend(union_parts(ty));
    }
    types
}

/// The native hint and the docblock type of a prop with the type parts its calls give and
/// its default, or `None` for parts of more than one kind, `mixed`, or a class inside a
/// generic type (P2R-762).
fn prop_hint(
    parts: &std::collections::BTreeSet<String>,
    default: Option<&str>,
) -> Option<(String, String)> {
    let mut parts = parts.clone();
    let default_kind = match default {
        Some("null") => Some("null"),
        Some("true" | "false") => Some("bool"),
        Some(text) if text.starts_with('\'') => Some("string"),
        Some(text) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => Some("int"),
        // Mago's type of the empty array, which P2R-21 widens with the calls' list.
        Some("[]") => Some("array{}"),
        _ => None,
    };
    parts.extend(default_kind.map(str::to_owned));
    let nullable = parts.remove("null");
    // Mago refines a scalar with words before it (`truthy-lowercase-string`).
    let refined = |part: &str, base: &str| {
        part == base
            || part.strip_suffix(base).is_some_and(|words| {
                words.ends_with('-') && words.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
            })
    };
    let kind = |part: &str| -> Option<String> {
        let generic = part.contains(['<', '{']);
        Some(match part {
            _ if refined(part, "string") => "string".to_owned(),
            _ if refined(part, "int") || part.starts_with("int<") => "int".to_owned(),
            "float" => "float".to_owned(),
            "bool" | "true" | "false" => "bool".to_owned(),
            "array" => "array".to_owned(),
            // A store chain's paginator (P2R-798).
            _ if part.starts_with(PAGINATOR_TYPE) => {
                format!("\\{}", &PAGINATOR_TYPE[..PAGINATOR_TYPE.len() - 1])
            }
            _ if generic && part.contains('\\') => return None,
            _ if part.starts_with("list<")
                || part.starts_with("list{")
                || part.starts_with("non-empty-list<")
                || part.starts_with("array<")
                || part.starts_with("non-empty-array<")
                || part.starts_with("array{") =>
            {
                "array".to_owned()
            }
            // A class, which Mago names in full; its pseudo-types (`mixed`) are lower case.
            _ if (part.contains('\\') || part.starts_with(|c: char| c.is_ascii_uppercase()))
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\\') =>
            {
                format!("\\{part}")
            }
            _ => return None,
        })
    };
    let kinds: std::collections::BTreeSet<String> =
        parts.iter().map(|part| kind(part)).collect::<Option<_>>()?;
    let kinds: Vec<String> = kinds.into_iter().collect();
    let [hint] = kinds.as_slice() else {
        return None;
    };
    // A scalar's docblock type is its kind; an array keeps Mago's parts, a class its name.
    let scalar = matches!(hint.as_str(), "string" | "int" | "float" | "bool");
    let doc: Vec<String> = if scalar {
        vec![hint.clone()]
    } else {
        parts
            .iter()
            .map(|part| {
                // The paginator's model, named in full. A relation's paginator types it with
                // its pivot too (`<C>&object{pivot: ..}`), which the converted rows do not
                // carry (P2R-799).
                if let Some((key, element)) = part
                    .strip_prefix(PAGINATOR_TYPE)
                    .and_then(|rest| rest.strip_suffix('>'))
                    .and_then(|arguments| arguments.split_once(", "))
                {
                    let class = element.split('&').next().unwrap_or_default();
                    format!("\\{PAGINATOR_TYPE}{key}, \\{class}>")
                } else if part.contains(['<', '{']) || !hint.starts_with('\\') {
                    part.clone()
                } else {
                    format!("\\{part}")
                }
            })
            .collect()
    }
    .into_iter()
    .collect::<std::collections::BTreeSet<String>>()
    .into_iter()
    .chain(nullable.then(|| "null".to_owned()))
    .collect();
    let hint = if nullable {
        format!("?{hint}")
    } else {
        hint.clone()
    };
    Some((hint, doc.join("|")))
}

/// The keys of each `config('<key>')`, and of each `config()->string('<key>'` with or
/// without a default, of one single-quoted literal without a backslash in the views and in
/// the code under `app/`, in first-seen order (P2R-753, P2R-915, P2R-916); any other form
/// stops in the converter.
fn view_config_keys(input: &Path, views: &[PathBuf]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut code = Vec::new();
    // An app without `app/` has no code to read.
    let _ = php_files(input, Path::new("app"), &mut code);
    code.sort();
    for source in views.iter().chain(&code) {
        let Ok(source) = fs::read_to_string(input.join(source)) else {
            continue;
        };
        // The mail settings that the start check reads, where the code sends mail (P2R-918).
        if source.contains("Illuminate\\Support\\Facades\\Mail;") {
            for key in [
                "mail.default",
                "mail.mailers.log.transport",
                "mail.mailers.log.url",
                "mail.mailers.smtp.transport",
                "mail.mailers.smtp.url",
                "mail.mailers.smtp.scheme",
                "mail.mailers.smtp.host",
                "mail.mailers.smtp.port",
                "mail.mailers.smtp.username",
                "mail.mailers.smtp.password",
                "mail.mailers.smtp.timeout",
                "mail.mailers.smtp.local_domain",
                "mail.mailers.smtp.require_tls",
                "mail.from.address",
                "mail.from.name",
            ] {
                if !keys.iter().any(|k| k == key) {
                    keys.push(key.to_owned());
                }
            }
        }
        for (opening, closings) in [
            ("config('", &["')"][..]),
            ("config()->string('", &["')", "',"][..]),
        ] {
            for (at, _) in source.match_indices(opening) {
                let rest = &source[at + opening.len()..];
                let Some(end) = rest.find('\'') else {
                    continue;
                };
                let key = &rest[..end];
                if closings
                    .iter()
                    .any(|closing| rest[end..].starts_with(closing))
                    && !key.contains('\\')
                    && !keys.iter().any(|k| k == key)
                {
                    keys.push(key.to_owned());
                }
            }
        }
    }
    keys
}

/// Each `__('<key>'` of one single-quoted literal in the views, with Laravel's English line
/// for it, or the key itself where no file of Laravel's `lang/en` holds it, as Laravel's
/// translator gives a site without a `lang` directory (P2R-727, P2R-796).
/// `None` for a key whose item is no string, such as an array, which `__()` returns as it
/// is.
fn translations(input: &Path, views: &[PathBuf]) -> Vec<(String, Option<String>)> {
    let lang = input.join("vendor/laravel/framework/src/Illuminate/Translation/lang/en");
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    for view in views {
        let Ok(source) = fs::read_to_string(input.join(view)) else {
            continue;
        };
        for (at, _) in source.match_indices("__('") {
            let rest = &source[at + "__('".len()..];
            let Some(end) = rest.find('\'') else {
                continue;
            };
            let key = &rest[..end];
            let closed = rest[end + 1..].starts_with(')') || rest[end + 1..].starts_with(',');
            if !closed || key.contains('\\') || found.iter().any(|(known, _)| known == key) {
                continue;
            }
            // `group.item` reads `lang/en/<group>.php`; any other key is its own line.
            let file = key
                .split_once('.')
                .filter(|(group, _)| {
                    group
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                })
                .and_then(|(group, item)| {
                    let source = fs::read(lang.join(format!("{group}.php"))).ok()?;
                    let file = mago_database::file::File::ephemeral(
                        std::borrow::Cow::Borrowed(b"lang.php"),
                        std::borrow::Cow::Owned(source),
                    );
                    Some((file, item))
                });
            let line = match file {
                Some((file, item)) if convert::laravel_config::has_key(&file, item) => {
                    convert::laravel_config::literal_key(&file, item)
                }
                _ => Some(key.to_owned()),
            };
            found.push((key.to_owned(), line));
        }
    }
    found
}

/// The config keys that `Storage::url()` reads, where a view or a file under `app/` calls
/// it: the default disk, and the driver, URL and prefix of each disk that the site's or
/// Laravel's `config/filesystems.php` names (P2R-785).
fn storage_keys(input: &Path, views: &[PathBuf]) -> Vec<String> {
    let mut texts: Vec<String> = views
        .iter()
        .filter_map(|view| fs::read_to_string(input.join(view)).ok())
        .collect();
    texts.extend(php_texts(&input.join("app")));
    if !texts.iter().any(|text| text.contains("Storage::url(")) {
        return Vec::new();
    }
    let mut disks: Vec<String> = Vec::new();
    for path in [
        "config/filesystems.php",
        "vendor/laravel/framework/config/filesystems.php",
    ] {
        let Ok(source) = fs::read(input.join(path)) else {
            continue;
        };
        let file = mago_database::file::File::ephemeral(
            std::borrow::Cow::Borrowed(b"filesystems.php"),
            std::borrow::Cow::Owned(source),
        );
        for disk in convert::laravel_config::nested_keys(&file, "disks") {
            if !disks.contains(&disk) {
                disks.push(disk);
            }
        }
    }
    let mut keys = vec!["filesystems.default".to_owned()];
    for disk in disks {
        for part in ["driver", "url", "prefix"] {
            keys.push(format!("filesystems.disks.{disk}.{part}"));
        }
    }
    keys
}

/// The full name of the one class that a view tests `$<prop> instanceof` against, through
/// the view's own `use` lines; a view's code runs in the global namespace (P2R-762).
fn instanceof_class(source: &str, prop: &str) -> Option<String> {
    let needle = format!("${prop} instanceof ");
    let names: std::collections::BTreeSet<&str> = source
        .match_indices(&needle)
        .map(|(at, _)| {
            let rest = &source[at + needle.len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '\\'))
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .collect();
    let [name] = names.into_iter().collect::<Vec<_>>()[..] else {
        return None;
    };
    if name.is_empty() {
        return None;
    }
    if let Some(full) = name.strip_prefix('\\') {
        return Some(full.to_owned());
    }
    let (first, rest) = name.split_once('\\').unwrap_or((name, ""));
    let imported = source.lines().find_map(|line| {
        let clause = line.trim().strip_prefix("use ")?.strip_suffix(';')?.trim();
        let (path, alias) = match clause.split_once(" as ") {
            Some((path, alias)) => (path.trim(), alias.trim()),
            None => (clause, clause.rsplit('\\').next()?),
        };
        alias
            .eq_ignore_ascii_case(first)
            .then(|| path.trim_start_matches('\\').to_owned())
    });
    Some(match (imported, rest) {
        (Some(path), "") => path,
        (Some(path), rest) => format!("{path}\\{rest}"),
        (None, _) => name.to_owned(),
    })
}

/// The types of the props of the site's components, from Mago's types at their calls; a
/// pass runs again while a type changes, since a layout passes its own props on (P2R-762).
fn component_types(
    app: (&Path, &[PathBuf], &convert::app::Read),
    analysis: (
        &[mago_php_version::PHPVersion],
        &[convert::Included],
        &Option<Vec<convert::Migration>>,
    ),
    below: &dyn Fn(&str) -> String,
    inputs: &[convert::Input],
    data: &[(String, Vec<String>)],
) -> PropTypes {
    let ((input, views, read), (targets, included, migrations)) = (app, analysis);
    let mut types = PropTypes::new();
    for _ in 0..4 {
        let (lowered, _) = lower_views(input, below, views, &types, data);
        if lowered.is_empty() {
            break;
        }
        let mut all = inputs.to_vec();
        all.extend(lowered);
        let parts = convert::app::Parts {
            routes: Vec::new(),
            middleware: read
                .middleware
                .iter()
                .map(|(class, _)| class.clone())
                .collect(),
            config: read.config.clone(),
            site: true,
            view_types: true,
            // The pass reads types only; the second pass converts the views' config() and
            // route().
            view_config: Vec::new(),
            translations: Vec::new(),
            route_names: Vec::new(),
        };
        let pass = convert::convert_crate(
            all,
            included.to_vec(),
            migrations.clone(),
            &targets[..1],
            (true, &parts),
        );
        let Ok((files, _, _)) = pass else {
            break;
        };
        let next = files
            .iter()
            .find(|(path, _)| path == "view-types")
            .map(|(_, text)| prop_types(text))
            .unwrap_or_default();
        if next == types {
            break;
        }
        types = next;
    }
    types
}

fn lower_views(
    input: &Path,
    below: &dyn Fn(&str) -> String,
    views: &[PathBuf],
    types: &PropTypes,
    data: &[(String, Vec<String>)],
) -> (Vec<convert::Input>, String) {
    let default_aliases = convert::laravel_config::default_aliases(input);
    let mut sources = Vec::new();
    for path in views {
        let name = path.to_string_lossy().replace('\\', "/");
        let view = name
            .trim_start_matches("resources/views/")
            .trim_end_matches(".blade.php")
            .replace('/', ".");
        let source = fs::read(input.join(path)).unwrap_or_default();
        sources.push((name, view, String::from_utf8_lossy(&source).into_owned()));
    }
    let mut problems = String::new();
    let mut props = Vec::new();
    for (name, view, source) in &sources {
        match convert::blade_lower::props(source) {
            Ok(found) => props.push((view.clone(), found)),
            Err(at) => problems.push_str(&view_problem(below(name), source, at)),
        }
    }
    let component = |view: &str| {
        props
            .iter()
            .find(|(other, _)| other == view)
            .map(|(_, found)| found.clone())
    };
    // The text that names views: the site's own PHP and its views.
    let mut naming: Vec<String> = sources
        .iter()
        .map(|(_, _, source)| source.clone())
        .collect();
    for directory in ["app", "routes"] {
        naming.extend(php_texts(&input.join(directory)));
    }
    let named = |view: &str| {
        let tag = view
            .strip_prefix("components.")
            .map(|name| format!("<x-{name}"));
        naming.iter().any(|text| {
            text.contains(&format!("'{view}'"))
                || text.contains(&format!("\"{view}\""))
                || tag.as_ref().is_some_and(|tag| text.contains(tag.as_str()))
        })
    };
    let mut lowered = Vec::new();
    for (name, view, source) in &sources {
        // The own error views of 404, 419 and 500, which the site serves, and of 403, 429
        // and 503, which it never answers, lower; any other stops (P2R-760, P2R-788).
        let own_error = view
            .strip_prefix("errors.")
            .is_some_and(|status| OWN_ERROR_VIEWS.contains(&status));
        if view.starts_with("errors.") && !own_error {
            problems.push_str(&format!(
                "{}:1:1: a site's own error view replaces Laravel's, which the converted site does not serve yet (P2R-760)\n",
                below(name)
            ));
            continue;
        }
        // The site's own pagination view, which `links()` renders with Laravel's two keys
        // (P2R-798).
        let pagination = view == PAGINATION_VIEW
            && sources
                .iter()
                .any(|(_, _, other)| other.contains("->links()"));
        if view.starts_with("vendor.") && !pagination {
            problems.push_str(&format!(
                "{}:1:1: a site's own view of a package replaces the package's, which the converted site does not serve yet (P2R-760)\n",
                below(name)
            ));
            continue;
        }
        // Laravel renders a view only by its name: one the site names nowhere is never
        // rendered (P2R-760), apart from its own error views, which Laravel finds by status.
        if !named(view) && !own_error && !pagination {
            continue;
        }
        let own = component(view).unwrap_or_default();
        let function = convert::blade_lower::function_name(view);
        let typed = |prop: &str| {
            if pagination {
                return match prop {
                    "paginator" => Some((
                        "\\BladeViews\\PageLinks".to_owned(),
                        "\\BladeViews\\PageLinks".to_owned(),
                    )),
                    _ => Some((
                        "array".to_owned(),
                        "list<string|array<int, string>>".to_owned(),
                    )),
                };
            }
            let default = own
                .iter()
                .find(|other| other.name == prop)
                .and_then(|other| other.default.as_deref());
            let parts = types.get(&(format!("bladeviews\\{function}"), prop.to_owned()))?;
            prop_hint(parts, default).or_else(|| {
                // A prop that every call gives `null` takes the one class the view tests it
                // against (P2R-762).
                let null_only = default == Some("null") && parts.iter().all(|part| part == "null");
                let class = null_only
                    .then(|| instanceof_class(source, prop))
                    .flatten()?;
                Some((format!("?\\{class}"), format!("\\{class}|null")))
            })
        };
        // The keys its controllers pass, all the same by P2R-782.
        let keys = if pagination {
            vec!["paginator".to_owned(), "elements".to_owned()]
        } else {
            data.iter()
                .find(|(other, _)| other == view)
                .map(|(_, keys)| keys.clone())
                .unwrap_or_default()
        };
        match convert::blade_lower::lower(view, source, &own, &keys, &component, &typed) {
            Ok(done) => {
                // The `use` statements of the view's `@php` blocks import for the whole
                // file, each kept at its view offset (P2R-760).
                let mut header =
                    "<?php\n\ndeclare(strict_types=1);\n\nnamespace BladeViews;\n\n".to_owned();
                let mut map: Vec<(usize, usize, usize)> = Vec::new();
                for (statement, at) in &done.uses {
                    map.push((header.len(), *at, statement.len()));
                    header.push_str(statement);
                    header.push('\n');
                }
                // Laravel's default class aliases, for a view that imports no such name
                // (P2R-784).
                let mut aliased = false;
                for (alias, class) in [
                    ("Str", "Illuminate\\Support\\Str"),
                    ("Storage", "Illuminate\\Support\\Facades\\Storage"),
                ] {
                    let imported = done.uses.iter().any(|(statement, _)| {
                        let name = statement.trim_end_matches(';');
                        let last = name.rsplit([' ', '\\']).next().unwrap_or_default();
                        last.eq_ignore_ascii_case(alias)
                    });
                    let written = source.match_indices(&format!("{alias}::")).any(|(at, _)| {
                        !source[..at]
                            .ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '\\')
                    });
                    if written && !imported && default_aliases {
                        header.push_str(&format!("use {class};\n"));
                        aliased = true;
                    }
                }
                if !done.uses.is_empty() || aliased {
                    header.push('\n');
                }
                map.extend(
                    done.map
                        .iter()
                        .map(|&(lowered, view, length)| (lowered + header.len(), view, length)),
                );
                lowered.push(convert::Input {
                    shown: below(name),
                    name: name.clone(),
                    source: format!("{header}{}", done.php).into_bytes(),
                    view: Some((source.clone().into_bytes(), map)),
                });
            }
            Err(at) => problems.push_str(&view_problem(below(name), source, at)),
        }
    }
    (lowered, problems)
}

/// The text of each PHP file below `directory`, for the names of views it holds.
fn php_texts(directory: &Path) -> Vec<String> {
    let mut texts = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return texts;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            texts.extend(php_texts(&path));
        } else if path.extension().is_some_and(|extension| extension == "php") {
            texts.extend(fs::read_to_string(&path));
        }
    }
    texts
}

/// The problem line of a view at the byte offset `at`, which the lowering does not read.
fn view_problem(shown: String, source: &str, at: usize) -> String {
    problem_at(shown, source, at, convert::blade_lower::FORM)
}

/// The site's own view of Laravel's default pagination view, which `links()` renders
/// (P2R-798).
const PAGINATION_VIEW: &str = "vendor.pagination.tailwind";

/// Mago's name of a paginator type up to its type arguments (P2R-798).
const PAGINATOR_TYPE: &str = "Illuminate\\Pagination\\LengthAwarePaginator<";

/// The statuses whose own error view a site may hold: 404, 419 and 500, which the converted
/// site serves, and 403, 429 and 503, which it never answers (P2R-760, P2R-788).
const OWN_ERROR_VIEWS: [&str; 6] = ["404", "419", "500", "403", "429", "503"];

/// The statuses whose own error view the converted site serves (P2R-760, P2R-788).
const SERVED_ERROR_VIEWS: [&str; 3] = ["404", "419", "500"];

/// The `OWN_ERRORS` table of a site's routes module: each status whose own error view the
/// converted site serves, with the view's function (P2R-760).
fn own_errors(views: &[String]) -> String {
    let served: Vec<String> = views
        .iter()
        .filter_map(|view| {
            let status = view
                .strip_prefix("errors.")
                .filter(|status| SERVED_ERROR_VIEWS.contains(status))?;
            Some(format!(
                "    ({status}, crate::blade_views::{}),",
                convert::blade_lower::function_name(view)
            ))
        })
        .collect();
    format!(
        "\n/// Each status whose own error view the site serves, with the view (P2R-760).\npub const OWN_ERRORS: [(u16, fn(&crate::php2rust::http::Request) -> String); {}] = [\n{}\n];\n",
        served.len(),
        served.join("\n")
    )
}

/// The line of a problem with `message` at the byte offset `at` of `source` (P2R-03).
fn problem_at(shown: String, source: &str, at: usize, message: &str) -> String {
    let before = &source[..at.min(source.len())];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    format!("{shown}:{line}:{column}: {message}\n")
}

/// Lowers each controller method that a web route names, in its file, as a view is lowered
/// (P2R-781), and gives each view every key its calls pass. A call that leaves a key unset
/// passes null, which the view may read only under `isset`; a closure route's
/// What `lower_controllers` gives: each view's keys, the problems, and the routed methods
/// that answer a text (P2R-782, P2R-792).
type Lowerings = (
    Vec<(String, Vec<String>)>,
    String,
    Vec<convert::controller_lower::TextAnswer>,
    Vec<(String, String)>,
);

/// `view('<name>')` passes no data, so its view takes none (P2R-782). `view_source` gives a
/// view's shown path and source by its name.
fn lower_controllers(
    inputs: &mut [convert::Input],
    controllers: &[convert::app::ControllerRoute],
    (views, mailables): (&[String], &[String]),
    routes: &str,
    view_source: &dyn Fn(&str) -> Option<(String, String)>,
    builder: &[String],
) -> Lowerings {
    let mut data: Vec<(String, Vec<String>)> = Vec::new();
    let mut problems = String::new();
    let mut answers = Vec::new();
    let mut redirects = Vec::new();
    if controllers.is_empty() {
        return (data, problems, answers, redirects);
    }
    // The first pass reads each call's keys; a view's keys are all its calls pass, in the
    // order first passed.
    let mut calls: Vec<(String, Vec<String>, usize, String, String)> = Vec::new();
    // The models' local scopes, which a lowered method's calls inline (P2R-474).
    let texts: Vec<String> = inputs
        .iter()
        .map(|input| String::from_utf8_lossy(&input.source).into_owned())
        .collect();
    // A scope that Eloquent's Builder has a method of the name for is never reached, so its
    // calls stay as they are (P2R-474).
    let sources: Vec<&str> = texts.iter().map(String::as_str).collect();
    let mut scopes = convert::controller_lower::scopes(&sources);
    scopes.retain(|(_, name, _)| !builder.contains(name));
    // A scope reached through a relation of a variable, `$x-><relation>()`, by the owner
    // `-><relation>` (P2R-799).
    let through: Vec<convert::controller_lower::Scope> =
        convert::controller_lower::relations(&sources)
            .iter()
            .flat_map(|(relation, target)| {
                scopes
                    .iter()
                    .filter(move |(owner, _, _)| owner == target)
                    .map(move |(_, name, links)| {
                        (format!("->{relation}"), name.clone(), links.clone())
                    })
            })
            .collect();
    scopes.extend(through);
    for input in inputs.iter() {
        let source = String::from_utf8_lossy(&input.source).into_owned();
        match convert::controller_lower::lower_with(
            &source,
            controllers,
            (views, mailables),
            &|_| Vec::new(),
            &scopes,
        ) {
            Ok(None) => {}
            Err(at) => problems.push_str(&problem_at(
                input.shown.clone(),
                &source,
                at,
                convert::controller_lower::FORM,
            )),
            Ok(Some(lowered)) => {
                for (view, keys, at) in lowered.calls {
                    match data.iter_mut().find(|(other, _)| *other == view) {
                        Some((_, all)) => {
                            for key in &keys {
                                if !all.contains(key) {
                                    all.push(key.clone());
                                }
                            }
                        }
                        None => data.push((view.clone(), keys.clone())),
                    }
                    calls.push((view, keys, at, input.shown.clone(), source.clone()));
                }
            }
        }
    }
    for (view, keys, at, shown, source) in &calls {
        let all = data
            .iter()
            .find(|(other, _)| other == view)
            .map(|(_, all)| all.clone())
            .unwrap_or_default();
        // A closure route's view takes no data.
        let closure = routes.contains(&format!(
            "Action::View(crate::blade_views::{})",
            convert::blade_lower::function_name(view)
        ));
        if closure && !all.is_empty() {
            let message = format!("every call of the view {view} passes the same keys (P2R-782)");
            problems.push_str(&problem_at(shown.clone(), source, *at, &message));
            continue;
        }
        // A key this call leaves unset is read only under `isset` in the view.
        for key in all.iter().filter(|key| !keys.contains(key)) {
            let Some((view_shown, view_text)) = view_source(view) else {
                continue;
            };
            if let Some(read) = unguarded_read(&view_text, key) {
                let message = format!(
                    "the view {view} reads ${key}, which a call leaves unset, outside isset(${key}) (P2R-782)"
                );
                problems.push_str(&problem_at(view_shown, &view_text, read, &message));
            }
        }
    }
    let every_key = |view: &str| {
        data.iter()
            .find(|(other, _)| other == view)
            .map(|(_, all)| all.clone())
            .unwrap_or_default()
    };
    for input in inputs.iter_mut() {
        let source = String::from_utf8_lossy(&input.source).into_owned();
        if let Ok(Some(lowered)) = convert::controller_lower::lower_with(
            &source,
            controllers,
            (views, mailables),
            &every_key,
            &scopes,
        ) {
            input.view = Some((input.source.clone(), lowered.map));
            input.source = lowered.php.into_bytes();
            answers.extend(lowered.answers);
            redirects.extend(lowered.redirects);
        }
    }
    problems = problems
        .lines()
        .fold(Vec::<&str>::new(), |mut seen, line| {
            if !seen.contains(&line) {
                seen.push(line);
            }
            seen
        })
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    (data, problems, answers, redirects)
}

/// The offset of the first read of `$key` in a view's source that is not inside
/// `isset($key)`, not before `??`, and not between `@if (isset($key))` or `@isset($key)`
/// and the next `@endif` or `@endisset`, which may end such a block early and so only stops
/// more (P2R-782).
fn unguarded_read(source: &str, key: &str) -> Option<usize> {
    let variable = format!("${key}");
    let compact = |text: &str| {
        text.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
    };
    let mut guarded: Vec<(usize, usize)> = Vec::new();
    for opener in ["@if", "@isset"] {
        for (start, _) in source.match_indices(opener) {
            let rest = &source[start + opener.len()..];
            let head: String = compact(rest.split('\n').next().unwrap_or_default());
            let opens = if opener == "@if" {
                head.starts_with(&format!("(isset({variable}))"))
            } else {
                head.starts_with(&format!("({variable})"))
            };
            if !opens {
                continue;
            }
            let close = if opener == "@if" {
                "@endif"
            } else {
                "@endisset"
            };
            let end = source[start..]
                .find(close)
                .map_or(source.len(), |at| start + at);
            guarded.push((start, end));
        }
    }
    source
        .match_indices(&variable)
        .map(|(at, _)| at)
        .find(|&at| {
            let after = source[at + variable.len()..].chars().next();
            if after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                return false;
            }
            let before = compact(&source[source[..at].rfind('\n').map_or(0, |n| n + 1)..at]);
            let in_isset = before.ends_with("isset(");
            // `??` reads null as it reads an unset variable.
            let coalesced = source[at + variable.len()..]
                .trim_start_matches([' ', '\t'])
                .starts_with("??");
            let in_block = guarded.iter().any(|&(start, end)| start < at && at < end);
            // The true branch of `isset($key) ? .. : ..`, which PHP runs only where the key
            // is set: the test alone opens the condition (no `!`, `||` or `or` before it), and
            // no `:` but `::` lies between the `?` and the read.
            let line = &source[source[..at].rfind('\n').map_or(0, |n| n + 1)..at];
            let in_true_branch = line
                .rfind(&format!("isset({variable})"))
                .filter(|&test| {
                    let before = compact(&line[..test]);
                    // `=` only as an assignment, not as the end of `==`, `<=` or `>=`.
                    let assigned = before.strip_suffix('=').is_some_and(|rest| {
                        !rest.ends_with(['=', '!', '<', '>', '.', '+', '-', '*', '/', '%', '?'])
                    });
                    before.is_empty()
                        || assigned
                        || ["{{", "{!!", "(", ",", "[", "=>"]
                            .iter()
                            .any(|opener| before.ends_with(opener))
                })
                .map(|test| &line[test + "isset()".len() + variable.len()..])
                .and_then(|rest| rest.trim_start().strip_prefix('?'))
                .is_some_and(|branch| {
                    !branch.starts_with([':', '?']) && !branch.replace("::", "").contains(':')
                });
            !in_isset && !coalesced && !in_block && !in_true_branch
        })
}

/// Converts a site app whole (P2R-720 to P2R-727): its read files, `routes/web.php`, the
/// views of Laravel it answers with, and `app/` when it holds code.
fn convert_site(mut app: SiteApp<'_>) -> ExitCode {
    // The typed session helpers of the lowered views (P2R-763).
    if !app.views.is_empty() {
        app.included.push(convert::Included {
            name: "php2rust://blade-helpers.php".to_owned(),
            source: convert::blade_lower::HELPERS.as_bytes().to_vec(),
        });
    }
    let shown = app.shown;
    let mut problems = app.read.problems.clone();
    let below = |name: &str| {
        if shown.ends_with('/') {
            format!("{shown}{name}")
        } else {
            format!("{shown}/{name}")
        }
    };
    let mut routes_text = None;
    let mut web_seen = false;
    // The controller routes, as class and method in lower case, and the site's own views
    // (P2R-780).
    let mut controllers: Vec<convert::app::ControllerRoute> = Vec::new();
    let mut route_names: Vec<convert::app::RouteName> = Vec::new();
    let mut site_views: Vec<String> = Vec::new();
    for file in app.site_files {
        let file = convert::app::ReadFile {
            shown: file.shown,
            name: file.name,
            source: file.source,
        };
        if file.name == "routes/console.php" {
            problems.push_str(&convert::app::read_console(file, app.site));
            continue;
        }
        web_seen = true;
        let views: Vec<String> = app
            .views
            .iter()
            .map(|path| {
                path.to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches("resources/views/")
                    .trim_end_matches(".blade.php")
                    .replace('/', ".")
            })
            .collect();
        let shown = file.shown.clone();
        site_views.clone_from(&views);
        match convert::app::web_table(file, app.site.health, &views) {
            Ok((text, routed, named)) => {
                controllers = routed;
                route_names = named;
                // A cached route needs the package, whose config the server reads, or it
                // would run uncached (P2R-772).
                let installed = convert::laravel_config::PACKAGES
                    .iter()
                    .any(|(name, path, _)| {
                        *name == "responsecache" && app.input.join(path).is_file()
                    });
                if text.contains("cached: true") && !installed {
                    problems.push_str(&format!(
                        "{shown}:1:1: a route group behind CacheResponse needs spatie/laravel-responsecache in vendor/, which the site does not hold (P2R-772)\n"
                    ));
                }
                if text.contains("cached: true")
                    && let Some(lines) = convert::app::moved_cache_store(app.input, &below)
                {
                    problems.push_str(&lines);
                }
                routes_text = Some(format!("{text}{}", own_errors(&views)));
            }
            Err(lines) => problems.push_str(&lines),
        }
    }
    if !web_seen {
        problems.push_str(&format!(
            "{shown}: the app holds no routes/web.php, which bootstrap/app.php names (P2R-721)\n"
        ));
    }
    if app.site.commands && !app.input.join("routes/console.php").is_file() {
        problems.push_str(&format!(
            "{shown}: the app holds no routes/console.php, which bootstrap/app.php names (P2R-720)\n"
        ));
    }
    // A site app reads no routes/api.php (P2R-720).
    for file in app.routes {
        problems.push_str(&format!(
            "{}:1:1: a Laravel app converts no PHP file at this path (P2R-700)\n",
            file.shown
        ));
    }
    if app.input.join("lang").is_dir() {
        problems.push_str(&format!(
            "{}: a site app converts only without a lang directory, whose translations __() would read (P2R-727)\n",
            below("lang")
        ));
    }
    for path in app.stray {
        let name = path.to_string_lossy().replace('\\', "/");
        problems.push_str(&format!(
            "{}:1:1: a Laravel app converts no PHP file at this path (P2R-700)\n",
            below(&name)
        ));
    }
    // An admin panel on Filament stays in PHP behind a split deployment when its provider
    // names its path: its files, and the user model only it reads, are left out (P2R-919);
    // otherwise each file stops by name (P2R-728).
    let (panel, converted): (Vec<&PathBuf>, Vec<&PathBuf>) =
        app.converted.iter().partition(|path| {
            path.starts_with("app/Filament") || path.starts_with("app/Providers/Filament")
        });
    let providers: Vec<&&PathBuf> = panel
        .iter()
        .filter(|path| path.starts_with("app/Providers/Filament"))
        .collect();
    let named = |path: &Path| {
        fs::read_to_string(app.input.join(path)).is_ok_and(|source| panel_path(&source).is_some())
    };
    let split = !providers.is_empty() && providers.iter().all(|path| named(path));
    for path in &panel {
        let name = path.to_string_lossy().replace('\\', "/");
        if split {
            continue;
        }
        if !providers.is_empty() && providers.contains(&path) && !named(path) {
            problems.push_str(&format!(
                "{}:1:1: the admin panel's provider names its path only as ->path('<prefix>') of a string literal (P2R-919)\n",
                below(&name)
            ));
        } else {
            problems.push_str(&format!(
                "{}:1:1: an admin panel built on Filament does not convert, because its behaviour lives in vendor/filament and vendor/livewire, which php2rust does not convert (P2R-728)\n",
                below(&name)
            ));
        }
    }
    let converted: Vec<PathBuf> = converted
        .into_iter()
        .filter(|path| {
            !(split
                && fs::read_to_string(app.input.join(path)).is_ok_and(|source| panel_user(&source)))
        })
        .cloned()
        .collect();
    // Laravel's own views that a site app answers with, from its vendor/ (P2R-727).
    let source = |name: &str, path: &str| convert::blade::Source {
        name: name.to_owned(),
        shown: below(path),
        bytes: fs::read(app.input.join(path)).ok(),
    };
    let foundation = "vendor/laravel/framework/src/Illuminate/Foundation";
    let views: Vec<convert::blade::Source> = ["404", "419", "500", "minimal"]
        .into_iter()
        .map(|view| {
            source(
                &format!("errors::{view}"),
                &format!("{foundation}/Exceptions/views/{view}.blade.php"),
            )
        })
        .chain([source(
            "health-up",
            &format!("{foundation}/resources/health-up.blade.php"),
        )])
        .collect();
    let symfony = "vendor/symfony/error-handler/Resources";
    let views = convert::blade::module(
        &views,
        &source("error", &format!("{symfony}/views/error.html.php")),
        &source("error.css", &format!("{symfony}/assets/css/error.css")),
    );
    let views = match views {
        Ok(text) => Some(text),
        Err(lines) => {
            problems.push_str(&lines);
            None
        }
    };
    // The app and session values the server evaluates at start (P2R-751), and the keys the
    // views read through `config()` (P2R-753).
    let storage = storage_keys(app.input, app.views);
    let mut config_keys = view_config_keys(app.input, app.views);
    config_keys.extend(storage.iter().cloned());
    // Laravel's English line shows where `app.locale` or `app.fallback_locale` is `en`, and
    // the key where neither is (P2R-796).
    let translations = translations(app.input, app.views);
    let locales: Vec<String> = if translations
        .iter()
        .any(|(key, line)| line.as_deref().is_some_and(|line| line != key))
    {
        vec!["app.locale".to_owned(), "app.fallback_locale".to_owned()]
    } else {
        Vec::new()
    };
    config_keys.extend(locales.iter().cloned());
    let (settings, view_config) =
        convert::app::site_config(app.input, &below, &app.read.laravel, &config_keys)
            .unwrap_or_else(|lines| {
                problems.push_str(&lines);
                (String::new(), Vec::new())
            });
    // Every key of `Storage::url()` needs a value in the evaluated forms (P2R-785).
    if let Some(key) = storage.iter().find(|key| !view_config.contains(key)) {
        problems.push_str(&format!(
            "{}:1:1: the config key {key}, which Storage::url reads, is outside the forms the server evaluates (P2R-785)\n",
            below("config/filesystems.php")
        ));
    }
    if let Some(key) = locales.iter().find(|key| !view_config.contains(key)) {
        problems.push_str(&format!(
            "{}:1:1: the config key {key}, which __() reads, is outside the forms the server evaluates (P2R-796)\n",
            below("config/app.php")
        ));
    }
    let mut inputs = match read_inputs(app.input, shown, &converted) {
        Ok(inputs) => inputs,
        Err(reason) => return invalid(reason),
    };
    // An empty service provider changes nothing, so it is read, not converted (P2R-766).
    inputs.retain(|input| !convert::app::empty_provider(&input.source));
    // A controller route's method lowers as a view does, before the views' types are
    // read from its calls (P2R-781, P2R-782).
    let routes_seen = routes_text.as_deref().unwrap_or_default();
    let view_source = |view: &str| {
        let path = format!("resources/views/{}.blade.php", view.replace('.', "/"));
        let source = fs::read_to_string(app.input.join(&path)).ok()?;
        Some((below(&path), source))
    };
    // A mailable lowers to a plain class whose `send()` calls its view with its properties,
    // which the view takes as data and Mago types at that call (P2R-917); a controller's
    // `Mail` statement lowers only for a mailable that lowered (P2R-918).
    let mut mailables: Vec<String> = Vec::new();
    let mut mail_data: Vec<(String, Vec<String>)> = Vec::new();
    for input in inputs.iter_mut() {
        let source = String::from_utf8_lossy(&input.source).into_owned();
        match convert::mail_lower::lower(&source, &site_views) {
            Ok(None) => {}
            Err(at) => problems.push_str(&problem_at(
                input.shown.clone(),
                &source,
                at,
                convert::mail_lower::FORM,
            )),
            Ok(Some(lowered)) => {
                input.view = Some((input.source.clone(), lowered.map));
                input.source = lowered.php.into_bytes();
                mailables.push(lowered.class);
                let keys: Vec<String> = lowered.data.into_iter().map(|(key, _)| key).collect();
                mail_data.push((lowered.view, keys));
            }
        }
    }
    let (mut data, lines, answers, redirects) = lower_controllers(
        &mut inputs,
        &controllers,
        (&site_views, &mailables),
        routes_seen,
        &view_source,
        &convert::controller_lower::builder_methods(app.input),
    );
    problems.push_str(&lines);
    for (view, keys) in mail_data {
        match data.iter_mut().find(|(other, _)| *other == view) {
            Some((_, all)) => {
                for key in keys {
                    if !all.contains(&key) {
                        all.push(key);
                    }
                }
            }
            None => data.push((view, keys)),
        }
    }
    let types = component_types(
        (app.input, app.views, app.read),
        (app.targets, &app.included, &app.migrations),
        &below,
        &inputs,
        &data,
    );
    let (lowered, lines) = lower_views(app.input, &below, app.views, &types, &data);
    inputs.extend(lowered);
    problems.push_str(&lines);
    let converted = if inputs.is_empty() {
        Ok((
            Vec::new(),
            app.read.middleware.iter().map(|_| None).collect(),
        ))
    } else {
        let parts = convert::app::Parts {
            routes: Vec::new(),
            middleware: app
                .read
                .middleware
                .iter()
                .map(|(class, _)| class.clone())
                .collect(),
            config: app.read.config.clone(),
            site: true,
            view_types: false,
            view_config,
            translations,
            route_names,
        };
        convert::convert_crate(
            inputs,
            app.included,
            app.migrations,
            app.targets,
            (true, &parts),
        )
        .map(|(files, _, middleware)| (files, middleware))
    };
    match (problems.is_empty(), routes_text, views, converted) {
        (true, Some(routes), Some(views), Ok((files, paths))) => {
            // The middleware count once the rest of the app converts (P2R-730, P2R-733).
            let foreign: String = paths
                .iter()
                .zip(&app.read.middleware)
                .filter(|(path, _)| path.is_none())
                .map(|(_, (_, line))| line.as_str())
                .collect();
            if !foreign.is_empty() {
                eprint!("{foreign}");
                return ExitCode::from(1);
            }
            let paths: Vec<(&String, bool)> = paths
                .iter()
                .flatten()
                .zip(app.read.prepended.iter().copied())
                .collect();
            // When the views are the only namespace that declares functions, their
            // namespace is the crate's root (P2R-172), not a module.
            let at_root = !files
                .iter()
                .any(|(name, _)| name == "blade_views.rs" || name.starts_with("blade_views/"));
            let mut routes = if at_root {
                routes.replace("crate::blade_views::", "crate::")
            } else {
                routes
            };
            // Each controller route calls its converted method on a new controller: the
            // one module that declares the class's struct (P2R-780).
            for (n, (class, method, parameters)) in controllers.iter().enumerate() {
                let short = class.rsplit('\\').next().unwrap_or_default();
                let found: Vec<&String> = files
                    .iter()
                    .filter(|(_, text)| {
                        text.lines().any(|line| {
                            line.strip_prefix("pub struct ")
                                .and_then(|rest| rest.split([' ', '{', '<']).next())
                                .is_some_and(|name| name.eq_ignore_ascii_case(short))
                        })
                    })
                    .map(|(name, _)| name)
                    .collect();
                let (Some(rust_method), [file]) = (names::rust_name(method), found.as_slice())
                else {
                    eprintln!(
                        "{}:1:1: the class {class} of a route converts to no one struct (P2R-780)",
                        below("routes/web.php")
                    );
                    return ExitCode::from(1);
                };
                let module = file.trim_end_matches(".rs").trim_end_matches("/mod");
                let module = if module == "lib" {
                    "crate".to_owned()
                } else {
                    format!("crate::{}", module.replace('/', "::"))
                };
                let struct_name = files
                    .iter()
                    .find(|(name, _)| name == *file)
                    .and_then(|(_, text)| {
                        text.lines().find_map(|line| {
                            line.strip_prefix("pub struct ")
                                .and_then(|rest| rest.split([' ', '{', '<']).next())
                                .filter(|name| name.eq_ignore_ascii_case(short))
                                .map(str::to_owned)
                        })
                    })
                    .unwrap_or_default();
                // A method that throws returns `Result<String, PhpException>` (P2R-783).
                let signature = format!("pub fn {rust_method}(");
                let throws = files
                    .iter()
                    .find(|(name, _)| name == *file)
                    .and_then(|(_, text)| {
                        let at = text.find(&signature)?;
                        let rest = &text[at..];
                        rest.find('{').map(|end| rest[..end].contains("-> Result<"))
                    })
                    .unwrap_or(false);
                // A method that answers a text with a literal status and headers (P2R-792).
                let answer = answers
                    .iter()
                    .find(|(other, name, _, _)| other == class && name.eq_ignore_ascii_case(method))
                    .map(|(_, _, status, headers)| (*status, headers.as_slice()));
                // A method that answers with a redirect (P2R-903).
                let redirect = redirects
                    .iter()
                    .any(|(other, name)| other == class && name.eq_ignore_ascii_case(method));
                routes = routes.replace(
                    &convert::app::controller_mark(n),
                    &convert::app::controller_action(
                        &format!("{module}::{struct_name}"),
                        &rust_method,
                        parameters.len(),
                        (throws, answer, redirect),
                    ),
                );
            }
            let routes = format!(
                "{routes}{}{settings}\n/// Whether Livewire, which Laravel discovers, tracks the `@vite` tags (P2R-920).\npub const VITE_TRACK: bool = {};\n",
                convert::app::pipeline(&paths, app.site.trusted),
                vite_track(app.input)
            );
            let config = convert::app::config_module(&app.read.config);
            // `Str::markdown()` needs a league release that its fuzz compares (P2R-901).
            let markdown = convert::markdown::FUNCTION;
            if views.contains(markdown) || files.iter().any(|(_, text)| text.contains(markdown)) {
                let installed = fs::read_to_string(app.input.join("vendor/composer/installed.php"));
                if let Some(problem) = convert::markdown::release_problem(installed.ok().as_deref())
                {
                    eprintln!("{}:1:1: {problem}", below("vendor/composer/installed.php"));
                    return ExitCode::from(1);
                }
            }
            // The HTTP client needs a Guzzle release that P2R-913 measures, and mail a
            // symfony/mime release that P2R-918 measures.
            let installed =
                fs::read_to_string(app.input.join("vendor/composer/installed.php")).ok();
            let checks: [(&str, ReleaseCheck); 2] = [
                (
                    convert::app::CLIENT_MODULE,
                    convert::client::release_problem,
                ),
                (convert::app::MAIL_MODULE, convert::mails::release_problem),
            ];
            for (module, check) in checks {
                if files.iter().any(|(_, text)| text.contains(module))
                    && let Some(problem) = check(installed.as_deref())
                {
                    eprintln!("{}:1:1: {problem}", below("vendor/composer/installed.php"));
                    return ExitCode::from(1);
                }
            }
            let files = convert::app::site_crate(files, &routes, &config, &views).ok_or_else(|| {
                Failure::Refused(format!(
                    "{shown}: a namespace of the app gives a module php2rust, which the crate of an app holds (P2R-705)\n"
                ))
            });
            written_crate(app.output, shown, files)
        }
        (_, _, _, converted) => {
            eprint!("{problems}");
            match converted {
                Err(Failure::Invalid(text)) => {
                    eprint!("{text}");
                    ExitCode::from(2)
                }
                Err(Failure::Refused(lines)) => {
                    eprint!("{lines}");
                    ExitCode::from(1)
                }
                Ok(_) => ExitCode::from(1),
            }
        }
    }
}

/// The `.php` files under each `--include` path, in byte order of their paths, read for
/// their symbols only; a file that cannot be read, is not UTF-8 or has a path below the
/// include path that is not UTF-8 is skipped. A path that
/// does not exist, or is neither a file nor a directory, is refused (P2R-340).
fn included_files(paths: &[PathBuf]) -> Result<Vec<convert::Included>, String> {
    let mut included = Vec::new();
    for (index, root) in paths.iter().enumerate() {
        let shown = root.display().to_string();
        let mut relative = Vec::new();
        if root.is_dir() {
            php_files(root, Path::new(""), &mut relative)
                .map_err(|err| format!("{shown}: cannot read the include path: {err}"))?;
        } else if root.is_file() {
            relative.push(PathBuf::new());
        } else if root.exists() {
            return Err(format!(
                "{shown}: the include path is neither a file nor a directory"
            ));
        } else {
            return Err(format!("{shown}: the include path does not exist"));
        }
        relative.sort_by(|a, b| {
            a.as_os_str()
                .as_encoded_bytes()
                .cmp(b.as_os_str().as_encoded_bytes())
        });
        // In Composer's vendor directory PHP loads a file named `.<x>` only through the
        // class map or the files list, because no PSR-4 class name starts with `.`; an IDE
        // stub there may declare a framework class again (P2R-700).
        let lists: String = ["autoload_classmap.php", "autoload_files.php"]
            .iter()
            .filter_map(|list| fs::read_to_string(root.join("composer").join(list)).ok())
            .collect();
        let composer = root.join("composer/autoload_classmap.php").is_file();
        for path in relative {
            let hidden = path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
            if composer
                && hidden
                && !lists.contains(&format!("/{}'", path.to_string_lossy().replace('\\', "/")))
            {
                continue;
            }
            // Mago knows the file by a name no input can have, the same on every machine:
            // the option's position and the path below it. A path that is not UTF-8 is
            // skipped, because a lossy name could equal another file's.
            let Some(below) = path
                .components()
                .map(|part| part.as_os_str().to_str())
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let name = format!("\0include {index}/{}", below.join("/"));
            let file = if path.as_os_str().is_empty() {
                root.clone()
            } else {
                root.join(&path)
            };
            let Ok(source) = fs::read(&file) else {
                continue;
            };
            if std::str::from_utf8(&source).is_err() {
                continue;
            }
            included.push(convert::Included { name, source });
        }
    }
    Ok(included)
}

/// The migrations of `--migrations`: the regular files directly in the directory whose
/// names match `*_*.php` and do not start with `.`, as Laravel reads them, in byte order of
/// the names without `.php`.
/// A file that cannot be read or is not UTF-8 has no source (P2R-400).
fn migration_files(dir: &Path) -> Result<Vec<convert::Migration>, String> {
    let shown = dir.display().to_string();
    if !dir.is_dir() {
        let why = if dir.exists() {
            "the migrations path is not a directory"
        } else {
            "the migrations directory does not exist"
        };
        return Err(format!("{shown}: {why}"));
    }
    let entries = fs::read_dir(dir)
        .map_err(|err| format!("{shown}: cannot read the migrations directory: {err}"))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|err| format!("{shown}: cannot read the migrations directory: {err}"))?;
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        // PHP's glob() does not match a leading `.` with `*` (macOS `._` files).
        let migration = !bytes.starts_with(b".")
            && bytes
                .strip_suffix(b".php")
                .is_some_and(|stem| stem.contains(&b'_'));
        // Laravel requires a symlink to a file as well.
        if migration && dir.join(&name).is_file() {
            names.push(name);
        }
    }
    names.sort_by(|a, b| {
        let stem = |name: &std::ffi::OsString| name.as_encoded_bytes().len() - ".php".len();
        a.as_encoded_bytes()[..stem(a)].cmp(&b.as_encoded_bytes()[..stem(b)])
    });
    Ok(names
        .into_iter()
        .map(|name| {
            let file = name.to_string_lossy();
            let shown = if shown.ends_with('/') {
                format!("{shown}{file}")
            } else {
                format!("{shown}/{file}")
            };
            let source = fs::read(dir.join(&name))
                .ok()
                .filter(|bytes| std::str::from_utf8(bytes).is_ok());
            convert::Migration { shown, source }
        })
        .collect())
}

/// Adds the path below `dir` of every regular `.php` file under it to `found`, without
/// following symbolic links (P2R-170).
fn php_files(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = dir.join(entry.file_name());
        if kind.is_dir() {
            php_files(root, &path, found)?;
        } else if kind.is_file() && entry.file_name().as_encoded_bytes().ends_with(b".php") {
            found.push(path);
        }
    }
    Ok(())
}

/// Refuses a crate output that exists, whose parent directory does not exist, or that is
/// inside the input directory (P2R-170).
fn check_crate_output(input: &Path, output: &Path) -> Result<(), String> {
    let shown = output.display();
    if output.symlink_metadata().is_ok() {
        return Err(format!("{shown}: the output directory already exists"));
    }
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    // A regular file as the parent fails here too, before any conversion.
    let (Ok(parent), Ok(input)) = (fs::canonicalize(parent), fs::canonicalize(input)) else {
        return Err(format!(
            "{shown}: the output's parent directory does not exist"
        ));
    };
    if !parent.is_dir() {
        return Err(format!(
            "{shown}: the output's parent directory does not exist"
        ));
    }
    if parent.starts_with(&input) {
        return Err(format!(
            "{shown}: the output directory is inside the input directory"
        ));
    }
    Ok(())
}

/// The output files, each a path in the crate and its text, laid out by rustfmt from
/// `root`, the file that names the others (P2R-190). rustfmt runs in a new directory under
/// the system's temporary directory, with an empty configuration file, so no
/// `rustfmt.toml` near the output or in the user's configuration changes the layout; a
/// second run with `--check` proves the layout settled.
fn laid_out(
    shown: &str,
    files: Vec<(String, String)>,
    root: &str,
) -> Result<Vec<(String, String)>, Failure> {
    let result = private_dir().and_then(|dir| {
        let result = format_in(&dir, files, root);
        let _ = fs::remove_dir_all(&dir);
        result
    });
    result.map_err(|reason| {
        Failure::Invalid(format!("{shown}: cannot lay out the output: {reason}\n"))
    })
}

/// A new directory under the system's temporary directory that only this user can enter.
/// It must not exist yet: on a shared temporary directory another user could have made
/// a directory or a symbolic link of a guessed name.
fn private_dir() -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    for attempt in 0..100 {
        let dir = base.join(format!("php2rust-{}-{stamp}-{attempt}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("cannot create a temporary directory: {err}")),
        }
    }
    Err("cannot create a temporary directory".to_owned())
}

fn format_in(
    dir: &Path,
    files: Vec<(String, String)>,
    root: &str,
) -> Result<Vec<(String, String)>, String> {
    let config = dir.join("rustfmt.toml");
    let tree = dir.join("crate");
    let io = |err: std::io::Error| format!("cannot write a temporary file: {err}");
    fs::create_dir_all(&tree).map_err(io)?;
    fs::write(&config, "").map_err(io)?;
    for (path, text) in &files {
        let target = tree.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        fs::write(target, text).map_err(io)?;
    }
    // One fixed message for each failure, so stderr never holds a temporary path (P2R-06).
    let rustfmt = |check: bool| {
        let mut command = Command::new("rustfmt");
        // A rustup proxy would otherwise download a missing toolchain.
        command.env("RUSTUP_AUTO_INSTALL", "0");
        command
            .args(["--edition", "2024", "--config-path"])
            .arg(&config);
        if check {
            command.arg("--check");
        }
        command
            .arg(tree.join(root))
            .output()
            .map_err(|_| "cannot run rustfmt, which must be on PATH".to_owned())
    };
    if !rustfmt(false)?.status.success() {
        return Err("rustfmt failed on the output".to_owned());
    }
    if !rustfmt(true)?.status.success() {
        return Err("rustfmt changes its own layout when it runs again".to_owned());
    }
    files
        .into_iter()
        .map(|(path, _)| {
            let text = fs::read_to_string(tree.join(&path))
                .map_err(|err| format!("cannot read a temporary file: {err}"))?;
            Ok((path, text))
        })
        .collect()
}

/// Writes the crate into a temporary directory beside `output` and renames it into place,
/// so a failed write never leaves a partial crate (P2R-170).
fn write_crate(output: &Path, files: &[(String, String)]) -> std::io::Result<()> {
    let mut temporary = output.as_os_str().to_owned();
    temporary.push(".php2rust-tmp");
    let temporary = PathBuf::from(temporary);
    // A temporary directory left by another run fails here, so its files never join the
    // crate, and it is not removed.
    fs::create_dir(&temporary)?;
    let result = files
        .iter()
        .try_for_each(|(path, text)| {
            let target = temporary.join(path);
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(target, text)
        })
        .and_then(|()| fs::rename(&temporary, output));
    if result.is_err() {
        let _ = fs::remove_dir_all(&temporary);
    }
    result
}

/// Refuses an output path that resolves to the input file, or whose directory does not
/// exist (P2R-04).
fn check_output(input: &Path, output: &Path) -> Result<(), String> {
    let shown = output.display();
    if let (Ok(a), Ok(b)) = (fs::canonicalize(input), fs::canonicalize(output))
        && a == b
    {
        return Err(format!("{shown}: the output file is the input file"));
    }
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    if !parent.is_dir() {
        return Err(format!("{shown}: the output directory does not exist"));
    }
    Ok(())
}

/// Writes through a temporary file in the same directory and renames it into place, so a
/// failed write never leaves a partial output file (P2R-05).
fn write_atomically(output: &Path, text: &str) -> std::io::Result<()> {
    let mut temporary = output.as_os_str().to_owned();
    temporary.push(".php2rust-tmp");
    let temporary = PathBuf::from(temporary);
    let result = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, output));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn invalid(reason: String) -> ExitCode {
    eprintln!("{reason}");
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(list: &[&str]) -> std::collections::BTreeSet<String> {
        list.iter().map(|part| (*part).to_owned()).collect()
    }

    /// P2R-700: in Composer's vendor directory a file named `.<x>` is read only when the
    /// class map or the files list names it.
    #[test]
    fn a_hidden_vendor_file_is_read_only_through_composer() {
        let root = std::env::temp_dir().join(format!("php2rust-vendor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in [
            (
                "composer/autoload_classmap.php",
                "<?php\n\nreturn array(\n    'Loaded' => $vendorDir . '/acme/.loaded.php',\n);\n",
            ),
            ("acme/.stubs.php", "<?php\n"),
            ("acme/.loaded.php", "<?php\n"),
            ("acme/Plain.php", "<?php\n"),
        ] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            std::fs::write(file, text).expect("write");
        }
        let names: Vec<String> = super::included_files(std::slice::from_ref(&root))
            .expect("read")
            .into_iter()
            .map(|file| file.name)
            .filter(|name| name.contains("/acme/"))
            .collect();
        std::fs::remove_dir_all(&root).expect("clean up");
        assert_eq!(
            names,
            ["\0include 0/acme/.loaded.php", "\0include 0/acme/Plain.php"]
        );
    }

    #[test]
    fn a_prop_takes_the_kind_its_calls_give() {
        assert_eq!(
            union_parts("list<array{'a': string|int}>|null"),
            ["list<array{'a': string|int}>", "null"]
        );
        let string = parts(&["truthy-lowercase-string", "uppercase-non-empty-string"]);
        assert_eq!(
            prop_hint(&string, None),
            Some(("string".to_owned(), "string".to_owned()))
        );
        assert_eq!(
            prop_hint(&parts(&["App\\Data\\Seo"]), Some("null")),
            Some((
                "?\\App\\Data\\Seo".to_owned(),
                "\\App\\Data\\Seo|null".to_owned()
            ))
        );
        assert_eq!(
            prop_hint(&parts(&["list<string>"]), Some("[]")),
            Some(("array".to_owned(), "array{}|list<string>".to_owned()))
        );
        assert_eq!(
            prop_hint(&parts(&["list{array{'a': string}}"]), Some("[]")),
            Some((
                "array".to_owned(),
                "array{}|list{array{'a': string}}".to_owned()
            ))
        );
        assert_eq!(prop_hint(&parts(&["string", "int"]), None), None);
        assert_eq!(prop_hint(&parts(&["mixed"]), None), None);
        assert_eq!(prop_hint(&parts(&["list<App\\Data\\Seo>"]), None), None);
        assert_eq!(prop_hint(&parts(&["null"]), Some("null")), None);
    }

    #[test]
    fn a_null_only_prop_takes_the_class_the_view_tests() {
        let view = "@php\n    use App\\Models\\Page;\n    use App\\Data as D;\n@endphp\n";
        let test = |body: &str| instanceof_class(&format!("{view}{body}"), "page");
        assert_eq!(
            test("{{ $page instanceof Page ? 1 : 2 }}"),
            Some("App\\Models\\Page".to_owned())
        );
        assert_eq!(
            test("{{ $page instanceof D\\Seo }}"),
            Some("App\\Data\\Seo".to_owned())
        );
        assert_eq!(
            test("{{ $page instanceof \\Acme\\Page }}"),
            Some("Acme\\Page".to_owned())
        );
        assert_eq!(
            test("{{ $page instanceof Other }}"),
            Some("Other".to_owned())
        );
        // Two classes, or none, give no type.
        assert_eq!(
            test("{{ $page instanceof Page }}{{ $page instanceof Other }}"),
            None
        );
        assert_eq!(test("{{ $pages instanceof Page }}"), None);
    }
}
