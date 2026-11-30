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
    if input.join("vendor").is_dir() {
        include.push(input.join("vendor"));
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
fn lower_views(
    input: &Path,
    below: &dyn Fn(&str) -> String,
    views: &[PathBuf],
) -> Result<Vec<convert::Input>, String> {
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
    let mut lowered = Vec::new();
    for (name, view, source) in &sources {
        if view.starts_with("errors.") {
            problems.push_str(&format!(
                "{}:1:1: a site's own error view replaces Laravel's, which the converted site does not serve yet (P2R-760)\n",
                below(name)
            ));
            continue;
        }
        let own = component(view).unwrap_or_default();
        match convert::blade_lower::lower(view, source, &own, &component) {
            Ok(done) => {
                let header = "<?php\n\ndeclare(strict_types=1);\n\nnamespace BladeViews;\n\n";
                let map = done
                    .map
                    .iter()
                    .map(|&(lowered, view, length)| (lowered + header.len(), view, length))
                    .collect();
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
    if problems.is_empty() {
        Ok(lowered)
    } else {
        Err(problems)
    }
}

/// The problem line of a view at the byte offset `at`, which the lowering does not read.
fn view_problem(shown: String, source: &str, at: usize) -> String {
    let before = &source[..at.min(source.len())];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    format!("{shown}:{line}:{column}: {}\n", convert::blade_lower::FORM)
}

/// Converts a site app whole (P2R-720 to P2R-727): its read files, `routes/web.php`, the
/// views of Laravel it answers with, and `app/` when it holds code.
fn convert_site(app: SiteApp<'_>) -> ExitCode {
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
        match convert::app::web_table(file, app.site.health, &views) {
            Ok(text) => routes_text = Some(text),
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
    // An admin panel on Filament stops by name and is not converted (P2R-728).
    let (panel, converted): (Vec<&PathBuf>, Vec<&PathBuf>) =
        app.converted.iter().partition(|path| {
            path.starts_with("app/Filament") || path.starts_with("app/Providers/Filament")
        });
    for path in panel {
        let name = path.to_string_lossy().replace('\\', "/");
        problems.push_str(&format!(
            "{}:1:1: an admin panel built on Filament does not convert, because its behaviour lives in vendor/filament and vendor/livewire, which php2rust does not convert (P2R-728)\n",
            below(&name)
        ));
    }
    let converted: Vec<PathBuf> = converted.into_iter().cloned().collect();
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
    // The app and session values the server evaluates at start (P2R-751).
    let settings =
        convert::app::site_config(app.input, &below, &app.read.laravel).unwrap_or_else(|lines| {
            problems.push_str(&lines);
            String::new()
        });
    let mut inputs = match read_inputs(app.input, shown, &converted) {
        Ok(inputs) => inputs,
        Err(reason) => return invalid(reason),
    };
    match lower_views(app.input, &below, app.views) {
        Ok(lowered) => inputs.extend(lowered),
        Err(lines) => problems.push_str(&lines),
    }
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
            let routes = format!(
                "{routes}{}{settings}",
                convert::app::pipeline(&paths, app.site.trusted)
            );
            let config = convert::app::config_module(&app.read.config);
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
        for path in relative {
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
