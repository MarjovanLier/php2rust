//! The differential harness (P2R-600 to P2R-609, ADR 0010): each fixture under
//! tests/differential runs once on PHP and once on the Rust that php2rust writes, from one
//! JSON file, and PHP is the oracle.
//!
//! `PHP2RUST_FIXTURE=<text>` keeps the fixtures whose file name holds the text, and
//! `PHP2RUST_RECORD=1 cargo test --features apps --test differential golden` writes the
//! golden files from PHP, for review before they are committed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde_json::{Map, Value};

#[path = "support/output_crates.rs"]
mod output_crates;

// No `float`: php2rust converts no float to text, so the Rust driver could not print one
// (P2R-602).
const TYPES: [&str; 7] = [
    "int",
    "string",
    "bool",
    "?int",
    "?string",
    "list<int>",
    "list<string>",
];

const VERSIONS: [&str; 3] = ["8.4", "8.5", "8.6"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn harness() -> PathBuf {
    root().join("tests/differential")
}

fn vendor() -> PathBuf {
    harness().join("laravel/vendor")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Writes to stderr past the test runner, which keeps `eprintln!` of a passing test to
/// itself, so record mode's lines and the skip line show without `--nocapture`.
fn note(line: &str) {
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// The PHP binary: `PHP2RUST_PHP`, or `php` on PATH (P2R-72).
fn php() -> String {
    std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned())
}

/// The version of that binary as `--php` names it, `8.5` for PHP 8.5.13.
fn php_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let full = text(&run(&php(), &["-n", "-r", "echo PHP_VERSION;"], &root()).stdout);
        full.splitn(3, '.').take(2).collect::<Vec<_>>().join(".")
    })
}

/// The flags of every PHP run, those of the folders' P2R-72 run. `-n` skips php.ini, and
/// with it each extension that a build loads as a shared module, as Ubuntu's packages and
/// setup-php do; such a build gets back the ones that php2rust's built-ins and Laravel
/// need with `-d extension=`, `pdo` before `pdo_sqlite`, which needs it.
fn php_flags() -> Vec<String> {
    static FLAGS: OnceLock<Vec<String>> = OnceLock::new();
    FLAGS
        .get_or_init(|| {
            let mut flags: Vec<String> = [
                "-n",
                "-d",
                "display_errors=stderr",
                "-d",
                "error_reporting=E_ALL",
            ]
            .map(str::to_owned)
            .to_vec();
            let probe = ["-n", "-r", "echo implode(',', get_loaded_extensions());"];
            let loaded = text(&run(&php(), &probe, &root()).stdout).to_lowercase();
            let loaded: Vec<&str> = loaded.split(',').collect();
            for extension in ["ctype", "mbstring", "tokenizer", "pdo", "pdo_sqlite"] {
                if !loaded.contains(&extension) {
                    flags.extend(["-d".to_owned(), format!("extension={extension}")]);
                }
            }
            flags
        })
        .clone()
}

fn run(program: &str, args: &[&str], dir: &Path) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|err| panic!("cannot run {program}: {err}"))
}

/// The requirement IDs that docs/spec.md defines, as a fixture name starts with them
/// (`p2r-10`, `p2r-410`).
fn requirement_ids() -> &'static BTreeSet<String> {
    static IDS: OnceLock<BTreeSet<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let spec = fs::read_to_string(root().join("docs/spec.md")).expect("docs/spec.md");
        spec.split("**P2R-")
            .skip(1)
            .filter_map(|rest| rest.split_once("**"))
            .filter_map(|(number, _)| number.parse::<u32>().ok())
            .map(|number| format!("p2r-{number:02}"))
            .collect()
    })
}

/// One fixture file, checked against P2R-600 to P2R-602 and P2R-605 to P2R-607.
struct Fixture {
    tier: String,
    name: String,
    path: PathBuf,
    subject: PathBuf,
    php: Vec<String>,
    laravel: bool,
    // An `app` fixture's subject is the app's directory, and its cases are http cases
    // (P2R-610).
    app: bool,
    masks: Vec<(Regex, String)>,
    // A seeder class that `artisan db:seed` runs after the migration (P2R-611).
    seed: Option<String>,
    // The records of `storage/logs/laravel.log` after the cases, time masked (P2R-910).
    log: Option<String>,
    // The requests to the check service, each as the stub records it (P2R-913).
    service: Option<Vec<String>>,
    // Settings both servers of an app fixture get, such as the mailer (P2R-921).
    env: Vec<(String, String)>,
    // The TLS the SMTP sink offers, one of `TLS_CASES` (P2R-921).
    tls: Option<String>,
    cases: Vec<Map<String, Value>>,
}

/// The TLS cases of the SMTP sink: `starttls` and `implicit` with a certificate for
/// `127.0.0.1` that both sides trust through `SSL_CERT_FILE`, `untrusted` without the
/// variable, and `other-host` with a trusted certificate for another name (P2R-921).
const TLS_CASES: [&str; 4] = ["starttls", "implicit", "untrusted", "other-host"];

impl Fixture {
    /// The directory of a directory subject, which may hold `migrations/`.
    fn migrations(&self) -> Option<PathBuf> {
        Some(self.subject.join("migrations")).filter(|dir| dir.is_dir())
    }

    /// The golden file of a case (P2R-605).
    fn golden(&self, case: &str) -> PathBuf {
        self.path.with_extension("").join(format!("{case}.txt"))
    }

    fn mask(&self, output: &str) -> String {
        self.masks
            .iter()
            .fold(output.to_owned(), |text, (pattern, with)| {
                pattern.replace_all(&text, with.as_str()).into_owned()
            })
    }
}

fn keys(object: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    match object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(format!("{what} has the unknown key {key:?} (P2R-601)")),
        None => Ok(()),
    }
}

fn load(tier: &str, path: &Path) -> Result<Fixture, String> {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_owned();
    if !requirement_ids()
        .iter()
        .any(|id| name.starts_with(&format!("{id}-")))
    {
        return Err("the name starts with no requirement ID of docs/spec.md (P2R-600)".into());
    }
    let source = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let json: Value = serde_json::from_str(&source).map_err(|err| format!("not JSON: {err}"))?;
    let object = json.as_object().ok_or("not a JSON object")?;
    let app = tier == "e2e" && object.contains_key("app");
    let mut top = if app {
        // A site app's answers carry random cookies, which masks replace (P2R-611).
        vec![
            "app", "php", "cases", "masks", "seed", "log", "service", "env", "tls",
        ]
    } else {
        vec!["subject", "php", "laravel", "cases"]
    };
    if tier == "golden" {
        top.push("masks");
    }
    keys(object, &top, "the fixture")?;
    let named = if app { "app" } else { "subject" };
    let subject = object
        .get(named)
        .and_then(Value::as_str)
        .ok_or(format!("the fixture has no {named}"))?;
    let file = harness().join("subjects").join(format!("{subject}.php"));
    let dir = harness().join("subjects").join(subject);
    let subject = if app {
        let dir = harness().join("apps").join(subject);
        if !dir.join("artisan").is_file() {
            return Err(format!(
                "no app {subject} under tests/differential/apps (P2R-610)"
            ));
        }
        dir
    } else if file.is_file() {
        file
    } else if dir.is_dir() {
        dir
    } else {
        return Err(format!(
            "no subject {subject} under tests/differential/subjects"
        ));
    };
    let strings = |key: &str| -> Result<Vec<String>, String> {
        match object.get(key) {
            None => Ok(Vec::new()),
            Some(list) => list
                .as_array()
                .ok_or(format!("{key} is not a list"))?
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_owned)
                        .ok_or(format!("{key} holds a non-string"))
                })
                .collect(),
        }
    };
    let php = strings("php")?;
    if let Some(version) = php
        .iter()
        .find(|version| !VERSIONS.contains(&version.as_str()))
    {
        return Err(format!("php names {version}, which is no target of P2R-10"));
    }
    let laravel = match object.get("laravel") {
        None => false,
        Some(flag) => flag.as_bool().ok_or("laravel is not a boolean")?,
    };
    let masks = masks(object.get("masks"))?;
    // The seeder of rows that no route writes (P2R-611).
    let seed = match object.get("seed") {
        None => None,
        Some(seed) => Some(seed.as_str().ok_or("seed is not a string")?.to_owned()),
    };
    // The records that the app's `Log` calls write, after the cases (P2R-910).
    let log = match object.get("log") {
        None => None,
        Some(log) => Some(log.as_str().ok_or("log is not a string")?.to_owned()),
    };
    // The requests the app sends to the check service, in order (P2R-913).
    let service = match object.get("service") {
        None => None,
        Some(Value::Array(list)) => Some(
            list.iter()
                .map(|request| request.as_str().map(str::to_owned))
                .collect::<Option<Vec<String>>>()
                .ok_or("service is not a list of strings")?,
        ),
        Some(_) => return Err("service is not a list of strings".to_owned()),
    };
    // Settings both servers get, each a string (P2R-921).
    let env = match object.get("env") {
        None => Vec::new(),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_owned())))
            .collect::<Option<Vec<_>>>()
            .ok_or("env is not an object of strings")?,
        Some(_) => return Err("env is not an object of strings".to_owned()),
    };
    let tls = match object.get("tls") {
        None => None,
        Some(Value::String(case)) if TLS_CASES.contains(&case.as_str()) => Some(case.clone()),
        Some(_) => return Err(format!("tls is not one of {}", TLS_CASES.join(", "))),
    };
    let cases = cases(if app { "http" } else { tier }, object.get("cases"))?;
    Ok(Fixture {
        tier: tier.to_owned(),
        name,
        path: path.to_owned(),
        subject,
        php,
        laravel,
        app,
        masks,
        seed,
        log,
        service,
        env,
        tls,
        cases,
    })
}

fn masks(value: Option<&Value>) -> Result<Vec<(Regex, String)>, String> {
    let Some(list) = value else {
        return Ok(Vec::new());
    };
    let list = list.as_array().ok_or("masks is not a list")?;
    list.iter()
        .map(|mask| {
            let mask = mask.as_object().ok_or("a mask is not an object")?;
            keys(mask, &["pattern", "with"], "a mask")?;
            let pattern = mask
                .get("pattern")
                .and_then(Value::as_str)
                .ok_or("a mask has no pattern")?;
            let with = mask
                .get("with")
                .and_then(Value::as_str)
                .ok_or("a mask has no with")?;
            let pattern = Regex::new(pattern).map_err(|err| format!("a mask pattern: {err}"))?;
            Ok((pattern, with.to_owned()))
        })
        .collect()
}

fn cases(tier: &str, value: Option<&Value>) -> Result<Vec<Map<String, Value>>, String> {
    let list = value
        .and_then(Value::as_array)
        .ok_or("the fixture has no list of cases")?;
    if list.is_empty() {
        return Err("the fixture has no cases (P2R-601)".into());
    }
    let (allowed, required): (&[&str], &[&str]) = match tier {
        "http" => (
            &["name", "request", "response"],
            &["name", "request", "response"],
        ),
        "e2e" => (
            &[
                "name",
                "stdin",
                "arguments",
                "files",
                "stdout",
                "exit",
                "written",
            ],
            &["name", "stdout", "exit"],
        ),
        "golden" => (
            &["name", "function", "arguments", "type"],
            &["name", "function", "arguments", "type"],
        ),
        _ => (
            &["name", "function", "arguments", "type", "returns", "stdout"],
            &["name", "function", "arguments", "type", "returns"],
        ),
    };
    let mut names = BTreeSet::new();
    let mut functions = BTreeSet::new();
    let mut found = Vec::new();
    for case in list {
        let case = case.as_object().ok_or("a case is not an object")?;
        let name = case.get("name").and_then(Value::as_str).unwrap_or("?");
        keys(case, allowed, &format!("case {name}"))?;
        if let Some(key) = required.iter().find(|key| !case.contains_key(**key)) {
            return Err(format!("case {name} has no {key}"));
        }
        if !names.insert(name.to_owned()) {
            return Err(format!("two cases are named {name} (P2R-601)"));
        }
        if let Some(ty) = case.get("type").and_then(Value::as_str)
            && !TYPES.contains(&ty)
        {
            return Err(format!(
                "case {name}: type {ty} is not one of {TYPES:?} (P2R-602)"
            ));
        }
        if let Some(function) = case.get("function") {
            functions.insert(function.to_string());
        }
        if tier == "http" {
            exchange(name, case)?;
        }
        found.push(case.clone());
    }
    if tier == "unit" && functions.len() > 1 {
        return Err("the cases of a unit fixture call one function (P2R-602)".into());
    }
    Ok(found)
}

/// A JSON argument as a PHP literal; an integer and a float stay distinct (P2R-602).
fn literal(value: &Value) -> Result<String, String> {
    Ok(match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => integer.to_string(),
            // Debug keeps the `.0` of a whole float, so PHP reads a float.
            None => format!("{:?}", number.as_f64().ok_or("a number out of range")?),
        },
        Value::String(text) => format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'")),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(literal).collect::<Result<_, _>>()?;
            format!("[{}]", items.join(", "))
        }
        Value::Object(_) => return Err("a map argument is not supported yet (ADR 0010)".into()),
    })
}

/// What the driver's helper of `ty` prints for the expected value (P2R-603).
fn rendered(ty: &str, value: &Value) -> Result<String, String> {
    let wrong = || format!("returns {value} is not a {ty}");
    Ok(match ty {
        "int" => format!(
            "int {}\n",
            value
                .as_i64()
                .filter(|_| !value.is_f64())
                .ok_or_else(wrong)?
        ),
        "string" => {
            let text = value.as_str().ok_or_else(wrong)?;
            format!("string {} {text}\n", text.len())
        }
        "bool" => format!("bool {}\n", value.as_bool().ok_or_else(wrong)?),
        "?int" | "?string" if value.is_null() => "null\n".to_owned(),
        "?int" => rendered("int", value)?,
        "?string" => rendered("string", value)?,
        _ => {
            let element = &ty[5..ty.len() - 1];
            let items = value.as_array().ok_or_else(wrong)?;
            let mut out = format!("{ty} {}\n", items.len());
            for item in items {
                out.push_str(&rendered(element, item)?);
            }
            out
        }
    })
}

/// The name of the driver's helper for `ty`.
fn helper(ty: &str) -> String {
    match ty {
        "?int" => "print_nullable_int".to_owned(),
        "?string" => "print_nullable_string".to_owned(),
        "list<int>" => "print_int_list".to_owned(),
        "list<string>" => "print_string_list".to_owned(),
        _ => format!("print_{ty}"),
    }
}

/// The source of each typed print helper (P2R-603).
fn helper_source(ty: &str) -> String {
    match ty {
        "int" => {
            "function print_int(int $v): void\n{\n    echo 'int ', $v, \"\\n\";\n}\n".to_owned()
        }
        "string" => "function print_string(string $v): void\n{\n    echo 'string ', strlen($v), ' ', $v, \"\\n\";\n}\n".to_owned(),
        "bool" => "function print_bool(bool $v): void\n{\n    echo 'bool ', $v ? 'true' : 'false', \"\\n\";\n}\n".to_owned(),
        "?int" | "?string" => {
            let inner = &ty[1..];
            format!(
                // An early return, because php2rust narrows `?T` after it (P2R-106).
                "function print_nullable_{inner}(?{inner} $v): void\n{{\n    if ($v === null) {{\n        echo 'null', \"\\n\";\n        return;\n    }}\n    print_{inner}($v);\n}}\n"
            )
        }
        _ => {
            let inner = &ty[5..ty.len() - 1];
            format!(
                "/**\n * @param {ty} $v\n */\nfunction print_{inner}_list(array $v): void\n{{\n    echo '{ty} ', count($v), \"\\n\";\n    foreach ($v as $item) {{\n        print_{inner}($item);\n    }}\n}}\n"
            )
        }
    }
}

/// The types a type's helper needs, itself included.
fn needed(ty: &str) -> Vec<String> {
    match ty {
        "?int" | "?string" => vec![ty[1..].to_owned(), ty.to_owned()],
        "list<int>" | "list<string>" => vec![ty[5..ty.len() - 1].to_owned(), ty.to_owned()],
        _ => vec![ty.to_owned()],
    }
}

/// The PHP driver of a call fixture (P2R-603).
fn driver(fixture: &Fixture) -> Result<String, String> {
    let mut types: BTreeSet<String> = BTreeSet::new();
    let mut body = String::new();
    for case in &fixture.cases {
        let name = case["name"].as_str().unwrap_or_default();
        let ty = case["type"].as_str().unwrap_or_default();
        let function = case["function"]
            .as_str()
            .ok_or("function is not a string")?;
        let arguments = case["arguments"]
            .as_array()
            .ok_or("arguments is not a list")?;
        let arguments: Vec<String> = arguments.iter().map(literal).collect::<Result<_, _>>()?;
        types.extend(needed(ty));
        body.push_str(&format!(
            "    echo {}, \"\\n\";\n    {}(\\{}({}));\n",
            literal(&Value::String(format!("case {name}")))?,
            helper(ty),
            function.trim_start_matches('\\'),
            arguments.join(", ")
        ));
    }
    let helpers: Vec<String> = types.iter().map(|ty| helper_source(ty)).collect();
    Ok(format!(
        "<?php\n\ndeclare(strict_types=1);\n\nnamespace Php2rustFixture;\n\n{}\nfunction php2rust_fixture(): void\n{{\n{body}}}\n",
        helpers.join("\n")
    ))
}

/// Splits the driver's output into each case's part, by the `case <name>` lines.
fn parts(output: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in output.split_inclusive('\n') {
        if let Some(name) = line
            .strip_prefix("case ")
            .map(|rest| rest.trim_end_matches('\n'))
        {
            current = Some(name.to_owned());
            found.insert(name.to_owned(), String::new());
        } else {
            let key = current.clone().unwrap_or_default();
            found.entry(key).or_insert_with(String::new).push_str(line);
        }
    }
    found
}

/// A new, empty directory for one fixture's files.
fn scratch(fixture: &Fixture) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "php2rust-differential-{}/{}-{}",
        std::process::id(),
        fixture.tier,
        fixture.name
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// The PHP command of a fixture's subject: the flags, and for Laravel the bootstrap and
/// its migrations (P2R-606).
fn php_command(fixture: &Fixture, dir: &Path, extra: &[String]) -> Command {
    let mut command = Command::new(php());
    command.args(php_flags()).args(extra).current_dir(dir);
    if fixture.laravel {
        let boot = harness().join("laravel/boot.php");
        command
            .arg("-d")
            .arg(format!("auto_prepend_file={}", boot.display()));
        if let Some(migrations) = fixture.migrations() {
            command.env("PHP2RUST_MIGRATIONS", migrations);
        }
    }
    command
}

/// php2rust on `input`, with the subject's migrations, Laravel's `vendor/` and the
/// fixture's targets.
fn convert(fixture: &Fixture, input: &Path, output: &Path) -> Result<(), String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_php2rust"));
    command.arg(input).arg("-o").arg(output);
    if fixture.laravel {
        command.arg("--include").arg(vendor());
    }
    if let Some(migrations) = fixture.migrations() {
        command.arg("--migrations").arg(migrations);
    }
    for version in &fixture.php {
        command.args(["--php", version]);
    }
    let result = command.output().map_err(|err| err.to_string())?;
    if result.status.success() {
        Ok(())
    } else {
        Err(format!(
            "php2rust refuses the fixture (P2R-604):\n{}",
            text(&result.stderr)
        ))
    }
}

/// rustc with the crates that output names: `indexmap`, `regex` and `fancy-regex`
/// (P2R-243, P2R-263, P2R-551).
fn rustc(args: &[&str], dir: &Path) -> Result<(), String> {
    let mut all = vec!["--edition", "2024"];
    all.extend(args);
    all.extend(output_crates::crate_args().iter().map(String::as_str));
    let build = run("rustc", &all, dir);
    if build.status.success() {
        Ok(())
    } else {
        Err(format!(
            "rustc fails on the Rust (P2R-604):\n{}",
            text(&build.stderr)
        ))
    }
}

/// A run of either side of a call fixture, which must exit 0 with an empty stderr.
fn clean(side: &str, output: &Output) -> Result<String, String> {
    if output.status.success() && output.stderr.is_empty() {
        Ok(text(&output.stdout))
    } else {
        Err(format!(
            "the {side} run fails, exit {:?} (P2R-604):\n{}",
            output.status.code(),
            text(&output.stderr)
        ))
    }
}

/// The extra PHP flags that load Xdebug with code coverage, when the binary has it
/// (P2R-605).
fn xdebug() -> Vec<String> {
    let dir = text(&run(&php(), &["-r", "echo ini_get('extension_dir');"], &root()).stdout);
    let library = Path::new(&dir).join("xdebug.so");
    if !library.is_file() {
        return Vec::new();
    }
    vec![
        "-d".to_owned(),
        format!("zend_extension={}", library.display()),
        "-d".to_owned(),
        "xdebug.mode=coverage".to_owned(),
    ]
}

/// A `unit`, `feature` or `golden` fixture (P2R-602 to P2R-605).
fn calls(fixture: &Fixture, record: bool) -> Result<(), String> {
    let work = scratch(fixture);
    let tree = work.join("crate");
    fs::create_dir_all(&tree).map_err(|err| err.to_string())?;
    let mut sources: Vec<PathBuf> = if fixture.subject.is_file() {
        vec![fixture.subject.clone()]
    } else {
        fs::read_dir(&fixture.subject)
            .map_err(|err| err.to_string())?
            .map(|entry| entry.expect("readable subject").path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "php"))
            .collect()
    };
    sources.sort();
    let mut entry = String::from("<?php\n\ndeclare(strict_types=1);\n\n");
    let mut copies = Vec::new();
    for source in &sources {
        let target = tree.join(source.file_name().expect("a file"));
        fs::copy(source, &target).map_err(|err| err.to_string())?;
        entry.push_str(&format!(
            "require {};\n",
            literal(&Value::String(target.display().to_string()))?
        ));
        copies.push(target);
    }
    fs::write(tree.join("driver.php"), driver(fixture)?).map_err(|err| err.to_string())?;
    entry.push_str("require __DIR__ . '/crate/driver.php';\n");
    let extra = if record { xdebug() } else { Vec::new() };
    entry.push_str(&coverage_entry(record, &copies)?);
    fs::write(work.join("entry.php"), entry).map_err(|err| err.to_string())?;
    let output = php_command(fixture, &work, &extra)
        .arg("entry.php")
        .output()
        .map_err(|err| err.to_string())?;
    let php = if record {
        note(&text(&output.stderr));
        if !output.status.success() {
            return Err(format!(
                "the PHP run fails, exit {:?}",
                output.status.code()
            ));
        }
        text(&output.stdout)
    } else {
        clean("PHP", &output)?
    };
    let php: BTreeMap<String, String> = parts(&php)
        .into_iter()
        .map(|(case, part)| (case, fixture.mask(&part)))
        .collect();
    if record {
        return recorded(fixture, &php);
    }
    expected_by_php(fixture, &php)?;
    convert(fixture, &tree, &work.join("out"))?;
    let library = work.join("libfixture.rlib");
    rustc(
        &[
            "--crate-type",
            "lib",
            "--crate-name",
            "fixture",
            "-o",
            library.to_str().expect("UTF-8"),
            "out/lib.rs",
        ],
        &work,
    )?;
    let module = driver_module(&work.join("out"))?;
    fs::write(
        work.join("main.rs"),
        format!("fn main() {{\n    fixture::{module}::php2rust_fixture();\n}}\n"),
    )
    .map_err(|err| err.to_string())?;
    let extern_arg = format!("fixture={}", library.display());
    rustc(
        &["--extern", &extern_arg, "-o", "fixture", "main.rs"],
        &work,
    )?;
    let rust = clean(
        "Rust",
        &run(work.join("fixture").to_str().expect("UTF-8"), &[], &work),
    )?;
    let rust: BTreeMap<String, String> = parts(&rust)
        .into_iter()
        .map(|(case, part)| (case, fixture.mask(&part)))
        .collect();
    compare("Rust", &rust, "PHP", &php)
}

/// The PHP lines that run the fixture, with Xdebug's coverage around it in record mode.
fn coverage_entry(record: bool, subjects: &[PathBuf]) -> Result<String, String> {
    if !record {
        return Ok("\\Php2rustFixture\\php2rust_fixture();\n".to_owned());
    }
    let files: Vec<String> = subjects
        .iter()
        .map(|path| literal(&Value::String(path.display().to_string())))
        .collect::<Result<_, _>>()?;
    Ok(format!(
        "$covered = function_exists('xdebug_start_code_coverage');\n\
         if ($covered) {{\n    xdebug_start_code_coverage(XDEBUG_CC_UNUSED | XDEBUG_CC_DEAD_CODE);\n}} else {{\n    fwrite(STDERR, \"coverage: this PHP loads no Xdebug, so no line is checked\\n\");\n}}\n\
         \\Php2rustFixture\\php2rust_fixture();\n\
         if ($covered) {{\n    $subjects = array_map('realpath', [{}]);\n    foreach (xdebug_get_code_coverage() as $file => $lines) {{\n        if (in_array(realpath($file), $subjects, true)) {{\n            foreach ($lines as $line => $hit) {{\n                if ($hit === -1) {{\n                    fwrite(STDERR, \"coverage: no input reached {{$file}}:{{$line}}\\n\");\n                }}\n            }}\n        }}\n    }}\n}}\n",
        files.join(", ")
    ))
}

/// Record mode writes each golden case's file from the PHP output (P2R-605).
fn recorded(fixture: &Fixture, php: &BTreeMap<String, String>) -> Result<(), String> {
    for case in &fixture.cases {
        let name = case["name"].as_str().unwrap_or_default();
        let file = fixture.golden(name);
        fs::create_dir_all(file.parent().expect("a folder")).map_err(|err| err.to_string())?;
        fs::write(&file, php.get(name).cloned().unwrap_or_default())
            .map_err(|err| err.to_string())?;
        note(&format!("recorded {}\n", file.display()));
    }
    Ok(())
}

/// Checks the PHP output of every case against what the fixture expects, first (P2R-604).
fn expected_by_php(fixture: &Fixture, php: &BTreeMap<String, String>) -> Result<(), String> {
    let mut expected = BTreeMap::new();
    for case in &fixture.cases {
        let name = case["name"].as_str().unwrap_or_default().to_owned();
        let wanted = if fixture.tier == "golden" {
            let file = fixture.golden(&name);
            let recorded = fs::read_to_string(&file).map_err(|_| {
                format!(
                    "case {name}: no golden file {}; record it with PHP2RUST_RECORD=1 (P2R-605)",
                    file.display()
                )
            })?;
            fixture.mask(&recorded)
        } else {
            let stdout = case
                .get("stdout")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let ty = case["type"].as_str().unwrap_or_default();
            format!("{stdout}{}", rendered(ty, &case["returns"])?)
        };
        expected.insert(name, wanted);
    }
    compare("PHP", php, "the fixture", &expected)
}

/// Every case whose output differs between two sides, named.
fn compare(
    side: &str,
    got: &BTreeMap<String, String>,
    other: &str,
    wanted: &BTreeMap<String, String>,
) -> Result<(), String> {
    let differ: Vec<String> = wanted
        .iter()
        .filter(|(case, text)| got.get(*case) != Some(text))
        .map(|(case, text)| {
            format!(
                "case {case}: {side} gives\n{}-- {other} expects\n{text}",
                got.get(case).map_or("(nothing)\n", String::as_str)
            )
        })
        .collect();
    if differ.is_empty() {
        Ok(())
    } else {
        Err(differ.join("\n"))
    }
}

/// The module of the converted crate that holds `php2rust_fixture()`.
fn driver_module(out: &Path) -> Result<String, String> {
    for entry in fs::read_dir(out).map_err(|err| err.to_string())? {
        let path = entry.map_err(|err| err.to_string())?.path();
        let source = fs::read_to_string(&path).unwrap_or_default();
        if source.contains("pub fn php2rust_fixture()") {
            return Ok(path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_owned());
        }
    }
    Err("the converted crate holds no php2rust_fixture()".into())
}

/// What one e2e run gives: stdout, exit code, and each file it created or changed.
#[derive(PartialEq, Debug)]
struct Ran {
    stdout: String,
    exit: Option<i32>,
    written: BTreeMap<String, String>,
}

/// Runs `command` in a new directory that holds only the case's starting files (P2R-607).
fn ran(mut command: Command, case: &Map<String, Value>, dir: &Path) -> Result<Ran, String> {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let files = case
        .get("files")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (path, content) in &files {
        let target = dir.join(path);
        fs::create_dir_all(target.parent().expect("a folder")).map_err(|err| err.to_string())?;
        fs::write(&target, content.as_str().unwrap_or_default()).map_err(|err| err.to_string())?;
    }
    let arguments: Vec<String> = case
        .get("arguments")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut child = command
        .args(&arguments)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| err.to_string())?;
    let stdin = case
        .get("stdin")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if let Some(mut pipe) = child.stdin.take() {
        let _ = pipe.write_all(stdin.as_bytes());
    }
    let output = child.wait_with_output().map_err(|err| err.to_string())?;
    let mut written = BTreeMap::new();
    for entry in walk(dir)? {
        let relative = entry
            .strip_prefix(dir)
            .expect("below")
            .to_string_lossy()
            .replace('\\', "/");
        let content = text(&fs::read(&entry).map_err(|err| err.to_string())?);
        if files.get(&relative).and_then(Value::as_str) != Some(content.as_str()) {
            written.insert(relative, content);
        }
    }
    Ok(Ran {
        stdout: text(&output.stdout),
        exit: output.status.code(),
        written,
    })
}

fn walk(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).map_err(|err| err.to_string())? {
        let path = entry.map_err(|err| err.to_string())?.path();
        if path.is_dir() {
            found.extend(walk(&path)?);
        } else {
            found.push(path);
        }
    }
    Ok(found)
}

/// One request of an http case (P2R-610).
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// An answer as an http case compares it: the status code, the headers the case names,
/// by lower-case name and `None` for one that is not sent, and the body (P2R-610).
#[derive(PartialEq, Debug)]
struct Answer {
    status: u16,
    headers: BTreeMap<String, Option<String>>,
    body: String,
}

/// The request and the expected answer of an http case, checked as P2R-610 says.
fn exchange(name: &str, case: &Map<String, Value>) -> Result<(Request, Answer), String> {
    let object = |key: &str| {
        case.get(key)
            .and_then(Value::as_object)
            .ok_or(format!("case {name}: {key} is not an object (P2R-610)"))
    };
    let request = object("request")?;
    keys(
        request,
        &["method", "path", "headers", "body"],
        &format!("case {name}'s request"),
    )?;
    let response = object("response")?;
    keys(
        response,
        &["status", "headers", "body"],
        &format!("case {name}'s response"),
    )?;
    let string = |map: &Map<String, Value>, key: &str, what: &str| match map.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("case {name}: the {what}'s {key} is not a string")),
    };
    let method = string(request, "method", "request")?
        .ok_or(format!("case {name}: the request has no method"))?;
    let path = string(request, "path", "request")?
        .ok_or(format!("case {name}: the request has no path"))?;
    let body = string(request, "body", "request")?.unwrap_or_default();
    let headers = match request.get("headers") {
        None => Vec::new(),
        Some(headers) => headers
            .as_object()
            .ok_or(format!(
                "case {name}: the request's headers are not an object"
            ))?
            .iter()
            .map(|(key, value)| {
                value
                    .as_str()
                    .map(|value| (key.clone(), value.to_owned()))
                    .ok_or(format!(
                        "case {name}: the request header {key} is not a string"
                    ))
            })
            .collect::<Result<_, _>>()?,
    };
    let status = response
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|status| u16::try_from(status).ok())
        .ok_or(format!("case {name}: the response has no status code"))?;
    let mut named = BTreeMap::new();
    if let Some(headers) = response.get("headers") {
        let headers = headers.as_object().ok_or(format!(
            "case {name}: the response's headers are not an object"
        ))?;
        for (key, value) in headers {
            let value = match value {
                Value::Null => None,
                Value::String(value) => Some(value.clone()),
                _ => {
                    return Err(format!(
                        "case {name}: the response header {key} is neither a string nor null"
                    ));
                }
            };
            named.insert(key.to_ascii_lowercase(), value);
        }
    }
    let expected = string(response, "body", "response")?
        .ok_or(format!("case {name}: the response has no body"))?;
    Ok((
        Request {
            method,
            path,
            headers,
            body,
        },
        Answer {
            status,
            headers: named,
            body: expected,
        },
    ))
}

/// Sends `request` to the server on `port` on a new connection and reads its answer to
/// the end, keeping the headers in `named` (P2R-610), and each `Set-Cookie` value in
/// order (P2R-611).
fn send(
    port: u16,
    request: &Request,
    named: &BTreeMap<String, Option<String>>,
) -> Result<(Answer, Vec<String>), String> {
    let failed = |err: std::io::Error| format!("{} {}: {err}", request.method, request.path);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(failed)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .map_err(failed)?;
    let mut head = format!("{} {} HTTP/1.1\r\n", request.method, request.path);
    // A case may send its own `Host` (P2R-610).
    if !request
        .headers
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case("host"))
    {
        head.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    head.push_str("Connection: close\r\n");
    for (key, value) in &request.headers {
        head.push_str(&format!("{key}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", request.body.len()));
    stream.write_all(head.as_bytes()).map_err(failed)?;
    stream.write_all(request.body.as_bytes()).map_err(failed)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(failed)?;
    let raw = text(&raw);
    let (head, body) = raw.split_once("\r\n\r\n").ok_or(format!(
        "{} {}: an answer without headers",
        request.method, request.path
    ))?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or(format!(
            "{} {}: no status line",
            request.method, request.path
        ))?;
    let mut sent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            sent.entry(key.trim().to_ascii_lowercase())
                .or_default()
                .push(value.trim().to_owned());
        }
    }
    if sent.get("transfer-encoding").is_some_and(|values| {
        values
            .iter()
            .any(|value| value.eq_ignore_ascii_case("chunked"))
    }) {
        return Err(format!(
            "{} {}: a chunked answer, which the harness does not read",
            request.method, request.path
        ));
    }
    let headers = named
        .keys()
        .map(|key| (key.clone(), sent.get(key).map(|values| values.join(", "))))
        .collect();
    let cookies = sent.get("set-cookie").cloned().unwrap_or_default();
    Ok((
        Answer {
            status,
            headers,
            body: body.to_owned(),
        },
        cookies,
    ))
}

/// The cookie jar of one side of a site app's fixture: each cookie's name and value, in
/// the order first set (P2R-611).
#[derive(Default)]
struct Jar(Vec<(String, String)>);

impl Jar {
    /// Keeps the name and value of each `Set-Cookie` value.
    fn keep(&mut self, set_cookies: &[String]) {
        for line in set_cookies {
            let pair = line.split(';').next().unwrap_or_default();
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            match self.0.iter_mut().find(|(other, _)| other == name) {
                Some(cookie) => cookie.1 = value.to_owned(),
                None => self.0.push((name.to_owned(), value.to_owned())),
            }
        }
    }

    /// `request` with each `{cookie:<name>}` of its header values replaced by that cookie,
    /// percent-decoded, and with the jar as one `Cookie` header unless it names one.
    fn applied(&self, request: &Request) -> Request {
        let mut headers: Vec<(String, String)> = request
            .headers
            .iter()
            .map(|(key, value)| {
                let mut value = value.clone();
                for (name, cookie) in &self.0 {
                    value = value.replace(&format!("{{cookie:{name}}}"), &percent_decoded(cookie));
                }
                (key.clone(), value)
            })
            .collect();
        let named = headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("cookie"));
        if !named && !self.0.is_empty() {
            let pairs: Vec<String> = self
                .0
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            headers.push(("Cookie".to_owned(), pairs.join("; ")));
        }
        Request {
            method: request.method.clone(),
            path: request.path.clone(),
            headers,
            body: request.body.clone(),
        }
    }
}

/// `encoded` with each `%XX` as its byte, as a browser's `decodeURIComponent` reads a
/// cookie.
fn percent_decoded(encoded: &str) -> String {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    text(&out)
}

/// An `app` fixture's two sides: a new SQLite file and `artisan migrate` for each, then
/// `php -S`, and the converted app's server, on a free port with every case sent in order
/// to that one server (P2R-610).
fn http(fixture: &Fixture) -> Result<(), String> {
    let work = scratch(fixture);
    // A response cache, PHP's and the converted server's, starts empty in each run
    // (P2R-771).
    let _ = fs::remove_dir_all(fixture.subject.join("storage/framework/cache"));
    // The folders a deployed app has, where Blade writes its compiled views (P2R-611).
    for dir in [
        "storage/framework/views",
        "storage/framework/cache",
        "storage/framework/sessions",
        "storage/logs",
    ] {
        fs::create_dir_all(fixture.subject.join(dir)).map_err(|err| err.to_string())?;
    }
    // Every fixture of an app writes the app's one log file, so a fixture that compares the
    // log runs alone, and the others run side by side (P2R-910).
    static LOG: std::sync::RwLock<()> = std::sync::RwLock::new(());
    let (_alone, _beside) = if fixture.log.is_some() {
        (
            Some(
                LOG.write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            None,
        )
    } else {
        (
            None,
            Some(
                LOG.read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
        )
    };
    let log_file = fixture.subject.join("storage/logs/laravel.log");
    let _ = fs::remove_file(&log_file);
    let php_database = migrated(fixture, &work, "php")?;
    // The check service both sides post to (P2R-913).
    let service = Service::start()?;
    let check_url = format!("http://127.0.0.1:{}/check", service.port);
    // The SMTP sink both sides' mail reaches when the fixture's `env` picks `smtp` (P2R-921).
    let sink = Service::sink(fixture.tls.as_deref())?;
    let mut shared: Vec<(String, String)> = vec![
        ("CHECK_URL".to_owned(), check_url.clone()),
        ("MAIL_HOST".to_owned(), "127.0.0.1".to_owned()),
        ("MAIL_PORT".to_owned(), sink.port.to_string()),
    ];
    // Both sides trust the sink's CA through the variable PHP's OpenSSL reads, which `-n`
    // leaves in force by setting no `openssl.cafile`.
    if fixture.tls.is_some() && fixture.tls.as_deref() != Some("untrusted") {
        let ca = certificates()?.join("ca.pem");
        shared.push((
            "SSL_CERT_FILE".to_owned(),
            ca.to_string_lossy().into_owned(),
        ));
    }
    shared.extend(fixture.env.iter().cloned());
    let in_app = |args: &[&str]| {
        let mut command = Command::new(php());
        command
            .args(php_flags())
            .args(args)
            .current_dir(&fixture.subject)
            .env_remove("SSL_CERT_FILE")
            .envs(app_env(&php_database))
            .envs(shared.iter().map(|(key, value)| (key, value)));
        command
    };
    let port = free_port()?;
    let log = fs::File::create(work.join("server.log")).map_err(|err| err.to_string())?;
    let address = format!("127.0.0.1:{port}");
    let mut server = in_app(&["-S", &address, "-t", "public", "public/index.php"])
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|err| err.to_string())?;
    let answered = served(fixture, port, "PHP");
    let _ = server.kill();
    let _ = server.wait();
    answered?;
    logged(fixture, "PHP")?;
    let php_sent = service.take();
    serviced(fixture, "PHP", &php_sent)?;
    let php_mailed: Vec<String> = sink.take().iter().map(|line| fixture.mask(line)).collect();
    let _ = fs::remove_file(&log_file);
    // The Rust side: the converted app's server on its own migrated database.
    let crate_dir = work.join("crate");
    let _ = fs::remove_dir_all(&crate_dir);
    let mut command = Command::new(env!("CARGO_BIN_EXE_php2rust"));
    command.arg(&fixture.subject).arg("-o").arg(&crate_dir);
    for version in &fixture.php {
        command.args(["--php", version]);
    }
    let converted = command.output().map_err(|err| err.to_string())?;
    if !converted.status.success() {
        return Err(format!(
            "php2rust refuses the app (P2R-610):\n{}",
            text(&converted.stderr)
        ));
    }
    // Every app's crate is the package `app`, whose binary lands at one path of the shared
    // target directory: one build at a time, and each fixture runs its own copy, or two
    // fixtures in parallel serve each other's routes.
    static ONE_BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let binary = work.join("app-server");
    {
        let _held = ONE_BUILD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // One target directory per app: a crate that cargo finds fresh is not built again,
        // so its `debug/app` would still be the last app's binary in a shared directory.
        let app_name = fixture
            .subject
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Under CI's `CARGO_TARGET_DIR`, a volume that outlives the checkout's clean, the
        // app's dependencies stay built between runs (P2R-610).
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root().join("target"), PathBuf::from)
            .join("differential-apps")
            .join(app_name);
        // Without debug info, which no case reads, an app's build takes a third of the disk.
        let build = Command::new("cargo")
            .env("CARGO_PROFILE_DEV_DEBUG", "false")
            .args(["build", "--quiet", "--bin", "app", "--manifest-path"])
            .arg(crate_dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .output()
            .map_err(|err| err.to_string())?;
        if !build.status.success() {
            return Err(format!(
                "cargo cannot build the app's crate (P2R-610):\n{}",
                text(&build.stderr)
            ));
        }
        fs::copy(target.join("debug/app"), &binary).map_err(|err| err.to_string())?;
    }
    let rust_database = migrated(fixture, &work, "rust")?;
    let port = free_port()?;
    let log = fs::File::create(work.join("rust-server.log")).map_err(|err| err.to_string())?;
    let mut server = Command::new(&binary)
        .arg(format!("127.0.0.1:{port}"))
        // From the app's directory, as `php -S` runs (P2R-611).
        .current_dir(&fixture.subject)
        .env_remove("SSL_CERT_FILE")
        .envs(app_env(&rust_database))
        .envs(shared.iter().map(|(key, value)| (key, value)))
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|err| err.to_string())?;
    let answered = served(fixture, port, "Rust");
    let _ = server.kill();
    let _ = server.wait();
    answered?;
    logged(fixture, "Rust")?;
    let rust_sent = service.take();
    if rust_sent != php_sent {
        return Err(format!(
            "the Rust requests to the check service differ from PHP's (P2R-913)\n-- PHP\n{}\n-- Rust\n{}",
            php_sent.join("\n--\n"),
            rust_sent.join("\n--\n")
        ));
    }
    // The SMTP dialogue, with what changes by run masked (P2R-921).
    let rust_mailed: Vec<String> = sink.take().iter().map(|line| fixture.mask(line)).collect();
    if rust_mailed == php_mailed {
        Ok(())
    } else {
        Err(format!(
            "the Rust SMTP lines differ from PHP's (P2R-921)\n-- PHP\n{}\n-- Rust\n{}",
            php_mailed.concat(),
            rust_mailed.concat()
        ))
    }
}

/// Compares the records of the app's `Log` calls with the fixture's `log`, the time of each
/// masked; a record of an exception that Laravel reports, with its stack trace, is left
/// out, because the converted site writes none (P2R-910, P2R-60).
fn logged(fixture: &Fixture, side: &str) -> Result<(), String> {
    let Some(expected) = &fixture.log else {
        return Ok(());
    };
    let text =
        fs::read_to_string(fixture.subject.join("storage/logs/laravel.log")).unwrap_or_default();
    let stamp = Regex::new(r"^\[\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\] ").expect("a valid pattern");
    // The check service's port changes by run, and libcurl's times by machine (P2R-913).
    let port = Regex::new(r"127\.0\.0\.1:\d+").expect("a valid pattern");
    let took = Regex::new(r"after \d+ (milliseconds|ms)").expect("a valid pattern");
    let text = port.replace_all(&text, "127.0.0.1:<port>");
    let text = took.replace_all(&text, "after <n> $1");
    // The fixture's masks hide what changes by run in a record too, such as a mail's
    // `Date` and `Message-ID` (P2R-918).
    let text = fixture.mask(&text);
    let mut records: Vec<String> = Vec::new();
    for line in text.split_inclusive('\n') {
        if stamp.is_match(line) {
            records.push(stamp.replace(line, "[<time>] ").into_owned());
        } else if let Some(last) = records.last_mut() {
            last.push_str(line);
        }
    }
    let kept: String = records
        .into_iter()
        .filter(|record| !record.contains("{\"exception\":\"[object] ("))
        .collect();
    if kept == *expected {
        Ok(())
    } else {
        Err(format!(
            "the {side} log differs (P2R-910)\n-- expected\n{expected}\n-- actual\n{kept}"
        ))
    }
}

/// The environment of an app's server on `database` (P2R-610), with the key that a site
/// app's cookies need (P2R-611).
fn app_env(database: &Path) -> [(&'static str, String); 5] {
    [
        ("DB_CONNECTION", "sqlite".to_owned()),
        ("DB_DATABASE", database.display().to_string()),
        ("APP_ENV", "testing".to_owned()),
        ("APP_DEBUG", "false".to_owned()),
        (
            "APP_KEY",
            "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=".to_owned(),
        ),
    ]
}

/// A new SQLite file `<side>.sqlite` in `work` that `artisan migrate --force` made in the
/// app's directory (P2R-610).
fn migrated(fixture: &Fixture, work: &Path, side: &str) -> Result<PathBuf, String> {
    let database = work.join(format!("{side}.sqlite"));
    fs::write(&database, "").map_err(|err| err.to_string())?;
    let migrate = Command::new(php())
        .args(php_flags())
        .args(["artisan", "migrate", "--force"])
        .current_dir(&fixture.subject)
        .envs(app_env(&database))
        .output()
        .map_err(|err| err.to_string())?;
    if !migrate.status.success() {
        return Err(format!(
            "artisan migrate fails (P2R-610):\n{}{}",
            text(&migrate.stdout),
            text(&migrate.stderr)
        ));
    }
    if let Some(seed) = &fixture.seed {
        let seeded = Command::new(php())
            .args(php_flags())
            .args(["artisan", "db:seed", "--force", "--class", seed])
            .current_dir(&fixture.subject)
            .envs(app_env(&database))
            .output()
            .map_err(|err| err.to_string())?;
        if !seeded.status.success() {
            return Err(format!(
                "artisan db:seed fails (P2R-611):\n{}{}",
                text(&seeded.stdout),
                text(&seeded.stderr)
            ));
        }
    }
    Ok(database)
}

/// A stub of the check service that the site demo posts to (P2R-913): each connection on
/// its own thread, which records the request and answers by its path and its posted
/// `response`.
struct Service {
    port: u16,
    requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Service {
    fn start() -> Result<Service, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
        let port = listener.local_addr().map_err(|err| err.to_string())?.port();
        listener
            .set_nonblocking(true)
            .map_err(|err| err.to_string())?;
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (kept, stopped) = (requests.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let kept = kept.clone();
                        std::thread::spawn(move || service_answer(stream, &kept));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Service {
            port,
            requests,
            stop,
        })
    }

    /// The requests recorded since the last call, in order of arrival.
    fn take(&self) -> Vec<String> {
        std::mem::take(
            &mut *self
                .requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Records one request as `<method> <target>`, its headers but `Host` (whose port changes
/// by run) in name order with lower-case names, and its body; then answers it.
fn service_answer(mut stream: TcpStream, requests: &std::sync::Mutex<Vec<String>>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let head_end = loop {
        if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => bytes.extend_from_slice(&buffer[..read]),
        }
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default().to_owned();
    let mut headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .filter(|(name, _)| name != "host")
        .collect();
    headers.sort();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = bytes[head_end + 4..].to_vec();
    while body.len() < length {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => body.extend_from_slice(&buffer[..read]),
        }
    }
    let body = String::from_utf8_lossy(&body).into_owned();
    let mut parts = request_line.split(' ');
    let (method, target) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let lines: Vec<String> = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    requests
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(format!("{method} {target}\n{}\n\n{body}", lines.join("\n")));
    let token = body
        .split('&')
        .find_map(|pair| pair.strip_prefix("response="))
        .unwrap_or_default();
    let success = r#"{"success":true}"#;
    let (status, location, text) = match (target, token) {
        ("/final", _) => ("200 OK", None, success),
        ("/loop", _) | (_, "loop") => ("302 Found", Some("/loop"), ""),
        (_, "person") => ("200 OK", None, success),
        (_, "text") => ("200 OK", None, r#"{"success":"true"}"#),
        (_, "down") => ("503 Service Unavailable", None, success),
        (_, "moved") => ("307 Temporary Redirect", Some("/final"), ""),
        (_, "found") => ("302 Found", Some("final"), ""),
        // Closed without an answer.
        (_, "empty") => return,
        // Longer than the demo's `timeout(2)`.
        (_, "slow") => {
            std::thread::sleep(Duration::from_secs(3));
            ("200 OK", None, success)
        }
        _ => ("200 OK", None, r#"{"success":false}"#),
    };
    let location = location.map_or(String::new(), |to| format!("Location: {to}\r\n"));
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{location}Connection: close\r\n\r\n{text}",
            text.len()
        )
        .as_bytes(),
    );
}

/// An SMTP sink that the site demo's mail reaches over SMTP (P2R-921): it offers `AUTH
/// PLAIN LOGIN`, and `STARTTLS` or implicit TLS when the fixture's `tls` asks, takes only
/// `user` with `secret`, refuses the recipient `reject@example.test`, and records every
/// line a client sends, inside TLS too.
struct Sink {
    port: u16,
    lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// The TLS a sink offers: its server settings, and whether TLS starts at connect.
#[derive(Clone)]
struct SinkTls {
    config: std::sync::Arc<rustls::ServerConfig>,
    implicit: bool,
}

/// A CA and two server certificates, `good` for `127.0.0.1` and `localhost` and `other`
/// for `other.test`, made once per run with `openssl`, so no key is committed (P2R-921).
fn certificates() -> Result<&'static PathBuf, String> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| {
        // A new directory of this run alone: `create_dir` refuses one that another user
        // made first under the same name.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.subsec_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("php2rust-tls-{}-{nanos}", std::process::id()));
        fs::create_dir(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        let openssl = |args: &[&str]| -> Result<(), String> {
            let out = Command::new("openssl")
                .args(args)
                .current_dir(&dir)
                .output()
                .map_err(|err| format!("openssl: {err}"))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!("openssl {}: {}", args.join(" "), text(&out.stderr)))
            }
        };
        let curve = [
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
        ];
        let mut ca = vec!["req", "-x509"];
        ca.extend(curve);
        ca.extend(["-keyout", "ca.key", "-out", "ca.pem", "-days", "2"]);
        ca.extend(["-subj", "/CN=php2rust sink CA"]);
        openssl(&ca)?;
        for (name, names) in [
            ("good", "IP:127.0.0.1,DNS:localhost"),
            ("other", "DNS:other.test"),
        ] {
            let ext = format!("subjectAltName={names}\nbasicConstraints=CA:FALSE\n");
            fs::write(dir.join(format!("{name}.ext")), ext).map_err(|err| err.to_string())?;
            let (key, csr, pem) = (
                format!("{name}.key"),
                format!("{name}.csr"),
                format!("{name}.pem"),
            );
            let subject = format!("/CN={name}");
            let mut request = vec!["req"];
            request.extend(curve);
            request.extend(["-keyout", &key, "-out", &csr, "-subj", &subject]);
            openssl(&request)?;
            let extfile = format!("{name}.ext");
            openssl(&[
                "x509",
                "-req",
                "-in",
                &csr,
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-out",
                &pem,
                "-days",
                "2",
                "-extfile",
                &extfile,
            ])?;
        }
        Ok(dir)
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// The sink's TLS for a fixture's `tls` case.
fn sink_tls(case: &str) -> Result<SinkTls, String> {
    use rustls::pki_types::pem::PemObject;
    let dir = certificates()?;
    let name = if case == "other-host" {
        "other"
    } else {
        "good"
    };
    let chain = rustls::pki_types::CertificateDer::pem_file_iter(dir.join(format!("{name}.pem")))
        .map_err(|err| err.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| err.to_string())?;
    let key = rustls::pki_types::PrivateKeyDer::from_pem_file(dir.join(format!("{name}.key")))
        .map_err(|err| err.to_string())?;
    let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|err| err.to_string())?
    .with_no_client_auth()
    .with_single_cert(chain, key)
    .map_err(|err| err.to_string())?;
    Ok(SinkTls {
        config: std::sync::Arc::new(config),
        implicit: case == "implicit",
    })
}

impl Service {
    /// The SMTP sink beside the check service, with the TLS of the fixture's `tls` case.
    fn sink(tls: Option<&str>) -> Result<Sink, String> {
        Sink::start(tls.map(sink_tls).transpose()?)
    }
}

impl Sink {
    fn start(tls: Option<SinkTls>) -> Result<Sink, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
        let port = listener.local_addr().map_err(|err| err.to_string())?.port();
        listener
            .set_nonblocking(true)
            .map_err(|err| err.to_string())?;
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (kept, stopped) = (lines.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (kept, tls) = (kept.clone(), tls.clone());
                        std::thread::spawn(move || sink_session(stream, &kept, tls.as_ref()));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Sink { port, lines, stop })
    }

    /// The lines recorded since the last call.
    fn take(&self) -> Vec<String> {
        std::mem::take(
            &mut *self
                .lines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A sink connection, plain or inside TLS.
trait Duplex: Read + Write + Send {}
impl<T: Read + Write + Send> Duplex for T {}

type SinkLink = std::io::BufReader<Box<dyn Duplex>>;

/// `stream` inside the sink's TLS; the handshake runs at the first read.
fn secured(stream: &TcpStream, tls: &SinkTls) -> Option<SinkLink> {
    let connection = rustls::ServerConnection::new(tls.config.clone()).ok()?;
    let stream = stream.try_clone().ok()?;
    let link: Box<dyn Duplex> = Box::new(rustls::StreamOwned::new(connection, stream));
    Some(std::io::BufReader::new(link))
}

/// One SMTP session of the sink.
fn sink_session(stream: TcpStream, lines: &std::sync::Mutex<Vec<String>>, tls: Option<&SinkTls>) {
    use std::io::BufRead;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut secure = tls.is_some_and(|tls| tls.implicit);
    let mut reader: SinkLink = match tls {
        Some(tls) if secure => match secured(&stream, tls) {
            Some(link) => link,
            None => return,
        },
        _ => match stream.try_clone() {
            Ok(plain) => std::io::BufReader::new(Box::new(plain) as Box<dyn Duplex>),
            Err(_) => return,
        },
    };
    let say = |reader: &mut SinkLink, text: &str| {
        let link = reader.get_mut();
        let _ = link.write_all(format!("{text}\r\n").as_bytes());
        let _ = link.flush();
    };
    let record = |line: &str| {
        lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line.to_owned());
    };
    say(&mut reader, "220 sink.test ESMTP");
    // `login` holds the answers to `AUTH LOGIN`'s challenges while it runs.
    let (mut data, mut login): (bool, Option<Vec<String>>) = (false, None);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        record(&line);
        if data {
            if line == ".\r\n" {
                data = false;
                say(&mut reader, "250 2.0.0 Ok: queued as ABC123");
            }
            continue;
        }
        let command = line.trim_end();
        if command == "AUTH LOGIN" {
            login = Some(Vec::new());
            say(&mut reader, "334 VXNlcm5hbWU6");
            continue;
        }
        if let Some(answers) = login.as_mut() {
            answers.push(command.to_owned());
            if answers.len() == 1 {
                say(&mut reader, "334 UGFzc3dvcmQ6");
            } else {
                // `user` and `secret` in Base64.
                let fine = answers.as_slice() == ["dXNlcg==", "c2VjcmV0"];
                login = None;
                let reply = if fine {
                    "235 2.7.0 Authentication successful"
                } else {
                    "535 5.7.8 Authentication failed"
                };
                say(&mut reader, reply);
            }
            continue;
        }
        let verb = command.get(..4).unwrap_or(command).to_ascii_uppercase();
        let reply = match verb.as_str() {
            "EHLO" => {
                say(&mut reader, "250-sink.test");
                if tls.is_some() && !secure {
                    say(&mut reader, "250-STARTTLS");
                }
                say(&mut reader, "250-AUTH PLAIN LOGIN");
                "250 8BITMIME"
            }
            "STAR" if command.eq_ignore_ascii_case("STARTTLS") && !secure => {
                let Some(tls) = tls else {
                    say(&mut reader, "502 5.5.2 Error");
                    continue;
                };
                say(&mut reader, "220 2.0.0 Ready to start TLS");
                match secured(&stream, tls) {
                    Some(link) => reader = link,
                    None => return,
                }
                secure = true;
                continue;
            }
            "AUTH" if command == "AUTH PLAIN dXNlcgB1c2VyAHNlY3JldA==" => {
                "235 2.7.0 Authentication successful"
            }
            "AUTH" => "535 5.7.8 Authentication failed",
            "RCPT" if command.contains("<reject@example.test>") => "550 5.1.1 No such user",
            "MAIL" | "RCPT" | "RSET" | "NOOP" => "250 2.1.0 Ok",
            "DATA" => {
                data = true;
                "354 End data with <CR><LF>.<CR><LF>"
            }
            "QUIT" => {
                say(&mut reader, "221 2.0.0 Bye");
                return;
            }
            _ => "502 5.5.2 Error",
        };
        say(&mut reader, reply);
    }
}

/// Compares the requests one side sent to the check service with the fixture's `service`
/// (P2R-913).
fn serviced(fixture: &Fixture, side: &str, sent: &[String]) -> Result<(), String> {
    match &fixture.service {
        Some(expected) if expected.as_slice() != sent => Err(format!(
            "the {side} requests to the check service differ (P2R-913)\n-- expected\n{}\n-- actual\n{}",
            expected.join("\n--\n"),
            sent.join("\n--\n")
        )),
        _ => Ok(()),
    }
}

/// A port of `127.0.0.1` that is free when it is bound here; the server takes it a moment
/// later.
fn free_port() -> Result<u16, String> {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|err| err.to_string())
}

/// The cases of an `app` fixture, sent in order to the `side` server on `port` and compared
/// with the fixture (P2R-610).
fn served(fixture: &Fixture, port: u16, side: &str) -> Result<(), String> {
    let listening = (0..100).any(|_| {
        let up = TcpStream::connect(("127.0.0.1", port)).is_ok();
        if !up {
            std::thread::sleep(Duration::from_millis(100));
        }
        up
    });
    if !listening {
        return Err(format!(
            "the {side} server did not listen within 10 s (P2R-610)"
        ));
    }
    let mut errors = Vec::new();
    let mut jar = Jar::default();
    for case in &fixture.cases {
        let name = case["name"].as_str().unwrap_or_default();
        let (request, expected) = exchange(name, case)?;
        let (answer, set_cookies) = send(port, &jar.applied(&request), &expected.headers)?;
        jar.keep(&set_cookies);
        // The masks hide what is random on both sides, such as cookies (P2R-611).
        let answer = Answer {
            status: answer.status,
            headers: answer
                .headers
                .into_iter()
                .map(|(key, value)| (key, value.map(|value| fixture.mask(&value))))
                .collect(),
            body: fixture.mask(&answer.body),
        };
        if answer != expected {
            errors.push(format!(
                "case {name}: {side} gives {answer:?}\n-- the fixture expects {expected:?}"
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// An `e2e` fixture (P2R-607), or an `app` fixture's http cases (P2R-610).
fn e2e(fixture: &Fixture) -> Result<(), String> {
    if fixture.app {
        return http(fixture);
    }
    let work = scratch(fixture);
    let program = if fixture.subject.is_file() {
        fixture.subject.clone()
    } else {
        fixture.subject.join("program.php")
    };
    let mut errors = Vec::new();
    let mut php_runs = Vec::new();
    for case in &fixture.cases {
        let name = case["name"].as_str().unwrap_or_default();
        let mut command = php_command(fixture, &work, &[]);
        command.arg(&program);
        let php = ran(command, case, &work.join(format!("php-{name}")))?;
        let expected = Ran {
            stdout: case["stdout"].as_str().unwrap_or_default().to_owned(),
            exit: case["exit"]
                .as_i64()
                .and_then(|code| i32::try_from(code).ok()),
            written: case
                .get("written")
                .and_then(Value::as_object)
                .map(|files| {
                    files
                        .iter()
                        .map(|(path, content)| {
                            (
                                path.clone(),
                                content.as_str().unwrap_or_default().to_owned(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };
        if php != expected {
            errors.push(format!(
                "case {name}: PHP gives {php:?}\n-- the fixture expects {expected:?}"
            ));
        }
        php_runs.push((name.to_owned(), php));
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    let rust_source = work.join("program.rs");
    convert(fixture, &program, &rust_source)?;
    rustc(&["-o", "program", "program.rs"], &work)?;
    for (case, (name, php)) in fixture.cases.iter().zip(&php_runs) {
        let command = Command::new(work.join("program"));
        let rust = ran(command, case, &work.join(format!("rust-{name}")))?;
        if &rust != php {
            errors.push(format!(
                "case {name}: Rust gives {rust:?}\n-- PHP gives {php:?}"
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// Why a fixture does not run under this PHP binary, if it does not (P2R-604, P2R-606).
fn skipped(fixture: &Fixture) -> Option<String> {
    if !fixture.php.is_empty() && !fixture.php.iter().any(|version| version == php_version()) {
        return Some(format!("PHP {} is not in its php list", php_version()));
    }
    if fixture.laravel && !vendor().join("autoload.php").is_file() {
        return Some("Laravel".to_owned());
    }
    if fixture.app && !fixture.subject.join("vendor/autoload.php").is_file() {
        return Some("app".to_owned());
    }
    None
}

fn check(tier: &str, path: &Path, record: bool) -> Result<(), String> {
    let fixture = load(tier, path)?;
    if skipped(&fixture).is_some() {
        return Ok(());
    }
    if tier == "e2e" {
        e2e(&fixture)
    } else {
        calls(&fixture, record && tier == "golden")
    }
}

/// Runs every fixture of `tier` that `PHP2RUST_FIXTURE` keeps; every one runs when one
/// fails (P2R-600).
fn check_tier(tier: &str) {
    let version = php_version();
    assert!(
        VERSIONS.contains(&version),
        "the harness needs PHP 8.4, 8.5 or 8.6 as {} (PHP2RUST_PHP), found: {version}",
        php()
    );
    let record = std::env::var_os("PHP2RUST_RECORD").is_some();
    assert!(
        !(record && std::env::var_os("CI").is_some()),
        "PHP2RUST_RECORD refuses to record in CI (P2R-605)"
    );
    let only = std::env::var("PHP2RUST_FIXTURE").unwrap_or_default();
    let mut paths: Vec<PathBuf> = fs::read_dir(harness().join(tier))
        .map(|entries| {
            entries
                .map(|entry| entry.expect("readable fixture").path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    let name = |path: &Path| {
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned()
    };
    paths.retain(|path| name(path).contains(&only));
    let loaded: Vec<Fixture> = paths
        .iter()
        .filter_map(|path| load(tier, path).ok())
        .collect();
    let laravel = loaded
        .iter()
        .filter(|fixture| skipped(fixture).as_deref() == Some("Laravel"))
        .count();
    let apps: BTreeSet<String> = loaded
        .iter()
        .filter(|fixture| skipped(fixture).as_deref() == Some("app"))
        .map(|fixture| fixture.subject.display().to_string())
        .collect();
    // Each fixture spends most of its time in PHP, php2rust and rustc processes that share
    // nothing but their own scratch directory, so a few run at once.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let mut results: Vec<(usize, String)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut found = Vec::new();
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(path) = paths.get(at) else {
                            return found;
                        };
                        if let Err(why) = check(tier, path, record) {
                            found.push((at, format!("{tier}/{}: {why}", name(path))));
                        }
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("a fixture thread"))
            .collect()
    });
    results.sort();
    let failures: Vec<String> = results.into_iter().map(|(_, why)| why).collect();
    if laravel > 0 {
        note(&format!(
            "skipped {laravel} Laravel fixture(s) of {tier}: run composer install in tests/differential/laravel (P2R-606)\n"
        ));
    }
    for app in &apps {
        note(&format!(
            "skipped the app fixture(s) of {app}: run composer install in that directory (P2R-610)\n"
        ));
    }
    assert!(
        failures.is_empty(),
        "{} fixture(s) failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn unit() {
    check_tier("unit");
}

#[test]
fn feature() {
    check_tier("feature");
}

#[test]
fn golden() {
    check_tier("golden");
}

#[test]
fn e2e_tier() {
    check_tier("e2e");
}

/// A fixture file in a new directory, for the harness's own tests (P2R-609).
fn written(tier: &str, name: &str, json: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "php2rust-harness-test-{}/{tier}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("scratch directory");
    let path = dir.join(format!("{name}.json"));
    fs::write(&path, json).expect("fixture file");
    path
}

/// P2R-609: each tier fails a fixture whose expectation is wrong, and passes it once the
/// expectation is right, on subjects without Laravel so it runs in CI.
#[test]
fn the_harness_fails_a_wrong_expectation() {
    let twice = |returns: &str| {
        format!(
            r#"{{"subject": "words", "cases": [{{"name": "two", "function": "Words\\twice", "arguments": [2], "type": "int", "returns": {returns}}}]}}"#
        )
    };
    let unit =
        |returns: &str, name: &str| check("unit", &written("unit", name, &twice(returns)), false);
    let wrong = unit("5", "p2r-183-wrong-twice").expect_err("a wrong return fails");
    assert!(wrong.contains("case two: PHP gives"), "{wrong}");
    unit("4", "p2r-183-right-twice").expect("a right return passes");

    let shout = |stdout: &str| {
        format!(
            r#"{{"subject": "words", "cases": [{{"name": "a", "function": "Words\\shout", "arguments": ["a"], "type": "string", "returns": "A!", "stdout": "{stdout}"}}]}}"#
        )
    };
    let wrong = check(
        "feature",
        &written("feature", "p2r-183-wrong-shout", &shout("wrong\\n")),
        false,
    )
    .expect_err("a wrong stdout fails");
    assert!(wrong.contains("case a: PHP gives"), "{wrong}");
    check(
        "feature",
        &written("feature", "p2r-183-right-shout", &shout("shouting a\\n")),
        false,
    )
    .expect("a right stdout passes");

    let golden = written(
        "golden",
        "p2r-183-golden-twice",
        r#"{"subject": "words", "cases": [{"name": "three", "function": "Words\\twice", "arguments": [3], "type": "int"}]}"#,
    );
    let file = golden.with_extension("").join("three.txt");
    fs::create_dir_all(file.parent().expect("a folder")).expect("golden folder");
    fs::write(&file, "int 7\n").expect("golden file");
    let wrong = check("golden", &golden, false).expect_err("a wrong golden file fails");
    assert!(wrong.contains("case three: PHP gives"), "{wrong}");
    fs::write(&file, "int 6\n").expect("golden file");
    check("golden", &golden, false).expect("a right golden file passes");

    let hello = |stdout: &str| {
        format!(
            r#"{{"subject": "hello", "cases": [{{"name": "run", "stdout": "{stdout}", "exit": 0}}]}}"#
        )
    };
    let wrong = check(
        "e2e",
        &written("e2e", "p2r-72-wrong-hello", &hello("bye\\n")),
        false,
    )
    .expect_err("a wrong e2e stdout fails");
    assert!(wrong.contains("case run: PHP gives"), "{wrong}");
    check(
        "e2e",
        &written("e2e", "p2r-72-right-hello", &hello("hello\\n")),
        false,
    )
    .expect("a right e2e stdout passes");
}

/// P2R-609, P2R-610: an http case with a wrong status, header or body fails and names the
/// case, and the right one passes, when the demo app's packages are installed.
#[test]
fn the_harness_fails_a_wrong_http_answer() {
    if !harness().join("apps/demo/vendor/autoload.php").is_file() {
        note(
            "skipped the http self-test: run composer install in tests/differential/apps/demo (P2R-610)\n",
        );
        return;
    }
    let fixture = |name: &str, response: &str| {
        let json = format!(
            r#"{{"app": "demo", "cases": [{{"name": "list", "request": {{"method": "GET", "path": "/api/projects"}}, "response": {response}}}]}}"#
        );
        check("e2e", &written("e2e", name, &json), false)
    };
    for (name, response) in [
        (
            "p2r-610-wrong-status",
            r#"{"status": 201, "body": "{\"data\":[]}"}"#,
        ),
        (
            "p2r-610-wrong-header",
            r#"{"status": 200, "headers": {"X-Demo-App": null}, "body": "{\"data\":[]}"}"#,
        ),
        (
            "p2r-610-wrong-body",
            r#"{"status": 200, "body": "{\"data\":{}}"}"#,
        ),
    ] {
        let why = fixture(name, response).expect_err("a wrong answer fails");
        assert!(why.contains("case list: PHP gives"), "{name}: {why}");
    }
    fixture(
        "p2r-610-right-answer",
        r#"{"status": 200, "headers": {"x-demo-app": "demo"}, "body": "{\"data\":[]}"}"#,
    )
    .expect("the right answer passes");
}

/// P2R-602, P2R-603: a float stays a float, and `list<int>` and `?string` print through
/// their helpers, on PHP and on the Rust.
#[test]
fn the_harness_prints_each_type_on_both_sides() {
    let fixture = written(
        "feature",
        "p2r-183-each-type",
        r#"{"subject": "words", "cases": [
            {"name": "float", "function": "Words\\bigger", "arguments": [2.5], "type": "bool", "returns": true},
            {"name": "whole-float", "function": "Words\\bigger", "arguments": [1.0], "type": "bool", "returns": false},
            {"name": "list", "function": "Words\\upTo", "arguments": [2], "type": "list<int>", "returns": [1, 2]},
            {"name": "empty", "function": "Words\\upTo", "arguments": [0], "type": "list<int>", "returns": []},
            {"name": "named", "function": "Words\\nameOrNull", "arguments": ["Ann"], "type": "?string", "returns": "Ann"},
            {"name": "unnamed", "function": "Words\\nameOrNull", "arguments": [""], "type": "?string", "returns": null}
        ]}"#,
    );
    check("feature", &fixture, false).expect("every type passes on both sides");
    let float_result = written(
        "unit",
        "p2r-183-float-result",
        r#"{"subject": "words", "cases": [{"name": "f", "function": "Words\\bigger", "arguments": [3.0], "type": "float", "returns": 1.5}]}"#,
    );
    let why = check("unit", &float_result, false).expect_err("a float result is no type");
    assert!(why.contains("type float is not one of"), "{why}");
}

/// P2R-605: a mask applies to both sides and the file, and a golden case without a file
/// fails.
#[test]
fn the_harness_masks_and_needs_golden_files() {
    let json = r#"{"subject": "words", "masks": [{"pattern": "[0-9]+", "with": "N"}], "cases": [{"name": "nine", "function": "Words\\twice", "arguments": [9], "type": "int"}]}"#;
    let golden = written("golden", "p2r-183-masked", json);
    let file = golden.with_extension("").join("nine.txt");
    let _ = fs::remove_file(&file);
    let why = check("golden", &golden, false).expect_err("a missing golden file fails");
    assert!(why.contains("no golden file"), "{why}");
    fs::create_dir_all(file.parent().expect("a folder")).expect("golden folder");
    fs::write(&file, "int 5\n").expect("golden file");
    check("golden", &golden, false).expect("int 18 and int 5 both mask to int N");
}

/// P2R-604: when the Rust differs from PHP, the message says so, not that the fixture is
/// wrong.
#[test]
fn a_rust_difference_names_rust() {
    let php = BTreeMap::from([("a".to_owned(), "int 1\n".to_owned())]);
    let rust = BTreeMap::from([("a".to_owned(), "int 2\n".to_owned())]);
    let why = compare("Rust", &rust, "PHP", &php).expect_err("a difference fails");
    assert!(
        why.starts_with("case a: Rust gives\nint 2\n-- PHP expects\nint 1\n"),
        "{why}"
    );
}

/// P2R-609: an unknown key and a name without a requirement ID fail the fixture.
#[test]
fn the_harness_refuses_a_malformed_fixture() {
    let unknown = written(
        "unit",
        "p2r-183-unknown-key",
        r#"{"subject": "words", "cases": [{"name": "two", "function": "Words\\twice", "arguments": [2], "type": "int", "returns": 4, "retruns": 4}]}"#,
    );
    let why = check("unit", &unknown, false).expect_err("an unknown key fails");
    assert!(why.contains("unknown key \"retruns\""), "{why}");
    let unnamed = written(
        "unit",
        "twice-without-id",
        r#"{"subject": "words", "cases": [{"name": "two", "function": "Words\\twice", "arguments": [2], "type": "int", "returns": 4}]}"#,
    );
    let why = check("unit", &unnamed, false).expect_err("a name without an ID fails");
    assert!(why.contains("no requirement ID"), "{why}");
}
