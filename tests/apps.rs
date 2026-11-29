//! A Laravel app as one input (P2R-700 to P2R-703): the tool reads `bootstrap/app.php`,
//! the config files and `public/index.php` in their closed forms, converts `app/` and the
//! route file, and stops on anything else. The apps here are written by hand in a temporary
//! directory and hold no `vendor/`, apart from the last test, which reads the demo app.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BOOTSTRAP: &str = "<?php

declare(strict_types=1);

use App\\Http\\Middleware\\AddAppHeader;
use Illuminate\\Foundation\\Application;
use Illuminate\\Foundation\\Configuration\\Exceptions;
use Illuminate\\Foundation\\Configuration\\Middleware;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(
        api: __DIR__ . '/../routes/api.php',
    )
    ->withMiddleware(function (Middleware $middleware): void {
        $middleware->api(append: [AddAppHeader::class]);
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->shouldRenderJsonWhen(static fn (): bool => true);
    })
    ->create();
";

const CONFIG: &str = "<?php

declare(strict_types=1);

// A comment, which the reader skips.
return [
    'name' => env('DEMO_NAME', 'demo'),
    'size' => 3,
    'open' => true,
    'note' => null,
    'plain' => 'text',
    'bare' => env('DEMO_BARE'),
];
";

const INDEX: &str = "<?php

declare(strict_types=1);

use Illuminate\\Foundation\\Application;
use Illuminate\\Http\\Request;

define('LARAVEL_START', microtime(true));

require __DIR__ . '/../vendor/autoload.php';

/** @var Application $app */
$app = require_once __DIR__ . '/../bootstrap/app.php';

$app->handleRequest(Request::capture());
";

const ROUTES: &str = "<?php

declare(strict_types=1);

use App\\Http\\Controllers\\ProjectController;
use App\\Http\\Controllers\\TaskController;
use Illuminate\\Support\\Facades\\Route;

Route::get('/projects', [ProjectController::class, 'index']);
Route::post('/projects', [ProjectController::class, 'store']);
Route::get('/projects/{project}', [ProjectController::class, 'show']);
Route::post('/projects/{project}/tasks', [TaskController::class, 'store']);
Route::patch('/tasks/{task}', [TaskController::class, 'update'],);
";

const SUMS: &str = "<?php

declare(strict_types=1);

namespace App\\Support;

function add(int $a, int $b): int
{
    return $a + $b;
}
";

/// A new directory holding an app named `app`, with the files of the demo app's closed
/// forms changed by `change`.
fn app(test: &str, change: impl Fn(&Path)) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("php2rust-apps-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let root = dir.join("app");
    for (path, text) in [
        ("artisan", "#!/usr/bin/env php\n"),
        ("bootstrap/app.php", BOOTSTRAP),
        ("config/demo.php", CONFIG),
        ("public/index.php", INDEX),
        ("routes/api.php", ROUTES),
        ("app/Support/Sums.php", SUMS),
        ("database/migrations/.keep", ""),
        (
            "storage/framework/views/cached.php",
            "<?php echo 'not read';\n",
        ),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, text).expect("write");
    }
    change(&root);
    dir
}

fn php2rust(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_php2rust"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the php2rust binary runs")
}

/// The `line:column` of the first `needle` in `text`, as P2R-03 prints it.
fn at(text: &str, needle: &str) -> String {
    let offset = text.find(needle).expect("the needle is in the text");
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |newline| newline + 1) + 1;
    format!("{line}:{column}")
}

fn replace(root: &Path, path: &str, from: &str, to: &str) {
    let file = root.join(path);
    let text = fs::read_to_string(&file).expect("read");
    assert!(text.contains(from), "{path} holds no {from:?}");
    fs::write(file, text.replacen(from, to, 1)).expect("write");
}

/// Exit 1, the given stderr, and no crate.
fn stops(dir: &Path, stderr: &str) {
    let out = php2rust(dir, &["app", "-o", "out"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        stderr,
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(!dir.join("out").exists(), "a crate was written");
}

#[test]
fn an_app_in_the_closed_forms_converts() {
    let Some(vendor) = demo_vendor("app") else {
        return;
    };
    let dir = served("converts", LITERAL, LITERAL_ROUTES);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("out/lib.rs").is_file());
    let routes = fs::read_to_string(dir.join("out/php2rust/routes.rs")).expect("routes.rs");
    assert!(
        routes.contains("pub const ROUTES: [(&str, &str, &str, &str); 1] = ["),
        "{routes}"
    );
    assert!(routes.contains("pub fn dispatch("), "{routes}");
    assert!(dir.join("out/php2rust/http.rs").is_file());
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn routes_outside_their_form_stop() {
    for (from, to, needle) in [
        ("Route::get('/projects',", "Route::any('/projects',", "any"),
        ("'/tasks/{task}'", "'/tasks/{9task}'", "'/tasks/{9task}'"),
        (
            "Route::post('/projects', [ProjectController::class, 'store']);",
            "Route::get('/projects', [ProjectController::class, 'store']);",
            "'/projects', [ProjectController::class, 'store']",
        ),
    ] {
        let dir = app("routes", |root| replace(root, "routes/api.php", from, to));
        let text = ROUTES.replacen(from, to, 1);
        // The repeated route's path is the second `'/projects'` of the file.
        let at = if needle.starts_with("'/projects'") {
            let second = text
                .match_indices("'/projects',")
                .nth(1)
                .expect("a second path")
                .0;
            let line = text[..second].matches('\n').count() + 1;
            let column = second - text[..second].rfind('\n').expect("a newline");
            format!("{line}:{column}")
        } else {
            at(&text, needle)
        };
        stops(
            &dir,
            &format!(
                "app/routes/api.php:{at}: this is outside the form of routes/api.php that the tool reads (P2R-706)\n"
            ),
        );
        fs::remove_dir_all(&dir).expect("clean up");
    }
}

#[test]
fn bootstrap_outside_its_form_stops() {
    let dir = app("bootstrap", |root| {
        replace(root, "bootstrap/app.php", "api: __DIR__", "web: __DIR__");
    });
    let text = BOOTSTRAP.replacen("api: __DIR__", "web: __DIR__", 1);
    stops(
        &dir,
        &format!(
            "app/bootstrap/app.php:{}: this is outside the form of bootstrap/app.php that the tool reads (P2R-701)\n",
            at(&text, "web:")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn bootstrap_with_two_middleware_and_trailing_commas_reads() {
    let dir = app("bootstrap-two", |root| {
        replace(
            root,
            "bootstrap/app.php",
            "[AddAppHeader::class]",
            "[AddAppHeader::class, \\App\\Http\\Middleware\\Other::class,]",
        );
    });
    // The file reads in its form, and each of its two middleware gets the stop of P2R-711.
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("(P2R-701)"), "{stderr}");
    let middleware = "a middleware of bootstrap/app.php does not convert yet (P2R-711)";
    assert_eq!(stderr.matches(middleware).count(), 2, "{stderr}");
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn a_config_file_outside_its_form_stops() {
    let dir = app("config", |root| {
        replace(
            root,
            "config/demo.php",
            "'size' => 3",
            "'size' => strlen('abc')",
        );
    });
    let text = CONFIG.replacen("'size' => 3", "'size' => strlen('abc')", 1);
    stops(
        &dir,
        &format!(
            "app/config/demo.php:{}: a config file is read only as an array of literals and env() calls (P2R-702)\n",
            at(&text, "strlen")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn a_repeated_config_key_stops() {
    let dir = app("config-twice", |root| {
        replace(root, "config/demo.php", "'plain' =>", "'name' =>");
    });
    let text = CONFIG.replacen("'plain' =>", "'name' =>", 1);
    let second = text.rfind("'name'").expect("the second key");
    let line = text[..second].matches('\n').count() + 1;
    let column = second - text[..second].rfind('\n').expect("a newline");
    stops(
        &dir,
        &format!(
            "app/config/demo.php:{line}:{column}: a config file is read only as an array of literals and env() calls (P2R-702)\n"
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn index_outside_its_form_stops() {
    let dir = app("index", |root| {
        replace(
            root,
            "public/index.php",
            "$app->handleRequest(Request::capture());",
            "$app->handleRequest(Request::capture());\necho 'x';",
        );
    });
    let text = INDEX.replacen(
        "$app->handleRequest(Request::capture());",
        "$app->handleRequest(Request::capture());\necho 'x';",
        1,
    );
    stops(
        &dir,
        &format!(
            "app/public/index.php:{}: this is outside the form of public/index.php that the tool reads (P2R-703)\n",
            at(&text, "echo")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn a_php_file_outside_the_converted_paths_stops() {
    let dir = app("elsewhere", |root| {
        let file = root.join("resources/views/home.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, "<?php echo 'home';\n").expect("write");
    });
    stops(
        &dir,
        "app/resources/views/home.php:1:1: a Laravel app converts no PHP file at this path (P2R-700)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

#[test]
fn migrations_given_with_an_app_is_a_wrong_argument() {
    let dir = app("migrations", |_| {});
    let out = php2rust(
        &dir,
        &[
            "app",
            "-o",
            "out",
            "--migrations",
            "app/database/migrations",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("reads its own migrations"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

const PROJECT: &str = "<?php

declare(strict_types=1);

namespace App\\Models;

use Illuminate\\Database\\Eloquent\\Model;

final class Project extends Model
{
    protected $fillable = ['name', 'budget'];

    public $timestamps = false;
}
";

const PROJECTS: &str = "<?php

declare(strict_types=1);

namespace App\\Support;

use App\\Models\\Project;

function make(string $name, int $budget): int
{
    return Project::create(['name' => $name, 'budget' => $budget])->id;
}

function nameOf(int $id): string
{
    $project = Project::find($id);
    return $project === null ? 'none' : $project->name;
}
";

/// A test inside the converted crate: a database as `artisan migrate` makes it for the
/// demo's projects table (ADR 0014), then the converted functions against it.
const STORE_TEST: &str = r##"#[test]
fn the_store_reads_and_writes_sqlite() {
    let path = std::env::temp_dir().join(format!("php2rust-store-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let made = rusqlite::Connection::open(&path).unwrap();
    made.execute_batch(r#"create table "projects" ("id" integer primary key autoincrement not null, "name" varchar not null, "budget" integer not null)"#).unwrap();
    drop(made);
    app::php2rust::database::open(path.to_str().unwrap()).unwrap();
    assert_eq!(app::support::make("Roof", 500), 1);
    assert_eq!(app::support::make("Door", 80), 2);
    assert_eq!(app::support::name_of(2), "Door");
    assert_eq!(app::support::name_of(9), "none");
    assert_eq!(app::http::twice(4), 8);
    let read = rusqlite::Connection::open(&path).unwrap();
    let budget: i64 = read.query_row(r#"select "budget" from "projects" where "id" = 1"#, [], |row| row.get(0)).unwrap();
    assert_eq!(budget, 500);
}
"##;

/// P2R-704, P2R-705: an app's model keeps its rows in the SQLite database, and the crate
/// builds with the `Cargo.toml` the tool writes.
#[test]
fn an_app_model_keeps_its_rows_in_sqlite() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let vendor = root.join("tests/differential/apps/demo/vendor");
    if !vendor.join("autoload.php").is_file() {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            b"skipped the app store test: run composer install in tests/differential/apps/demo (P2R-704)\n",
        );
        return;
    }
    let migration = fs::read_to_string(root.join(
        "tests/differential/apps/demo/database/migrations/2025_01_01_000001_create_projects_table.php",
    ))
    .expect("the demo's migration");
    let dir = app("store", |app| {
        for (path, text) in [
            ("app/Models/Project.php", PROJECT),
            ("app/Support/Projects.php", PROJECTS),
            // A namespace module `http` beside the tool's own modules (P2R-705).
            (
                "app/Http/Twice.php",
                "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Http;\n\nfunction twice(int $n): int\n{\n    return $n * 2;\n}\n",
            ),
            (
                "database/migrations/2025_01_01_000001_create_projects_table.php",
                migration.as_str(),
            ),
            // Each route names a controller of the app (P2R-711).
            ("app/Http/Controllers/LiteralController.php", LITERAL),
            ("routes/api.php", LITERAL_ROUTES),
            ("bootstrap/app.php", &plain_bootstrap()),
        ] {
            let file = app.join(path);
            fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            fs::write(file, text).expect("write");
        }
        fs::remove_file(app.join("app/Support/Sums.php")).expect("rm");
    });
    let out = php2rust(
        &dir,
        &[
            "app",
            "-o",
            "out",
            "--include",
            vendor.to_str().expect("UTF-8"),
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cargo = fs::read_to_string(dir.join("out/Cargo.toml")).expect("a Cargo.toml");
    assert!(
        cargo.contains("rusqlite = { version = \"=0.43.0\", features = [\"bundled\"] }"),
        "{cargo}"
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/store.rs"), STORE_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// Runs the tests of the converted crate `<dir>/out`, which must compile without warnings
/// (P2R-50); cargo caps the lints of dependencies.
fn cargo_test(dir: &Path) {
    // Every converted app is a package `app`, which cargo gives one fingerprint in the
    // shared target directory: without the clean it can link another test's library.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for command in [["clean", "--package=app"], ["test", "--quiet"]] {
        let run = Command::new("cargo")
            .env("RUSTFLAGS", "-D warnings")
            .args(command)
            .arg("--manifest-path")
            .arg(dir.join("out/Cargo.toml"))
            .arg("--target-dir")
            .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/app-crates"))
            .output()
            .expect("cargo runs");
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

const LITERAL: &str = "<?php

declare(strict_types=1);

namespace App\\Http\\Controllers;

use Illuminate\\Http\\JsonResponse;

final class LiteralController
{
    public function map(int $id, string $title, ?int $hours): JsonResponse
    {
        return new JsonResponse(['id' => $id, 'title' => $title, 'done' => false, 'hours' => $hours]);
    }

    public function created(): JsonResponse
    {
        return new JsonResponse(['id' => 7], 201);
    }
}
";

/// The bytes PHP 8.3 to 8.6 gave for these answers on a copy of the demo app (P2R-710).
const LITERAL_TEST: &str = r##"use app::LiteralController;

#[test]
fn a_json_response_gives_the_bytes_of_laravel() {
    let controller = LiteralController::new();
    let map = controller.map(7, "a/é\"", None);
    assert_eq!(map.status, 200);
    let escape = format!("{}u00e9", '\\');
    let body = format!(r#"{{"id":7,"title":"a\/{escape}\"","done":false,"hours":null}}"#);
    assert_eq!(map.body, body);
    // The CORS headers come from the path, as P2R-707 adds them.
    assert_eq!(
        map.headers,
        [
            ("Cache-Control", "no-cache, private".to_owned()),
            ("Content-Type", "application/json".to_owned()),
        ]
    );
    assert!(controller.map(7, "a", Some(3)).body.ends_with(r#""hours":3}"#));
    let created = controller.created();
    assert_eq!((created.status, created.body.as_str()), (201, r#"{"id":7}"#));
}

/// P2R-711: the route's index gives its controller method's answer.
#[test]
fn a_route_dispatches_to_its_controller() {
    let answer = app::php2rust::routes::dispatch(0);
    assert_eq!((answer.status, answer.body.as_str()), (201, r#"{"id":7}"#));
    assert_eq!(app::php2rust::routes::ROUTES[0].3, "created");
}
"##;

/// The routes of the literal app, each in the form of P2R-711.
const LITERAL_ROUTES: &str = "<?php

declare(strict_types=1);

use App\\Http\\Controllers\\LiteralController;
use Illuminate\\Support\\Facades\\Route;

Route::post('/literal', [LiteralController::class, 'created']);
";

/// `bootstrap/app.php` without the middleware, which no app converts yet (P2R-711).
fn plain_bootstrap() -> String {
    let start = BOOTSTRAP
        .find("    ->withMiddleware")
        .expect("a middleware block");
    let end = BOOTSTRAP
        .find("    ->withExceptions")
        .expect("an exceptions block");
    format!("{}{}", &BOOTSTRAP[..start], &BOOTSTRAP[end..])
}

/// An app named `app` whose code is `controller` and whose routes are `routes`, without
/// middleware.
fn served(test: &str, controller: &str, routes: &str) -> PathBuf {
    app(test, |app| {
        let file = app.join("app/Http/Controllers/LiteralController.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, controller).expect("write");
        fs::write(app.join("routes/api.php"), routes).expect("write");
        fs::write(app.join("bootstrap/app.php"), plain_bootstrap()).expect("write");
        fs::remove_file(app.join("app/Support/Sums.php")).expect("rm");
    })
}

const SHAPES: &str = "<?php

declare(strict_types=1);

namespace App\\Http\\Controllers;

use Illuminate\\Http\\JsonResponse;

final class LiteralController
{
    public function created(): JsonResponse
    {
        return new JsonResponse(['id' => 7], 201);
    }

    private function hidden(): JsonResponse
    {
        return new JsonResponse(['id' => 7]);
    }

    public static function shared(): JsonResponse
    {
        return new JsonResponse(['id' => 7]);
    }

    public function taking(int $id): JsonResponse
    {
        return new JsonResponse(['id' => $id]);
    }

    public function number(): int
    {
        return 7;
    }
}
";

/// P2R-711: a route outside the closed form, and a middleware, stop; a route in it does not.
#[test]
fn a_route_outside_its_form_stops() {
    let Some(vendor) = demo_vendor("route stop") else {
        return;
    };
    let routes = [
        "Route::get('/a', [LiteralController::class, 'created']);",
        "Route::get('/b', [LiteralController::class, 'hidden']);",
        "Route::get('/c', [LiteralController::class, 'shared']);",
        "Route::get('/d', [LiteralController::class, 'taking']);",
        "Route::get('/e', [LiteralController::class, 'number']);",
        "Route::get('/f', [LiteralController::class, 'missing']);",
        "Route::get('/g', [LiteralController::class, 'Created']);",
        "Route::get('/h/{id}', [LiteralController::class, 'created']);",
        "Route::get('/i', [\\App\\Missing::class, 'created']);",
    ];
    let text = format!(
        "{}\n{}\n",
        LITERAL_ROUTES
            .trim_end()
            .rsplit_once('\n')
            .expect("a route")
            .0,
        routes.join("\n")
    );
    let dir = served("route-stop", SHAPES, &text);
    let bootstrap = BOOTSTRAP;
    fs::write(dir.join("app/bootstrap/app.php"), bootstrap).expect("write");
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let mut expected: Vec<String> = routes[1..]
        .iter()
        .map(|route| {
            let array = route.find('[').expect("an array");
            let at = at(&text, route);
            let (line, column) = at.split_once(':').expect("a line and a column");
            let column: usize = column.parse().expect("a column");
            format!(
                "app/routes/api.php:{line}:{}: this route converts only to a public method without parameters that returns JsonResponse, of a class of the app (P2R-711)",
                column + array
            )
        })
        .collect();
    expected.insert(
        0,
        format!(
            "app/bootstrap/app.php:{}: a middleware of bootstrap/app.php does not convert yet (P2R-711)",
            at(bootstrap, "AddAppHeader::class")
        ),
    );
    assert_eq!(stderr.lines().collect::<Vec<_>>(), expected, "{stderr}");
    assert!(!dir.join("out").exists(), "a crate was written");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The demo app's `vendor/`, or `None` with a note when it is not installed.
fn demo_vendor(test: &str) -> Option<PathBuf> {
    let vendor =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/demo/vendor");
    if vendor.join("autoload.php").is_file() {
        return Some(vendor);
    }
    let note = format!(
        "skipped the {test} test: run composer install in tests/differential/apps/demo (P2R-710)\n"
    );
    let _ = std::io::Write::write_all(&mut std::io::stderr(), note.as_bytes());
    None
}

/// P2R-710: `new JsonResponse` gives the answer PHP gives.
#[test]
fn a_json_response_converts() {
    let Some(vendor) = demo_vendor("JsonResponse") else {
        return;
    };
    let dir = served("literal", LITERAL, LITERAL_ROUTES);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/literal.rs"), LITERAL_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-710: each form whose JSON or status differs from the closed form stops.
#[test]
fn a_json_response_outside_its_form_stops() {
    let Some(vendor) = demo_vendor("JsonResponse stop") else {
        return;
    };
    let include = vendor.to_str().expect("UTF-8");
    let forms = [
        "new JsonResponse([])",
        "new JsonResponse([7])",
        "new JsonResponse(['0' => 7])",
        "new JsonResponse(['-1' => 7])",
        "new JsonResponse(['id' => 7, 'id' => 8])",
        "new JsonResponse(['id' => 1.5])",
        "new JsonResponse(['id' => [7]])",
        "new JsonResponse(['id' => 7], 204)",
        "new JsonResponse(['id' => 7], 304)",
        "new JsonResponse(['id' => 7], 99)",
        "new JsonResponse(['id' => 7], 201, [])",
        "new JsonResponse(data: ['id' => 7])",
        "new JsonResponse()",
        "new JsonResponse",
    ];
    // One method per form, so one conversion reads vendor/ once.
    let methods: String = forms
        .iter()
        .enumerate()
        .map(|(index, form)| {
            format!(
                "    public function stop{index}(): JsonResponse\n    {{\n        return {form};\n    }}\n"
            )
        })
        .collect();
    let text = format!("{}{methods}}}\n", LITERAL.trim_end().trim_end_matches('}'));
    let dir = served("literal-stop", &text, LITERAL_ROUTES);
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    for form in forms {
        assert!(
            stderr.contains(&format!(
                "app/app/Http/Controllers/LiteralController.php:{}: new JsonResponse converts only with an array of string keys and int, bool or string values, and the status 200 or 201 (P2R-710)\n",
                at(&text, &format!("{form};"))
            )),
            "{form}: {stderr}"
        );
    }
    // The two methods in the closed form give no line.
    assert_eq!(stderr.lines().count(), forms.len(), "{stderr}");
    assert!(!dir.join("out").exists(), "a crate was written");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The demo app's five read files give no stop line (ADR 0015); its code files may.
#[test]
fn the_demo_app_reads_its_five_files_without_a_stop() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps");
    if !root.join("demo/vendor/autoload.php").is_file() {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            b"skipped the demo app read test: run composer install in tests/differential/apps/demo (P2R-700)\n",
        );
        return;
    }
    let out = std::env::temp_dir().join(format!("php2rust-apps-demo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);
    let run = Command::new(env!("CARGO_BIN_EXE_php2rust"))
        .arg("demo")
        .arg("-o")
        .arg(&out)
        .current_dir(&root)
        .output()
        .expect("the php2rust binary runs");
    let stderr = String::from_utf8_lossy(&run.stderr);
    for read in [
        "demo/bootstrap/app.php:",
        "demo/config/demo.php:",
        "demo/public/index.php:",
        "demo/routes/api.php:",
        "demo/database/",
    ] {
        assert!(!stderr.contains(read), "{read} stops:\n{stderr}");
    }
    let _ = fs::remove_dir_all(&out);
}
