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

/// As `stops`, where the first line is the one under test and the lines after it follow
/// from a test app's partial `vendor/`.
fn stops_first(dir: &Path, first: &str) {
    let out = php2rust(dir, &["app", "-o", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with(first), "{stderr}");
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
    // The server of P2R-712 and the crates it names at exact versions.
    assert!(dir.join("out/php2rust/main.rs").is_file());
    let cargo = fs::read_to_string(dir.join("out/Cargo.toml")).expect("a Cargo.toml");
    for line in [
        "[[bin]]\nname = \"app\"\npath = \"php2rust/main.rs\"\n",
        "hyper = { version = \"=1.13.0\", features = [\"server\", \"http1\"] }\n",
        "hyper-util = { version = \"=0.1.21\", features = [\"tokio\"] }\n",
        "http-body-util = \"=0.1.5\"\n",
        "tokio = { version = \"=1.54.1\", features = [\"rt\", \"net\"] }\n",
    ] {
        assert!(cargo.contains(line), "{cargo}");
    }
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
    // `web:` starts the form of a site app (P2R-720), so `pages:` is outside both forms.
    let dir = app("bootstrap", |root| {
        replace(root, "bootstrap/app.php", "api: __DIR__", "pages: __DIR__");
    });
    let text = BOOTSTRAP.replacen("api: __DIR__", "pages: __DIR__", 1);
    stops(
        &dir,
        &format!(
            "app/bootstrap/app.php:{}: this is outside the form of bootstrap/app.php that the tool reads (P2R-701)\n",
            at(&text, "pages:")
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
    // The file reads in its form, and each of its two middleware, which are no classes of
    // the app, gets the stop of P2R-717.
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("(P2R-701)"), "{stderr}");
    let middleware = "a middleware converts only as a class of the app (P2R-717)";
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

/// P2R-766: a site reads an empty service provider, `bootstrap/providers.php` and a preload
/// script without converting them, and stops on a preload script that declares a class.
#[test]
fn a_site_reads_its_providers_and_preload() {
    let provider = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Providers;\n\nuse Illuminate\\Support\\ServiceProvider;\n\nclass AppServiceProvider extends ServiceProvider\n{\n    public function register(): void {}\n\n    public function boot(): void {}\n}\n";
    let files = |preload: &'static str| {
        move |root: &Path| {
            for (path, text) in [
                ("app/Providers/AppServiceProvider.php", provider),
                (
                    "bootstrap/providers.php",
                    "<?php\n\nreturn [\n    App\\Providers\\AppServiceProvider::class,\n];\n",
                ),
                ("preload.php", preload),
            ] {
                let file = root.join(path);
                fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
                fs::write(file, text).expect("write");
            }
        }
    };
    let plain = "<?php\n\nfunction preloadFile(string $path): void\n{\n    opcache_compile_file($path);\n}\n";
    let Some(dir) = site("providers", files(plain)) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(0), "")
    );
    fs::remove_dir_all(&dir).expect("clean up");
    let Some(dir) = site("preload-class", files("<?php\n\nfinal class Warm {}\n")) else {
        return;
    };
    stops(
        &dir,
        "app/preload.php:1:1: this is outside the form of preload.php that the tool reads (P2R-766)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-770: a site's route group converts only behind the response cache.
#[test]
fn a_route_group_of_other_middleware_stops() {
    let web = "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::middleware(Other::class)->group(function (): void {\n    Route::permanentRedirect('/blog', '/posts');\n});\n";
    let Some(dir) = site("group", |root| {
        fs::write(root.join("routes/web.php"), web).expect("write");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/routes/web.php:5:19: this is outside the form of routes/web.php that the tool reads (P2R-721)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The files of a site with a page that a controller returns (P2R-780 to P2R-782): the
/// route file, then the controller's body after its `use` lines.
fn controller_site(test: &str, web: &'static str, class: &'static str) -> Option<PathBuf> {
    site(test, move |root| {
        let controller = format!(
            "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Http\\Controllers;\n\nuse Illuminate\\Contracts\\View\\View;\n\n{class}"
        );
        for (path, text) in [
            ("routes/web.php", web.to_owned()),
            ("app/Http/Controllers/PageController.php", controller),
            (
                "resources/views/pages/page.blade.php",
                "<p>{{ $title }}</p>\n<p>{{ $extra ?? 'none' }}</p>\n<p>{{ isset($extra) ? $extra : 'none' }}</p>\n<p>{{ isset($extra) ? 'a' : $extra }}</p>\n<p>{{ $extra }}</p>\n"
                    .to_owned(),
            ),
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            fs::write(file, text).expect("write");
        }
    })
}

/// P2R-767: `url()` converts only of a literal path or as `url()->current()`.
#[test]
fn a_url_outside_its_forms_stops() {
    let view = "<p>{{ url('https://example.test') }}</p>\n<p>{{ url()->previous() }}</p>\n<p>{{ asset('//cdn.example.test/a.css') }}</p>\n<p>{{ asset('https:' . 'a/b') }}</p>\n<p>{{ url('/' . '/cdn.example.test') }}</p>\n";
    let Some(dir) = site("url-forms", |root| {
        // Laravel's own helpers type `url()`, so the demo site's whole vendor/ is read.
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
        fs::remove_dir_all(root.join("vendor")).expect("remove");
        std::os::unix::fs::symlink(demo, root.join("vendor")).expect("link");
        let file = root.join("resources/views/pages/links.blade.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, view).expect("write");
        fs::write(
            root.join("routes/web.php"),
            "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/links', static fn() => view('pages.links'));\n",
        )
        .expect("write");
    }) else {
        return;
    };
    let message =
        "url() converts only as url('<path>') of a literal path or url()->current() (P2R-767)";
    stops_first(
        &dir,
        &format!(
            "app/resources/views/pages/links.blade.php:1:7: {message}\napp/resources/views/pages/links.blade.php:2:7: {message}\napp/resources/views/pages/links.blade.php:3:7: asset() converts only as asset('<path>') of a literal path (P2R-768)\napp/resources/views/pages/links.blade.php:4:7: asset() converts only as asset('<path>') of a literal path (P2R-768)\napp/resources/views/pages/links.blade.php:5:7: {message}\n"
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-753: a view's `config()` of an array, of a key not written as one literal, or with
/// two arguments stops.
#[test]
fn a_view_config_outside_its_form_stops() {
    let view = "<p>{{ config('services.listed') }}</p>\n<p>{{ config('services.' . 'name') }}</p>\n<p>{{ config('services.name', 'x') }}</p>\n<p>{{ config('services.name') }}</p>\n";
    let Some(dir) = site("view-config-forms", |root| {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
        fs::remove_dir_all(root.join("vendor")).expect("remove");
        std::os::unix::fs::symlink(demo, root.join("vendor")).expect("link");
        let file = root.join("resources/views/pages/settings.blade.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, view).expect("write");
        fs::create_dir_all(root.join("config")).expect("mkdir");
        fs::write(
            root.join("config/services.php"),
            "<?php\n\nreturn [\n    'listed' => ['a', 'b'],\n    'name' => 'Example',\n];\n",
        )
        .expect("write");
        fs::write(
            root.join("routes/web.php"),
            "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/settings', static fn() => view('pages.settings'));\n",
        )
        .expect("write");
    }) else {
        return;
    };
    let message = "config() in a view converts only as config('<file>.<key>') of a string, int, bool or null value (P2R-753)";
    stops_first(
        &dir,
        &format!(
            "app/resources/views/pages/settings.blade.php:1:7: {message}\napp/resources/views/pages/settings.blade.php:2:7: {message}\napp/resources/views/pages/settings.blade.php:3:7: {message}\n"
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-769: `route()` of a name no route has, with a value for a route without parameters,
/// or of a name that is no literal, stops.
#[test]
fn a_route_outside_its_forms_stops() {
    let view = "<p>{{ route('nowhere') }}</p>\n<p>{{ route('home', 'x') }}</p>\n@php\n    $name = 'home';\n@endphp\n<p>{{ route($name) }}</p>\n<p>{{ route('home') }}</p>\n";
    let Some(dir) = site("route-forms", |root| {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
        fs::remove_dir_all(root.join("vendor")).expect("remove");
        std::os::unix::fs::symlink(demo, root.join("vendor")).expect("link");
        let file = root.join("resources/views/pages/linked.blade.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, view).expect("write");
        fs::write(
            root.join("routes/web.php"),
            "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/', static fn() => view('pages.linked'))->name('home');\n",
        )
        .expect("write");
    }) else {
        return;
    };
    let shown = "app/resources/views/pages/linked.blade.php";
    let message = "route() converts only as route('<name>') of a route without parameters or route('<name>', <string>) of a route with one (P2R-769)";
    stops_first(
        &dir,
        &format!("{shown}:1:7: {message}\n{shown}:2:7: {message}\n{shown}:6:7: {message}\n"),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-754: a site's `date()` of a letter that `format()` does not convert, or of a format
/// that is no literal, stops.
#[test]
fn a_site_date_outside_its_form_stops() {
    let view = "<p>{{ date('D') }}</p>\n@php\n    $format = 'Y';\n@endphp\n<p>{{ date($format) }}</p>\n<p>{{ date('Y', 0) }}</p>\n<p>{{ now('UTC')->toW3cString() }}</p>\n";
    let Some(dir) = site("date-forms", |root| {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
        fs::remove_dir_all(root.join("vendor")).expect("remove");
        std::os::unix::fs::symlink(demo, root.join("vendor")).expect("link");
        let file = root.join("resources/views/pages/dated.blade.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, view).expect("write");
        fs::write(
            root.join("routes/web.php"),
            "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/dated', static fn() => view('pages.dated'));\n",
        )
        .expect("write");
    }) else {
        return;
    };
    let shown = "app/resources/views/pages/dated.blade.php";
    let refused = "calls to date are not supported (P2R-48)";
    stops_first(
        &dir,
        &format!(
            "{shown}:1:12: the date format character D is not supported (P2R-332)\n{shown}:5:7: {refused}\n{shown}:6:7: {refused}\n{shown}:7:7: now() converts only without arguments in a site (P2R-791)\n"
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-405: `save()` of a model whose struct keeps `updated_at` stops, because Laravel writes
/// the time of the save there.
#[test]
fn a_save_of_a_dated_model_stops() {
    let web = "<?php\n\nuse App\\Http\\Controllers\\PageController;\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/page', [PageController::class, 'show']);\n";
    let controller = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Page;\nuse Illuminate\\Contracts\\View\\View;\n\nfinal class PageController\n{\n    public function show(): View\n    {\n        $page = Page::findBySlug('a');\n\n        return view('pages.page', compact('page'));\n    }\n}\n";
    let view = "@php\n    use App\\Models\\Page;\n@endphp\n@if ($page instanceof Page)\n    @php\n        $page->save();\n    @endphp\n@endif\n";
    let Some(dir) = site("dated-save", |root| {
        let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
        fs::remove_dir_all(root.join("vendor")).expect("remove");
        std::os::unix::fs::symlink(demo.join("vendor"), root.join("vendor")).expect("link");
        let pages = "database/migrations/2025_02_01_000002_create_pages_table.php";
        let copied = |path: &str| fs::read_to_string(demo.join(path)).expect("a demo file");
        for (path, text) in [
            ("app/Models/Tag.php", copied("app/Models/Tag.php")),
            (
                "database/migrations/2025_02_01_000003_create_tags_table.php",
                copied("database/migrations/2025_02_01_000003_create_tags_table.php"),
            ),
            (
                "database/migrations/2025_02_01_000004_create_page_tag_table.php",
                copied("database/migrations/2025_02_01_000004_create_page_tag_table.php"),
            ),
            ("routes/web.php", web.to_owned()),
            (
                "app/Http/Controllers/PageController.php",
                controller.to_owned(),
            ),
            ("resources/views/pages/page.blade.php", view.to_owned()),
            (
                "app/Models/Page.php",
                fs::read_to_string(demo.join("app/Models/Page.php")).expect("the page model"),
            ),
            (
                pages,
                fs::read_to_string(demo.join(pages)).expect("the pages migration"),
            ),
            (
                "database/factories/PageFactory.php",
                fs::read_to_string(demo.join("database/factories/PageFactory.php"))
                    .expect("the page factory"),
            ),
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            fs::write(file, text).expect("write");
        }
    }) else {
        return;
    };
    stops_first(
        &dir,
        "app/resources/views/pages/page.blade.php:6:9: save() of a model whose struct keeps updated_at is not supported yet, because Laravel writes the time of the save there (P2R-405)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-781: a controller method outside the form stops at its name.
#[test]
fn a_controller_page_outside_the_form_stops() {
    let web = "<?php\n\nuse App\\Http\\Controllers\\PageController;\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/page', [PageController::class, 'show']);\n";
    let class = "final class PageController\n{\n    public function show(): View\n    {\n        $title = 'a';\n        if ($title === 'b') {\n            return view('pages.page', compact('title'));\n        }\n\n        return view('pages.page', compact('title'));\n    }\n}\n";
    let Some(dir) = controller_site("controller-form", web, class) else {
        return;
    };
    // The site helper's vendor lacks Laravel's View, which Mago reports after this line.
    stops_first(
        &dir,
        "app/app/Http/Controllers/PageController.php:11:21: a page of a controller converts only as one return of view('<name>', compact(..)) or view('<name>', ['<key>' => ..]), or as returns of redirect()->route('<name>') (P2R-781, P2R-903)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-782: a key that a call leaves unset is read only under `isset` or `??`.
#[test]
fn two_calls_of_a_view_with_other_keys_stop() {
    let web = "<?php\n\nuse App\\Http\\Controllers\\PageController;\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/one', [PageController::class, 'one']);\nRoute::get('/two', [PageController::class, 'two']);\n";
    let class = "final class PageController\n{\n    public function one(): View\n    {\n        return view('pages.page', ['title' => 'a']);\n    }\n\n    public function two(): View\n    {\n        return view('pages.page', ['title' => 'b', 'extra' => 'c']);\n    }\n}\n";
    let Some(dir) = controller_site("controller-keys", web, class) else {
        return;
    };
    // The reads under `??` and in the true branch of `isset(..) ?` take null as unset; the
    // read in the false branch on line 4 does not.
    stops_first(
        &dir,
        "app/resources/views/pages/page.blade.php:4:29: the view pages.page reads $extra, which a call leaves unset, outside isset($extra) (P2R-782)\n",
    );
    // A negated or combined test runs the first branch where the key may be unset.
    for view in [
        "<p>{{ !isset($extra) ? $extra : 'x' }}</p>\n",
        "<p>{{ isset($title) || isset($extra) ? $extra : 'x' }}</p>\n",
        "<p>{{ $title == isset($extra) ? $extra : 'x' }}</p>\n",
    ] {
        // The read after `? `, one-based.
        let column = view.find("? $extra").expect("a read") + 3;
        fs::write(dir.join("app/resources/views/pages/page.blade.php"), view).expect("write");
        stops_first(
            &dir,
            &format!(
                "app/resources/views/pages/page.blade.php:1:{column}: the view pages.page reads $extra, which a call leaves unset, outside isset($extra) (P2R-782)\n"
            ),
        );
    }
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-781: a method takes each path parameter of its route as a `string` of its name.
#[test]
fn a_controller_without_its_path_parameter_stops() {
    let web = "<?php\n\nuse App\\Http\\Controllers\\PageController;\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/page/{slug}', [PageController::class, 'show'])->name('page');\n";
    let class = "final class PageController\n{\n    public function show(string $name): View\n    {\n        return view('pages.page', ['title' => $name]);\n    }\n}\n";
    let Some(dir) = controller_site("controller-parameter", web, class) else {
        return;
    };
    stops_first(
        &dir,
        "app/app/Http/Controllers/PageController.php:11:21: a page of a controller converts only as one return of view('<name>', compact(..)) or view('<name>', ['<key>' => ..]), or as returns of redirect()->route('<name>') (P2R-781, P2R-903)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-780: a controller route takes no optional path parameter.
#[test]
fn a_controller_route_with_an_optional_parameter_stops() {
    let web = "<?php\n\nuse App\\Http\\Controllers\\PageController;\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/page/{slug?}', [PageController::class, 'show']);\n";
    let class = "final class PageController\n{\n    public function show(string $slug): View\n    {\n        return view('pages.page', ['title' => $slug]);\n    }\n}\n";
    let Some(dir) = controller_site("controller-optional", web, class) else {
        return;
    };
    stops_first(
        &dir,
        "app/routes/web.php:6:12: this is outside the form of routes/web.php that the tool reads (P2R-721)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The routes of a site whose public pages sit behind the response cache (P2R-770).
const CACHED_WEB: &str = "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\nuse Spatie\\ResponseCache\\Middlewares\\CacheResponse;\n\nRoute::middleware(CacheResponse::class)->group(function (): void {\n    Route::permanentRedirect('/blog', '/posts');\n});\n";

/// P2R-772: a cached route group without the package in `vendor/` would run uncached.
#[test]
fn a_cached_group_without_the_package_stops() {
    let Some(dir) = site("cache-missing", |root| {
        fs::write(root.join("routes/web.php"), CACHED_WEB).expect("write");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/routes/web.php:1:1: a route group behind CacheResponse needs spatie/laravel-responsecache in vendor/, which the site does not hold (P2R-772)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-772: a site that publishes the package's config unchanged converts, its
/// `60 * 60 * 24 * 7` included.
#[test]
fn a_published_response_cache_config_converts() {
    let package = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/differential/apps/site-cache/vendor/spatie/laravel-responsecache/config/responsecache.php");
    let Ok(config) = fs::read_to_string(&package) else {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            b"skipped a response cache test: run composer install in tests/differential/apps/site-cache (P2R-770)\n",
        );
        return;
    };
    let Some(dir) = site("cache-published", |root| {
        fs::write(root.join("routes/web.php"), CACHED_WEB).expect("write");
        for path in [
            "config/responsecache.php",
            "vendor/spatie/laravel-responsecache/config/responsecache.php",
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            fs::write(file, &config).expect("write");
        }
    }) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(0), "")
    );
    let routes = fs::read_to_string(dir.join("out/php2rust/routes.rs")).expect("routes.rs");
    assert!(routes.contains("cached: true"), "{routes}");
    assert!(
        routes.contains("\"responsecache.cache.lifetime_in_seconds\""),
        "{routes}"
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-772: the response cache keeps its entries in Laravel's file store, so a site that
/// moves that store stops.
#[test]
fn a_moved_file_store_stops_a_cached_site() {
    let package = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "tests/differential/apps/site-cache/vendor/spatie/laravel-responsecache/config/responsecache.php",
    );
    let Ok(config) = fs::read_to_string(&package) else {
        return;
    };
    let cache = "<?php\n\nreturn [\n    'stores' => [\n        'file' => [\n            'driver' => 'file',\n            'path' => storage_path('cache'),\n        ],\n    ],\n];\n";
    let Some(dir) = site("cache-moved", |root| {
        fs::write(root.join("routes/web.php"), CACHED_WEB).expect("write");
        let file = root.join("vendor/spatie/laravel-responsecache/config/responsecache.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, &config).expect("write");
        fs::create_dir_all(root.join("config")).expect("mkdir");
        fs::write(root.join("config/cache.php"), cache).expect("write");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/config/cache.php:7:23: the response cache converts only with Laravel's file store at storage_path('framework/cache/data') (P2R-772)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-772: the response cache converts only with the package's own classes.
#[test]
fn a_response_cache_of_another_hasher_stops() {
    let config = "<?php\n\nuse Spatie\\ResponseCache\\Hasher\\DefaultHasher;\n\nreturn [\n    'enabled' => true,\n    'hasher' => App\\Hasher::class,\n];\n";
    let Some(dir) = site("cache-hasher", |root| {
        fs::create_dir_all(root.join("config")).expect("mkdir");
        fs::write(root.join("config/responsecache.php"), config).expect("write");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/config/responsecache.php:7:17: the response cache converts only with the package's own profile, hasher, serializer and token replacer (P2R-772)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-702: an API app stops on a config file of Laravel's own name, even in the form of
/// literals; a site reads it by P2R-750.
#[test]
fn an_api_config_file_of_laravels_name_stops() {
    let dir = app("laravel-config-api", |root| {
        fs::write(
            root.join("config/session.php"),
            "<?php\n\nreturn [\n    'lifetime' => 1,\n];\n",
        )
        .expect("write");
    });
    stops(
        &dir,
        "app/config/session.php:1:1: Laravel reads config/session.php itself, which a converted app does not read yet (P2R-702)\n",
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
    // CI gives each PHP version its own `CARGO_TARGET_DIR`; the app crates build there
    // too, so the jobs of two versions on one runner never clean each other's build.
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"),
            PathBuf::from,
        )
        .join("app-crates");
    for command in [["clean", "--package=app"], ["test", "--quiet"]] {
        // Without debug info, which no test reads, the app crates take a third of the disk.
        let run = Command::new("cargo")
            .env("RUSTFLAGS", "-D warnings")
            .env("CARGO_PROFILE_DEV_DEBUG", "false")
            .args(command)
            .arg("--manifest-path")
            .arg(dir.join("out/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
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
            ("Cache-Control", b"no-cache, private".to_vec()),
            ("Content-Type", b"application/json".to_vec()),
        ]
    );
    assert!(controller.map(7, "a", Some(3)).body.ends_with(r#""hours":3}"#));
    let created = controller.created();
    assert_eq!((created.status, created.body.as_str()), (201, r#"{"id":7}"#));
}

/// P2R-711: the route's index gives its controller method's answer.
#[test]
fn a_route_dispatches_to_its_controller() {
    let request = app::php2rust::http::Request::new("POST", "/api/literal", "", b"");
    let answer = app::php2rust::routes::dispatch(0, &request, &[]);
    assert_eq!((answer.status, answer.body.as_str()), (201, r#"{"id":7}"#));
    assert_eq!(app::php2rust::routes::ROUTES[0].3, "created");
}
"##;

/// P2R-712: the binary `app` serves the literal app over a socket, as the harness runs
/// `php -S`.
const SERVER_TEST: &str = r##"use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};

/// The whole answer to `request`, sent on a new connection to `port`.
fn send(port: u16, request: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    answer
}

fn has(answer: &[u8], text: &[u8]) -> bool {
    answer.windows(text.len()).any(|window| window.eq_ignore_ascii_case(text))
}

#[test]
fn the_server_answers_as_the_app_does() {
    let app = env!("CARGO_BIN_EXE_app");
    let alone = Command::new(app).env_remove("DB_DATABASE").output().unwrap();
    assert_eq!(alone.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&alone.stderr).lines().count(), 1);
    let path = std::env::temp_dir().join(format!("php2rust-server-{}.sqlite", std::process::id()));
    std::fs::write(&path, b"").unwrap();
    let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let mut server = Command::new(app)
        .arg(format!("127.0.0.1:{port}"))
        .env("DB_DATABASE", &path)
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let up = (0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    assert!(up, "the server did not listen");
    let created = send(port, b"POST /api/literal HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\n{}");
    assert!(created.starts_with(b"HTTP/1.1 201 Created\r\n"), "{}", String::from_utf8_lossy(&created));
    assert!(created.ends_with(b"\r\n\r\n{\"id\":7}"));
    for header in [&b"\r\nconnection: close\r\n"[..], b"\r\naccess-control-allow-origin: *\r\n", b"\r\ncontent-type: application/json\r\n"] {
        assert!(has(&created, header), "{}", String::from_utf8_lossy(&created));
    }
    let missing = send(port, b"GET /api/none HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(missing.starts_with(b"HTTP/1.1 404 Not Found\r\n"));
    assert!(missing.ends_with(b"\r\n\r\n{\n    \"message\": \"The route api/none could not be found.\"\n}"));
    let preflight = send(port, b"OPTIONS /api/literal HTTP/1.1\r\nHost: x\r\nAccess-Control-Request-Method: post\r\nAccess-Control-Request-Headers: X-\xe9\r\n\r\n");
    assert!(preflight.starts_with(b"HTTP/1.1 204 No Content\r\n"));
    assert!(has(&preflight, b"\r\naccess-control-allow-headers: X-\xe9\r\n"), "{}", String::from_utf8_lossy(&preflight));
    let head = send(port, b"HEAD /api/none HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(head.starts_with(b"HTTP/1.1 404 Not Found\r\n"));
    assert!(head.ends_with(b"\r\n\r\n"), "{}", String::from_utf8_lossy(&head));
    server.kill().unwrap();
    let _ = server.wait();
    let _ = std::fs::remove_file(&path);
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
                "app/routes/api.php:{line}:{}: this route converts only to a public method of a class of the app that takes an optional Request and a model for each path parameter and returns JsonResponse (P2R-711)",
                column + array
            )
        })
        .collect();
    expected.insert(
        0,
        format!(
            "app/bootstrap/app.php:{}: a middleware converts only as a class of the app (P2R-717)",
            at(bootstrap, "AddAppHeader::class")
        ),
    );
    assert_eq!(stderr.lines().collect::<Vec<_>>(), expected, "{stderr}");
    assert!(!dir.join("out").exists(), "a crate was written");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// A controller that reads its request through the typed reads of P2R-708.
const ECHO: &str = "<?php

declare(strict_types=1);

namespace App\\Http\\Controllers;

use Illuminate\\Http\\JsonResponse;
use Illuminate\\Http\\Request;

final class LiteralController
{
    public function echo(Request $request): JsonResponse
    {
        return new JsonResponse(['has' => $request->has('name'), 'name' => $request->string('name')->toString(), 'on' => $request->boolean('on')]);
    }
}
";

const ECHO_ROUTES: &str = "<?php

declare(strict_types=1);

use App\\Http\\Controllers\\LiteralController;
use Illuminate\\Support\\Facades\\Route;

Route::post('/echo', [LiteralController::class, 'echo']);
";

/// The answers PHP 8.3 to 8.6 gave on a copy of the demo app with this controller (P2R-713).
const ECHO_TEST: &str = r##"use app::php2rust::http::handle;
use app::php2rust::routes::{ROUTES, dispatch};

fn answer(content_type: &str, query: &str, body: &[u8]) -> String {
    let headers = vec![("content-type".to_owned(), content_type.as_bytes().to_vec())];
    let target = format!("/api/echo{query}");
    let answer = handle(&ROUTES, dispatch, "POST", &target, &headers, Some(body));
    format!("{} {}", answer.status, answer.body)
}

#[test]
fn a_request_reaches_its_controller() {
    let json = "application/json";
    assert_eq!(answer(json, "", br#"{"name":" a ","on":"yes"}"#), r#"200 {"has":true,"name":"a","on":true}"#);
    assert_eq!(answer(json, "", b"{}"), r#"200 {"has":false,"name":"","on":false}"#);
    let form = "application/x-www-form-urlencoded";
    assert_eq!(answer(form, "", b"name=%20b%20&on=1"), r#"200 {"has":true,"name":"b","on":true}"#);
    assert_eq!(answer("text/plain", "?name=q&on=on", b""), r#"200 {"has":true,"name":"q","on":true}"#);
    assert_eq!(answer(json, "", br#"{"name":null,"on":false}"#), r#"200 {"has":true,"name":"","on":false}"#);
    assert_eq!(answer(json, "", br#"{"name":["x"]}"#), "500 {\n    \"message\": \"Server Error\"\n}");
}
"##;

/// P2R-713: a controller method that takes the request gets the server's request.
#[test]
fn a_request_parameter_converts() {
    let Some(vendor) = demo_vendor("Request") else {
        return;
    };
    let dir = served("request", ECHO, ECHO_ROUTES);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/echo.rs"), ECHO_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-713: a read outside the typed reads stops at its call.
#[test]
fn a_request_read_outside_its_form_stops() {
    let Some(vendor) = demo_vendor("Request stop") else {
        return;
    };
    let controller = ECHO.replace(
        "'on' => $request->boolean('on')]);\n    }\n",
        "'n' => $request->integer('n')]);\n    }\n\n    public function input(Request $request): JsonResponse\n    {\n        return new JsonResponse(['all' => $request->input('name')]);\n    }\n",
    );
    let dir = served("request-stop", &controller, ECHO_ROUTES);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let file = "app/app/Http/Controllers/LiteralController.php";
    let expected = [
        format!(
            "{file}:{}: integer() converts only on a key that a rule of a form request validates (P2R-713)",
            at(&controller, "$request->integer")
        ),
        format!(
            "{file}:{}: a request is read only through has(), string()->toString() and boolean() (P2R-713)",
            at(&controller, "$request->input")
        ),
    ];
    assert_eq!(stderr.lines().collect::<Vec<_>>(), expected, "{stderr}");
    assert!(!dir.join("out").exists(), "a crate was written");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// A controller whose route binds a model by the id in its path (P2R-714).
const BOUND: &str = "<?php

declare(strict_types=1);

namespace App\\Http\\Controllers;

use App\\Models\\Project;
use Illuminate\\Http\\JsonResponse;

final class LiteralController
{
    public function show(Project $project): JsonResponse
    {
        return new JsonResponse(['id' => $project->id, 'name' => $project->name]);
    }
}
";

const BOUND_ROUTES: &str = "<?php

declare(strict_types=1);

use App\\Http\\Controllers\\LiteralController;
use Illuminate\\Support\\Facades\\Route;

Route::get('/projects/{project}', [LiteralController::class, 'show']);
";

/// The texts PHP 8.3 to 8.6 found or missed on the demo app with one project (P2R-714).
const BOUND_TEST: &str = r##"use app::php2rust::http::handle;
use app::php2rust::routes::{ROUTES, dispatch};

#[test]
fn a_route_binds_its_model_as_laravel_does() {
    let path = std::env::temp_dir().join(format!("php2rust-bound-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let made = rusqlite::Connection::open(&path).unwrap();
    made.execute_batch(r#"create table "projects" ("id" integer primary key autoincrement not null, "name" varchar not null, "budget" integer not null); insert into "projects" ("name", "budget") values ('a', 5)"#).unwrap();
    drop(made);
    app::php2rust::database::open(path.to_str().unwrap()).unwrap();
    let answer = |key: &str| {
        let answer = handle(&ROUTES, dispatch, "GET", &format!("/api/projects/{key}"), &[], Some(b""));
        format!("{} {}", answer.status, answer.body)
    };
    for key in ["1", "1.0", "01", "+1", "%201", "1%20", "1e0", "1.", "%31", "1%00"] {
        assert_eq!(answer(key), r#"200 {"id":1,"name":"a"}"#, "{key}");
    }
    let missing = |shown: &str| format!("404 {{\n    \"message\": \"No query results for model [App\\\\Models\\\\Project] {shown}\"\n}}");
    for key in ["2", "0", "-1", "abc", "1.5", "0x1", "-0", "9223372036854775808", "1a", "true", ".1"] {
        assert_eq!(answer(key), missing(key), "{key}");
    }
    assert_eq!(answer("%C3%A9"), missing("\\u00e9"));
    assert_eq!(answer("%00"), missing("\\u0000"));
    let _ = std::fs::remove_file(&path);
}
"##;

/// The bound app with `routes`, its model and the demo's projects migration.
fn bound_app(test: &str, routes: &str) -> PathBuf {
    let dir = served(test, BOUND, routes);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let migration = "database/migrations/2025_01_01_000001_create_projects_table.php";
    let source = root.join("tests/differential/apps/demo").join(migration);
    let model = dir.join("app/app/Models/Project.php");
    fs::create_dir_all(model.parent().expect("a parent")).expect("mkdir");
    fs::write(model, PROJECT).expect("write");
    let target = dir.join("app").join(migration);
    fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
    fs::copy(source, target).expect("copy");
    dir
}

/// P2R-714: a path parameter whose name is not the controller's parameter stops.
#[test]
fn a_route_parameter_of_another_name_stops() {
    let Some(vendor) = demo_vendor("binding stop") else {
        return;
    };
    let routes = BOUND_ROUTES.replace("{project}", "{id}");
    let dir = bound_app("bound-stop", &routes);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let route = "Route::get('/projects/{id}', [";
    let (line, column) = at(&routes, route)
        .split_once(':')
        .map(|(line, column)| (line.to_owned(), column.parse::<usize>().expect("a column")))
        .expect("a line and a column");
    assert_eq!(
        stderr,
        format!(
            "app/routes/api.php:{line}:{}: this route converts only to a public method of a class of the app that takes an optional Request and a model for each path parameter and returns JsonResponse (P2R-711)\n",
            column + route.len() - 1
        )
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-714: a route does not bind a SoftDeletes model, whose binding skips deleted rows.
#[test]
fn a_route_does_not_bind_a_soft_deleted_model() {
    let Some(vendor) = demo_vendor("soft deletes") else {
        return;
    };
    let dir = bound_app("bound-soft", BOUND_ROUTES);
    let model = PROJECT.replace(
        "{\n    protected",
        "{\n    use \\Illuminate\\Database\\Eloquent\\SoftDeletes;\n\n    protected",
    );
    fs::write(dir.join("app/app/Models/Project.php"), model).expect("write");
    replace(
        &dir.join("app"),
        "database/migrations/2025_01_01_000001_create_projects_table.php",
        "$table->integer('budget');",
        "$table->integer('budget');\n            $table->softDeletes();",
    );
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.starts_with("app/routes/api.php:") && stderr.contains("(P2R-711)\n"),
        "{stderr}"
    );
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-714: a route's path parameter binds the controller's model.
#[test]
fn a_route_binds_its_model() {
    let Some(vendor) = demo_vendor("binding") else {
        return;
    };
    let dir = bound_app("bound", BOUND_ROUTES);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/bound.rs"), BOUND_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// A controller that takes the demo's form request (P2R-715).
const FORMED: &str = "<?php

declare(strict_types=1);

namespace App\\Http\\Controllers;

use App\\Http\\Requests\\StoreProjectRequest;
use Illuminate\\Http\\JsonResponse;

final class LiteralController
{
    public function store(StoreProjectRequest $request): JsonResponse
    {
        return new JsonResponse(['name' => $request->string('name')->toString(), 'budget' => $request->integer('budget')], 201);
    }
}
";

const FORMED_ROUTES: &str = "<?php

declare(strict_types=1);

use App\\Http\\Controllers\\LiteralController;
use Illuminate\\Support\\Facades\\Route;

Route::post('/projects', [LiteralController::class, 'store']);
";

/// The answers of the demo's form request under PHP 8.3 to 8.6 (P2R-715).
const FORMED_TEST: &str = r##"use app::php2rust::http::handle;
use app::php2rust::routes::{ROUTES, dispatch};

fn answer(body: &str) -> String {
    let headers = vec![("Content-Type".to_owned(), b"application/json".to_vec())];
    let answer = handle(&ROUTES, dispatch, "POST", "/api/projects", &headers, Some(body.as_bytes()));
    format!("{} {}", answer.status, answer.body)
}

#[test]
fn a_form_request_validates_before_the_controller() {
    assert_eq!(answer(r#"{"name":" a ","budget":"+5"}"#), r#"201 {"name":"a","budget":5}"#);
    assert_eq!(answer(r#"{"name":"a","budget":1e3}"#), r#"201 {"name":"a","budget":1000}"#);
    assert_eq!(answer(r#"{"name":"a","budget":true}"#), r#"201 {"name":"a","budget":1}"#);
    assert_eq!(
        answer("{}"),
        r#"422 {"message":"The name field is required. (and 1 more error)","errors":{"name":["The name field is required."],"budget":["The budget field is required."]}}"#
    );
    assert_eq!(
        answer(r#"{"name":"a","budget":"-1e3"}"#),
        r#"422 {"message":"The budget field must be an integer. (and 1 more error)","errors":{"budget":["The budget field must be an integer.","The budget field must be at least 0."]}}"#
    );
}
"##;

/// The demo app's `StoreProjectRequest`, written into `dir`'s app with `change` applied.
fn form_request(dir: &Path, change: impl Fn(String) -> String) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = "app/Http/Requests/StoreProjectRequest.php";
    let source = fs::read_to_string(root.join("tests/differential/apps/demo").join(path))
        .expect("the demo's form request");
    let target = dir.join("app").join(path);
    fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
    fs::write(target, change(source)).expect("write");
}

/// P2R-715: a form request validates the request before its controller runs.
#[test]
fn a_form_request_converts() {
    let Some(vendor) = demo_vendor("form request") else {
        return;
    };
    let dir = served("formed", FORMED, FORMED_ROUTES);
    form_request(&dir, |source| source);
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/formed.rs"), FORMED_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-715: a rule outside the closed list stops, and so does `new` of a form request.
#[test]
fn a_form_request_outside_its_form_stops() {
    let Some(vendor) = demo_vendor("form request stop") else {
        return;
    };
    let controller = FORMED.replace(
        "    }\n}\n",
        "    }\n\n    public function made(): JsonResponse\n    {\n        return new JsonResponse(['made' => (new StoreProjectRequest())->has('x')]);\n    }\n}\n",
    );
    let dir = served("formed-stop", &controller, FORMED_ROUTES);
    form_request(&dir, |source| source.replace("'max:40'", "'email'"));
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let request = fs::read_to_string(dir.join("app/app/Http/Requests/StoreProjectRequest.php"))
        .expect("the form request");
    // With its rules refused, the form request validates no `integer` key.
    let expected = [
        format!(
            "app/app/Http/Controllers/LiteralController.php:{}: integer() converts only on a key that a rule of a form request validates (P2R-713)",
            at(&controller, "$request->integer")
        ),
        format!(
            "app/app/Http/Controllers/LiteralController.php:{}: a form request is used only as the type of a controller's parameter (P2R-715)",
            at(&controller, "new StoreProjectRequest")
        ),
        format!(
            "app/app/Http/Requests/StoreProjectRequest.php:{}: a form request converts only as one public rules() that returns an array of string keys and lists of the rules required, nullable, string, integer, min and max (P2R-715)",
            at(&request, "'email'")
        ),
    ];
    assert_eq!(stderr.lines().collect::<Vec<_>>(), expected, "{stderr}");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The headers the demo's middleware sent under PHP 8.3 to 8.6, with each `DEMO_NAME`
/// (P2R-716, P2R-717).
const PIPED_TEST: &str = r##"use app::php2rust::http::{Response, handle};
use app::php2rust::routes::{ROUTES, dispatch};

fn sent(method: &str, target: &str) -> Response {
    handle(&ROUTES, dispatch, method, target, &[], Some(b""))
}

fn named(answer: &Response, name: &str) -> Option<Vec<u8>> {
    answer.headers.iter().find(|(key, _)| *key == name).map(|(_, value)| value.clone())
}

#[test]
fn the_middleware_sets_its_header_as_laravel_does() {
    // SAFETY: this test alone reads and writes the variable, on one thread.
    unsafe { std::env::remove_var("DEMO_NAME") };
    let created = sent("POST", "/api/literal");
    assert_eq!((created.status, created.body.as_str()), (201, r#"{"id":7}"#));
    let order: Vec<&str> = created.headers.iter().map(|(name, _)| *name).collect();
    assert_eq!(order, ["Cache-Control", "Content-Type", "X-Demo-App", "Access-Control-Allow-Origin"]);
    assert_eq!(named(&created, "X-Demo-App"), Some(b"demo".to_vec()));
    for (method, target) in [("GET", "/api/none"), ("DELETE", "/api/literal"), ("OPTIONS", "/api/literal")] {
        assert_eq!(named(&sent(method, target), "X-Demo-App"), None, "{method} {target}");
    }
    for (value, header) in [
        ("", ""),
        ("x y", "x y"),
        ("true", "1"),
        ("(TRUE)", "1"),
        ("(False)", ""),
        ("null", ""),
        ("empty", ""),
        ("\"quoted\"", "quoted"),
        ("'single'", "single"),
        ("\"half", "\"half"),
        ("  pad  ", "  pad"),
        ("\u{e9}", "\u{e9}"),
        ("\"\"", ""),
    ] {
        // SAFETY: as above.
        unsafe { std::env::set_var("DEMO_NAME", value) };
        let answer = sent("POST", "/api/literal");
        assert_eq!(named(&answer, "X-Demo-App"), Some(header.as_bytes().to_vec()), "{value:?}");
    }
    // The other entries of the config file, as `(string)` writes them.
    // SAFETY: as above.
    unsafe { std::env::remove_var("DEMO_BARE") };
    let text = app::php2rust::config::text;
    let entries = [text("demo.size"), text("demo.open"), text("demo.note"), text("demo.plain"), text("demo.bare")];
    assert_eq!(entries, ["3", "1", "", "text", ""]);
}
"##;

/// P2R-716, P2R-717: the demo's middleware sends its config value on the answers that pass
/// Laravel's pipeline.
#[test]
fn a_middleware_converts() {
    let Some(vendor) = demo_vendor("middleware") else {
        return;
    };
    let dir = served("piped", LITERAL, LITERAL_ROUTES);
    fs::write(dir.join("app/bootstrap/app.php"), BOOTSTRAP).expect("write");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = "app/Http/Middleware/AddAppHeader.php";
    let target = dir.join("app").join(path);
    fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
    fs::copy(root.join("tests/differential/apps/demo").join(path), target).expect("copy");
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/piped.rs"), PIPED_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-716, P2R-717: a header value outside the form, and a config key that no config file
/// gives, stop.
#[test]
fn a_middleware_outside_its_form_stops() {
    let Some(vendor) = demo_vendor("middleware stop") else {
        return;
    };
    let controller = LITERAL.replace(
        "return new JsonResponse(['id' => 7], 201);",
        "return new JsonResponse(['id' => (string) config('demo.missing')], 201);",
    );
    let dir = served("piped-stop", &controller, LITERAL_ROUTES);
    fs::write(dir.join("app/bootstrap/app.php"), BOOTSTRAP).expect("write");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = "app/Http/Middleware/AddAppHeader.php";
    let middleware = fs::read_to_string(root.join("tests/differential/apps/demo").join(path))
        .expect("the demo's middleware")
        .replace("(string) config('demo.name')", "config('demo.name')");
    let target = dir.join("app").join(path);
    fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
    fs::write(target, &middleware).expect("write");
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let expected = [
        format!(
            "app/app/Http/Controllers/LiteralController.php:{}: config() converts only as (string) config('<file>.<key>') of a key of a config file (P2R-716)",
            at(&controller, "config('demo.missing')")
        ),
        format!(
            "app/app/Http/Middleware/AddAppHeader.php:{}: a middleware converts only as handle() that sets headers on the answer of $next (P2R-717)",
            at(&middleware, "$response->headers")
        ),
    ];
    assert_eq!(stderr.lines().collect::<Vec<_>>(), expected, "{stderr}");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The demo's task routes, which create a task through its project and write and save it.
const TASK_ROUTES: &str = "<?php

declare(strict_types=1);

use App\\Http\\Controllers\\TaskController;
use Illuminate\\Support\\Facades\\Route;

Route::post('/projects/{project}/tasks', [TaskController::class, 'store']);
Route::patch('/tasks/{task}', [TaskController::class, 'update']);
";

/// The answers and rows PHP 8.3 to 8.6 gave for these requests on the demo app (P2R-718).
const TASK_TEST: &str = r##"use app::php2rust::http::handle;
use app::php2rust::routes::{ROUTES, dispatch};

#[test]
fn tasks_are_created_written_and_saved_as_laravel_does() {
    let path = std::env::temp_dir().join(format!("php2rust-tasks-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let made = rusqlite::Connection::open(&path).unwrap();
    made.execute_batch(r#"create table "projects" ("id" integer primary key autoincrement not null, "name" varchar not null, "budget" integer not null); create table "tasks" ("id" integer primary key autoincrement not null, "project_id" integer not null, "title" varchar not null, "done" tinyint(1) not null, "hours" integer); insert into "projects" ("name", "budget") values ('a', 1)"#).unwrap();
    drop(made);
    app::php2rust::database::open(path.to_str().unwrap()).unwrap();
    let send = |method: &str, target: &str, body: &str| {
        let headers = vec![("Content-Type".to_owned(), b"application/json".to_vec())];
        let answer = handle(&ROUTES, dispatch, method, target, &headers, Some(body.as_bytes()));
        format!("{} {}", answer.status, answer.body)
    };
    let task = |body: &str| format!("200 {body}");
    assert_eq!(send("POST", "/api/projects/1/tasks", r#"{"title":" t ","hours":"3"}"#), r#"201 {"id":1,"title":"t","done":false}"#);
    assert_eq!(send("POST", "/api/projects/1/tasks", r#"{"title":"u","hours":null}"#), r#"201 {"id":2,"title":"u","done":false}"#);
    assert_eq!(
        send("POST", "/api/projects/1/tasks", r#"{"hours":0}"#),
        r#"422 {"message":"The title field is required. (and 1 more error)","errors":{"title":["The title field is required."],"hours":["The hours field must be at least 1."]}}"#
    );
    assert_eq!(
        send("POST", "/api/projects/9/tasks", r#"{"hours":0}"#),
        "404 {\n    \"message\": \"No query results for model [App\\\\Models\\\\Project] 9\"\n}"
    );
    assert_eq!(send("PATCH", "/api/tasks/1", r#"{"done":true}"#), task(r#"{"id":1,"title":"t","done":true}"#));
    assert_eq!(send("PATCH", "/api/tasks/1", r#"{"title":" y "}"#), task(r#"{"id":1,"title":"y","done":true}"#));
    assert_eq!(send("PATCH", "/api/tasks/1", "{}"), task(r#"{"id":1,"title":"y","done":true}"#));
    assert_eq!(send("PATCH", "/api/tasks/1", r#"{"done":"no"}"#), task(r#"{"id":1,"title":"y","done":false}"#));
    assert_eq!(send("PATCH", "/api/tasks/2", r#"{"done":"yes","title":"w"}"#), task(r#"{"id":2,"title":"w","done":true}"#));
    assert_eq!(send("PATCH", "/api/tasks/2", r#"{"title":null}"#), task(r#"{"id":2,"title":"","done":true}"#));
    assert_eq!(send("PATCH", "/api/tasks/2", r#"{"title":["x"]}"#), "500 {\n    \"message\": \"Server Error\"\n}");
    assert_eq!(
        send("PATCH", "/api/tasks/9", "{}"),
        "404 {\n    \"message\": \"No query results for model [App\\\\Models\\\\Task] 9\"\n}"
    );
    let read = rusqlite::Connection::open(&path).unwrap();
    let mut rows = read.prepare(r#"select "id", "project_id", "title", "done", "hours" from "tasks""#).unwrap();
    let rows: Vec<(i64, i64, String, i64, Option<i64>)> = rows
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(rows, [(1, 1, "y".to_owned(), 0, Some(3)), (2, 1, String::new(), 1, None)]);
    let _ = std::fs::remove_file(&path);
}
"##;

/// P2R-718: the demo's task routes create a task through its project's relation, write its
/// attributes and save it.
#[test]
fn a_model_is_created_written_and_saved() {
    let Some(vendor) = demo_vendor("model writes") else {
        return;
    };
    let dir = app("tasks", |app| {
        let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/demo");
        for path in [
            "app/Models/Project.php",
            "app/Models/Task.php",
            "app/Http/Requests/StoreTaskRequest.php",
            "app/Http/Controllers/TaskController.php",
            "database/migrations/2025_01_01_000001_create_projects_table.php",
            "database/migrations/2025_01_01_000002_create_tasks_table.php",
        ] {
            let target = app.join(path);
            fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
            fs::copy(demo.join(path), target).expect("copy");
        }
        fs::write(app.join("routes/api.php"), TASK_ROUTES).expect("write");
        fs::write(app.join("bootstrap/app.php"), plain_bootstrap()).expect("write");
        fs::remove_file(app.join("app/Support/Sums.php")).expect("rm");
    });
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/tasks.rs"), TASK_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-718: a relation's create that names the key the relation sets stops.
#[test]
fn a_relation_create_with_its_key_stops() {
    let Some(vendor) = demo_vendor("relation create stop") else {
        return;
    };
    let dir = app("tasks-stop", |app| {
        let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/demo");
        for path in [
            "app/Models/Project.php",
            "app/Models/Task.php",
            "app/Http/Requests/StoreTaskRequest.php",
            "app/Http/Controllers/TaskController.php",
            "database/migrations/2025_01_01_000001_create_projects_table.php",
            "database/migrations/2025_01_01_000002_create_tasks_table.php",
        ] {
            let target = app.join(path);
            fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
            fs::copy(demo.join(path), target).expect("copy");
        }
        replace(
            app,
            "app/Http/Controllers/TaskController.php",
            "'done' => false,",
            "'done' => false,\n            'project_id' => 1,",
        );
        fs::write(app.join("routes/api.php"), TASK_ROUTES).expect("write");
        fs::write(app.join("bootstrap/app.php"), plain_bootstrap()).expect("write");
        fs::remove_file(app.join("app/Support/Sums.php")).expect("rm");
    });
    let include = vendor.to_str().expect("UTF-8");
    let out = php2rust(&dir, &["app", "-o", "out", "--include", include]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let controller = fs::read_to_string(dir.join("app/app/Http/Controllers/TaskController.php"))
        .expect("the controller");
    assert_eq!(
        stderr,
        format!(
            "app/app/Http/Controllers/TaskController.php:{}: the relation sets the key project_id from its parent, so create cannot name it (P2R-718)\n",
            at(&controller, "'project_id' => 1")
        )
    );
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
    fs::write(dir.join("out/tests/server.rs"), SERVER_TEST).expect("write");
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

/// The answers PHP 8.3 to 8.6 gave on the demo app for these requests (P2R-719).
const DEMO_TEST: &str = r##"use app::php2rust::http::handle;
use app::php2rust::routes::{ROUTES, dispatch};

#[test]
fn the_demo_app_answers_as_laravel_does() {
    let path = std::env::temp_dir().join(format!("php2rust-demo-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let made = rusqlite::Connection::open(&path).unwrap();
    made.execute_batch(r#"create table "projects" ("id" integer primary key autoincrement not null, "name" varchar not null, "budget" integer not null); create table "tasks" ("id" integer primary key autoincrement not null, "project_id" integer not null, "title" varchar not null, "done" tinyint(1) not null, "hours" integer)"#).unwrap();
    drop(made);
    app::php2rust::database::open(path.to_str().unwrap()).unwrap();
    let send = |method: &str, target: &str, body: &str| {
        let headers = vec![("Content-Type".to_owned(), b"application/json".to_vec())];
        let answer = handle(&ROUTES, dispatch, method, target, &headers, Some(body.as_bytes()));
        let demo = answer.headers.iter().any(|(name, value)| *name == "X-Demo-App" && value == b"demo");
        assert!(demo, "{method} {target}: {answer:?}");
        format!("{} {}", answer.status, answer.body)
    };
    assert_eq!(send("GET", "/api/projects", ""), r#"200 {"data":[]}"#);
    assert_eq!(send("POST", "/api/projects", r#"{"name":"a","budget":1}"#), r#"201 {"data":{"id":1,"name":"a","budget":1,"open_tasks":0}}"#);
    let escaped = format!("{}u00e9", '\\');
    assert_eq!(
        send("POST", "/api/projects", "{\"name\":\"b/\u{e9}\",\"budget\":2}"),
        format!(r#"201 {{"data":{{"id":2,"name":"b\/{escaped}","budget":2,"open_tasks":0}}}}"#)
    );
    for body in [r#"{"title":" t ","hours":"3"}"#, r#"{"title":"u","hours":null}"#, r#"{"title":"v"}"#] {
        assert!(send("POST", "/api/projects/1/tasks", body).starts_with("201 "), "{body}");
    }
    assert_eq!(send("GET", "/api/projects/1", ""), r#"200 {"data":{"id":1,"name":"a","budget":1,"open_tasks":3}}"#);
    assert_eq!(send("PATCH", "/api/tasks/1", r#"{"done":true}"#), r#"200 {"id":1,"title":"t","done":true}"#);
    assert_eq!(
        send("GET", "/api/projects", ""),
        format!(r#"200 {{"data":[{{"id":1,"name":"a","budget":1,"open_tasks":2}},{{"id":2,"name":"b\/{escaped}","budget":2,"open_tasks":0}}]}}"#)
    );
    let _ = std::fs::remove_file(&path);
}
"##;

/// P2R-719: the demo app converts whole, and its crate answers as the PHP app did.
#[test]
fn the_demo_app_converts_whole() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps");
    if !root.join("demo/vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-apps-whole-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let run = Command::new(env!("CARGO_BIN_EXE_php2rust"))
        .arg("demo")
        .arg("-o")
        .arg(dir.join("out"))
        .current_dir(&root)
        .output()
        .expect("the php2rust binary runs");
    assert_eq!(
        (
            run.status.code(),
            String::from_utf8_lossy(&run.stderr).as_ref()
        ),
        (Some(0), "")
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/demo.rs"), DEMO_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-719: a resource of a created model without its status, and orderBy of a column that
/// is not unique, stop.
#[test]
fn a_resource_outside_its_form_stops() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps");
    if !root.join("demo/vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-apps-resource-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("demo")).expect("mkdir");
    // The app's own files, with its installed `vendor/` linked.
    for part in [
        "app",
        "bootstrap",
        "config",
        "database",
        "public",
        "routes",
        "artisan",
    ] {
        let copied = Command::new("cp")
            .arg("-R")
            .arg(root.join("demo").join(part))
            .arg(dir.join("demo"))
            .status()
            .is_ok_and(|status| status.success());
        assert!(copied, "copy {part}");
    }
    std::os::unix::fs::symlink(root.join("demo/vendor"), dir.join("demo/vendor"))
        .expect("link vendor");
    let path = "demo/app/Http/Controllers/ProjectController.php";
    let controller = fs::read_to_string(dir.join(path))
        .expect("the controller")
        .replace("orderBy('id')", "orderBy('missing')")
        .replace(
            "return (new ProjectResource($project))->response()->setStatusCode(201);",
            "return new ProjectResource($project);",
        );
    fs::write(dir.join(path), &controller).expect("write");
    let run = Command::new(env!("CARGO_BIN_EXE_php2rust"))
        .args(["demo", "-o", "out"])
        .current_dir(&dir)
        .output()
        .expect("the php2rust binary runs");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{stderr}");
    let expected = [
        format!(
            "{path}:{}: orderBy and orderByDesc convert only of a field of the struct, before get() (P2R-719, P2R-793)",
            at(&controller, "Project::query()->orderBy")
        ),
        format!(
            "{path}:{}: a JSON resource is used only as R::collection(..), (new R(..))->response()->setStatusCode(..) or the return of new R(..) of a bound model (P2R-719)",
            at(&controller, "new ProjectResource($project);")
        ),
    ];
    assert_eq!(stderr.lines().collect::<Vec<_>>(), expected, "{stderr}");
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The demo app's five read files give no stop line (ADR 0015).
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

const SITE_BOOTSTRAP: &str = "<?php

use Illuminate\\Foundation\\Application;
use Illuminate\\Foundation\\Configuration\\Exceptions;
use Illuminate\\Foundation\\Configuration\\Middleware;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(
        web: __DIR__ . '/../routes/web.php',
        commands: __DIR__ . '/../routes/console.php',
        health: '/up',
    )
    ->withMiddleware(function (Middleware $middleware): void {
        //
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        //
    })->create();
";

const SITE_WEB: &str = "<?php

use Illuminate\\Support\\Facades\\Route;

Route::permanentRedirect('/blog', '/posts');
Route::get('/old/{any?}', static fn() => response('', 410))->where('any', '.*');
";

/// The files of Laravel and Symfony that a site app's views come from (P2R-727), and
/// Laravel's own config files that the server evaluates (P2R-751, P2R-910).
const SITE_VENDOR: [&str; 10] = [
    "vendor/laravel/framework/config/app.php",
    "vendor/laravel/framework/config/session.php",
    "vendor/laravel/framework/config/logging.php",
    "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/views/404.blade.php",
    "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/views/419.blade.php",
    "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/views/500.blade.php",
    "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/views/minimal.blade.php",
    "vendor/laravel/framework/src/Illuminate/Foundation/resources/health-up.blade.php",
    "vendor/symfony/error-handler/Resources/views/error.html.php",
    "vendor/symfony/error-handler/Resources/assets/css/error.css",
];

/// A new directory holding a site app named `app` in the closed forms of P2R-720 and
/// P2R-721, with the framework files of its views copied from the site demo app, changed by
/// `change`; `None` when the site demo app has no `vendor/`.
fn site(test: &str, change: impl Fn(&Path)) -> Option<PathBuf> {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            b"skipped a site app test: run composer install in tests/differential/apps/site (P2R-720)\n",
        );
        return None;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-sites-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let root = dir.join("app");
    let console = fs::read_to_string(demo.join("routes/console.php")).expect("console.php");
    let index = fs::read_to_string(demo.join("public/index.php")).expect("index.php");
    for (path, text) in [
        ("artisan", "#!/usr/bin/env php\n".to_owned()),
        ("bootstrap/app.php", SITE_BOOTSTRAP.to_owned()),
        ("public/index.php", index),
        ("routes/web.php", SITE_WEB.to_owned()),
        ("routes/console.php", console),
        ("database/migrations/.keep", String::new()),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, text).expect("write");
    }
    for path in SITE_VENDOR {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::copy(demo.join(path), file).expect("copy a vendor file");
    }
    change(&root);
    Some(dir)
}

/// P2R-720 to P2R-727: a site app of redirects and 410 routes converts to a crate with the
/// web group, the views and its own server.
#[test]
fn a_site_app_in_the_closed_forms_converts() {
    let Some(dir) = site("converts", |_| {}) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(0), "")
    );
    let routes = fs::read_to_string(dir.join("out/php2rust/routes.rs")).expect("routes.rs");
    assert!(routes.contains("\"(?s)^/up$\""), "{routes}");
    assert!(routes.contains("\"(?s)^/old(?:/.*)?$\""), "{routes}");
    assert!(routes.contains("Action::Redirect(\"/posts\")"), "{routes}");
    for module in ["web.rs", "views.rs", "main.rs"] {
        assert!(dir.join("out/php2rust").join(module).is_file(), "{module}");
    }
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test of `the_query_string_normalises_as_symfony_does`: each line of
/// `queries.txt` is a query string in hex, and the same line of `expected.txt` what
/// Symfony's `normalizeQueryString` gives for it, in hex.
const QUERY_TEST: &str = r#"
#[test]
fn every_query_normalises_as_symfony_does() {
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let unhex = |text: &str| {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
            .collect::<Vec<u8>>()
    };
    let queries = std::fs::read_to_string("queries.txt").expect("queries.txt");
    let expected = std::fs::read_to_string("expected.txt").expect("expected.txt");
    let mut wrong = Vec::new();
    for (query, want) in queries.lines().zip(expected.lines()) {
        let query = unhex(query);
        let got = hex(app::php2rust::web::normalized_query(&query).as_bytes());
        if got != want {
            wrong.push(format!(
                "{:?}: Rust {:?}, PHP {:?}",
                String::from_utf8_lossy(&query),
                String::from_utf8_lossy(&unhex(&got)),
                String::from_utf8_lossy(&unhex(want))
            ));
        }
    }
    assert_eq!(queries.lines().count(), expected.lines().count());
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), queries.lines().count(), wrong[..wrong.len().min(20)].join("\n"));
}
"#;

/// The crate test of `a_host_is_refused_as_symfony_does`: each line of `hosts.txt` is a
/// `Host` value in hex, and the same line of `refused.txt` is `1` when Symfony's
/// `getHost()` refuses it and `0` when it does not, then `1` when PHP's `filter_var` reads
/// it as an address and `0` when it does not.
const HOST_TEST: &str = r#"
#[test]
fn every_host_is_refused_as_symfony_does() {
    let unhex = |text: &str| {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
            .collect::<Vec<u8>>()
    };
    let hosts = std::fs::read_to_string("hosts.txt").expect("hosts.txt");
    let refused = std::fs::read_to_string("refused.txt").expect("refused.txt");
    let wrong: Vec<String> = hosts
        .lines()
        .zip(refused.lines())
        .filter(|(host, php)| {
            let host = unhex(host);
            let flag = |value: bool| if value { '1' } else { '0' };
            let rust: String = [
                flag(app::php2rust::http::host_refused(&host)),
                flag(app::php2rust::http::filter_ip(&host)),
            ]
            .iter()
            .collect();
            rust != *php
        })
        .map(|(host, php)| format!("{:?}: PHP {php}", String::from_utf8_lossy(&unhex(host))))
        .collect();
    assert_eq!(hosts.lines().count(), refused.lines().count());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
}
"#;

/// P2R-712, P2R-744: the converted server refuses a `Host` exactly when Symfony's
/// `getHost()` does, and reads an address exactly when `filter_var($v, FILTER_VALIDATE_IP)`
/// does, over seeded hosts of letters, digits, brackets, dots, ports and other bytes,
/// checked against PHP.
#[test]
fn a_host_is_refused_as_symfony_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    let Some(dir) = site("host", |_| {}) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parts = [
        "a",
        "Z",
        "0",
        "9",
        "-",
        "_",
        ":",
        "]",
        "[",
        ".",
        "..",
        " ",
        "!",
        "%",
        "\u{e9}",
        ":80",
        ":8080",
        ":",
        "[::1]",
        "example",
        ".test",
        "\t",
        "1.2.3.4",
        "255",
        "256",
        "01",
        ".5",
        "[2001:db8::1]",
        "[::ffff:1.2.3.4]",
        "::",
        "ffff",
        "fffff",
        "[1:2:3:4:5:6:7:8]",
        "[1::2::3]",
        "1.2.3",
        "0.0.0.0",
    ];
    let mut state: u64 = 0x0000_0000_0b57_a11c;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let hosts: Vec<String> = (0..6000)
        .map(|_| (0..1 + next(5)).map(|_| parts[next(parts.len())]).collect())
        .collect();
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let lines: Vec<String> = hosts.iter().map(|host| hex(host.as_bytes())).collect();
    fs::write(dir.join("out/hosts.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { $request = Symfony\\Component\\HttpFoundation\\Request::create('/', 'GET', [], [], [], ['HTTP_HOST' => hex2bin($line)]); try { $request->getHost(); echo \"0\"; } catch (Symfony\\Component\\HttpFoundation\\Exception\\SuspiciousOperationException) { echo \"1\"; } echo filter_var(hex2bin($line), FILTER_VALIDATE_IP) !== false ? \"1\\n\" : \"0\\n\"; }";
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/hosts.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/refused.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/host.rs"), HOST_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test of `a_forwarded_request_reads_as_symfony_does`: each line of
/// `requests.txt` is a target and `name=value` headers, each in hex and split by spaces, and
/// the same line of `read.txt` what Laravel's request gives for it, in hex.
const ORIGIN_TEST: &str = r#"
#[test]
fn every_request_reads_as_symfony_does() {
    let unhex = |text: &str| {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
            .collect::<Vec<u8>>()
    };
    let requests = std::fs::read_to_string("requests.txt").expect("requests.txt");
    let read = std::fs::read_to_string("read.txt").expect("read.txt");
    let mut wrong = Vec::new();
    for (line, php) in requests.lines().zip(read.lines()) {
        let mut parts = line.split(' ');
        let target = String::from_utf8(unhex(parts.next().expect("target"))).expect("utf-8");
        let headers: Vec<(String, Vec<u8>)> = parts
            .map(|pair| {
                let (name, value) = pair.split_once('=').expect("name=value");
                (String::from_utf8(unhex(name)).expect("utf-8"), unhex(value))
            })
            .collect();
        let rust = app::php2rust::web::Origin::described(&headers, "127.0.0.1", &target, true);
        let php = String::from_utf8(unhex(php)).expect("utf-8");
        if rust != php {
            wrong.push(format!("{target} {headers:?}: Rust {rust:?}, PHP {php:?}"));
        }
    }
    assert_eq!(requests.lines().count(), read.lines().count());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
}
"#;

/// P2R-732: with every proxy trusted, the converted site reads the host, scheme, port,
/// client address and full URL of a request as Laravel's request does, over seeded
/// requests of `Host` and the `X-Forwarded-*` headers, checked against PHP.
#[test]
fn a_forwarded_request_reads_as_symfony_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    let Some(dir) = site("origin", |_| {}) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pools: [(&str, &[&str]); 6] = [
        (
            "Host",
            &[
                "127.0.0.1:8000",
                "example.test",
                "Example.TEST:8443",
                "[::1]:8080",
                "a.test:80",
                "bad_host!",
            ],
        ),
        (
            "X-Forwarded-Host",
            &[
                "",
                ", a.test",
                "www.example.test",
                "a.test:8443",
                "[::1]:9000",
                "a.test, b.test",
                "bad host",
                "a.test:0",
                "a.test:00",
            ],
        ),
        (
            "X-Forwarded-Port",
            &["", "0", "00", "8080", "abc", " 443 ", "-1"],
        ),
        (
            "X-Forwarded-Proto",
            &["", "https", "HTTPS", "on", "ssl", "1", "http, https", "off"],
        ),
        (
            "X-Forwarded-For",
            &[
                "",
                "1.2.3.4",
                "1.2.3.4:5678",
                "[2001:db8::1]:80, 9.9.9.9",
                "bad, 2.2.2.2",
                "[::1",
                "::1",
                "01.2.3.4, 5.6.7.8",
            ],
        ),
        ("X-Forwarded-Prefix", &["", "/sub", "/sub/", "/a/b/"]),
    ];
    let targets = ["/feed", "/feed/", "/", "/a/b?b=2&a", "/x%20y/?q=1"];
    let mut state: u64 = 0x0000_0000_0f0e_d0c5;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let mut lines = Vec::new();
    for _ in 0..3000 {
        let mut line = hex(targets[next(targets.len())].as_bytes());
        for (index, (name, values)) in pools.iter().enumerate() {
            // The Host is always sent; each forwarded header half of the time.
            if index > 0 && next(2) == 0 {
                continue;
            }
            let value = values[next(values.len())];
            line.push_str(&format!(
                " {}={}",
                hex(name.as_bytes()),
                hex(value.as_bytes())
            ));
        }
        lines.push(line);
    }
    fs::write(dir.join("out/requests.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = r#"require $argv[1] . '/vendor/autoload.php';
use Illuminate\Http\Request;
// Laravel turns a warning into an exception, and answers 500.
set_error_handler(function ($severity, $message) { throw new ErrorException($message, 0, $severity); });
Request::setTrustedProxies(['0.0.0.0/0', '::/0'], Request::HEADER_X_FORWARDED_FOR | Request::HEADER_X_FORWARDED_HOST | Request::HEADER_X_FORWARDED_PORT | Request::HEADER_X_FORWARDED_PROTO | Request::HEADER_X_FORWARDED_PREFIX | Request::HEADER_X_FORWARDED_AWS_ELB);
foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) {
    $parts = explode(' ', $line);
    $target = hex2bin(array_shift($parts));
    $server = ['REMOTE_ADDR' => '127.0.0.1'];
    foreach ($parts as $pair) {
        [$name, $value] = explode('=', $pair);
        $server['HTTP_' . strtoupper(str_replace('-', '_', hex2bin($name)))] = hex2bin($value);
    }
    $request = Request::create($target, 'GET', [], [], [], $server);
    try {
        $out = $request->getHost() . '|' . $request->getScheme() . '|' . $request->getPort() . '|' . $request->getClientIp() . '|' . $request->fullUrl();
    } catch (Symfony\Component\HttpFoundation\Exception\SuspiciousOperationException) {
        $out = 'refused';
    } catch (ErrorException) {
        $out = 'error';
    }
    echo bin2hex($out), "\n";
}"#;
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/requests.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/read.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/origin.rs"), ORIGIN_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-723: the converted site normalises a query string as Symfony's
/// `normalizeQueryString` does, over seeded queries of keys with brackets, numbers, dots,
/// spaces, NUL and bytes that are not UTF-8, checked against PHP.
#[test]
fn the_query_string_normalises_as_symfony_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    let Some(dir) = site("query", |_| {}) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let keys = [
        "a", "b", "A", "0", "1", "10", "-1", "01", "1.5", "1e2", " x", "x.y", "x y", "a[", "a[]",
        "a[b]", "a[0]", "a[b][c]", "[x]", "%5Bx%5D", "%00a", "a%00b", "%FF", "%C3%A9", "+", "%2B",
        "_", "a_b", "",
    ];
    let values = ["", "v", "%41", "a=b", "+", "%FF", "1", "%26"];
    // A linear congruential generator, so every run sends the same queries.
    let mut state: u64 = 0x005e_ed0f_ce11;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let mut queries = Vec::new();
    for _ in 0..3000 {
        let pairs: Vec<String> = (0..1 + next(6))
            .map(|_| match next(3) {
                0 => keys[next(keys.len())].to_owned(),
                _ => format!("{}={}", keys[next(keys.len())], values[next(values.len())]),
            })
            .collect();
        queries.push(pairs.join(if next(8) == 0 { "&&" } else { "&" }));
    }
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let lines: Vec<String> = queries.iter().map(|query| hex(query.as_bytes())).collect();
    fs::write(dir.join("out/queries.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { echo bin2hex(Symfony\\Component\\HttpFoundation\\Request::normalizeQueryString(hex2bin($line))), \"\\n\"; }";
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/queries.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/expected.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/query.rs"), QUERY_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test of `a_cache_key_groups_queries_as_the_package_does`: line `n` of
/// `queries.txt` is a query string in hex, and line `n` of `expected.txt` the query part
/// of the package's key for it, in hex. Two queries must share a Rust key exactly when
/// they share PHP's.
const CACHE_QUERY_TEST: &str = r#"
#[test]
fn every_query_shares_a_cache_entry_as_the_package_does() {
    let unhex = |text: &str| {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
            .collect::<Vec<u8>>()
    };
    let ignored: Vec<String> = ["utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content", "gclid", "fbclid"]
        .map(str::to_owned)
        .to_vec();
    let queries: Vec<String> = std::fs::read_to_string("queries.txt").expect("queries.txt").lines()
        .map(|line| String::from_utf8(unhex(line)).expect("ASCII")).collect();
    let php: Vec<String> = std::fs::read_to_string("expected.txt").expect("expected.txt").lines().map(str::to_owned).collect();
    assert_eq!(queries.len(), php.len());
    let rust: Vec<String> = queries.iter().map(|query| app::php2rust::web::cache_query(query, &ignored)).collect();
    // The index of the first query with the same key, on each side.
    let first = |keys: &[String]| -> Vec<usize> {
        keys.iter().map(|key| keys.iter().position(|other| other == key).expect("found")).collect()
    };
    let (php_first, rust_first) = (first(&php), first(&rust));
    let mut wrong = Vec::new();
    for at in 0..queries.len() {
        if php_first[at] != rust_first[at] {
            wrong.push(format!("{:?}: PHP shares with {:?}, Rust with {:?}", queries[at], queries[php_first[at]], queries[rust_first[at]]));
        }
    }
    let shared = (0..queries.len()).filter(|&at| php_first[at] != at).count();
    assert!(shared > 100, "only {shared} queries share a key, too few to test");
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), queries.len(), wrong[..wrong.len().min(20)].join("\n"));
}
"#;

/// P2R-771: two queries share a response cache entry exactly when the package's
/// `DefaultHasher`, with its default `ignored_query_parameters`, gives both one key,
/// over seeded queries checked against PHP.
#[test]
fn a_cache_key_groups_queries_as_the_package_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    let Some(dir) = site("cache-query", |_| {}) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let keys = [
        "a",
        "b",
        "0",
        "1",
        "a[]",
        "a[b]",
        "x.y",
        "x_y",
        "x y",
        " x",
        "c.d",
        "c_d",
        "utm_source",
        "gclid",
        "utm_term",
        "fbclid",
        "%75tm_source",
        "UTM_SOURCE",
        "utm_source[]",
        "%C3%A9",
    ];
    let values = ["", "v", "%41", "A", "+", "%20", "1"];
    // A linear congruential generator, so every run sends the same queries.
    let mut state: u64 = 0x0cac_4e00_0771;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let mut queries = Vec::new();
    for _ in 0..3000 {
        let pairs: Vec<String> = (0..1 + next(3))
            .map(|_| match next(4) {
                0 => keys[next(keys.len())].to_owned(),
                _ => format!("{}={}", keys[next(keys.len())], values[next(values.len())]),
            })
            .collect();
        queries.push(pairs.join("&"));
    }
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let lines: Vec<String> = queries.iter().map(|query| hex(query.as_bytes())).collect();
    fs::write(dir.join("out/queries.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    // `DefaultHasher::getNormalizedQueryString` with the package's default ignored keys.
    let script = "require $argv[1] . '/vendor/autoload.php'; $ignored = ['utm_source', 'utm_medium', 'utm_campaign', 'utm_term', 'utm_content', 'gclid', 'fbclid']; foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { $q = (string) Symfony\\Component\\HttpFoundation\\Request::normalizeQueryString(hex2bin($line)); if ($q !== '') { parse_str($q, $p); $p = array_diff_key($p, array_flip($ignored)); $q = $p === [] ? '' : http_build_query($p); } echo bin2hex($q), \"\\n\"; }";
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/queries.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/expected.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/cache_query.rs"), CACHE_QUERY_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// A middleware of a site in the form of P2R-733, appended by `bootstrap/app.php`.
const SITE_MIDDLEWARE: &str = "<?php

declare(strict_types=1);

namespace App\\Http\\Middleware;

use Closure;
use Illuminate\\Http\\Request;
use Symfony\\Component\\HttpFoundation\\Response;

final class Headers
{
    /**
     * @param Closure(Request): Response $next
     */
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);
        $response->headers->set('X-Kind', 'site');
        if (app()->isProduction()) {
            $response->headers->set('Strict-Transport-Security', 'max-age=1');
        }

        return $response;
    }
}
";

/// The crate test of `a_site_middleware_converts_as_a_class`: the header that
/// `app()->isProduction()` guards is set when `APP_ENV` is missing or `production`.
const MIDDLEWARE_TEST: &str = r#"
#[test]
fn the_production_header_follows_app_env() {
    let request = app::php2rust::http::Request::new("GET", "/", "", b"");
    let base = app::php2rust::http::Response { status: 200, headers: Vec::new(), body: String::new() };
    let set = |answer: &app::php2rust::http::Response| {
        answer.headers.iter().any(|(name, value)| *name == "Strict-Transport-Security" && value == b"max-age=1")
    };
    for (value, production) in [(None, true), (Some("production"), true), (Some("local"), false), (Some("\"production\""), true)] {
        // SAFETY: this crate's one test reads the variable on this thread only.
        unsafe {
            match value {
                Some(value) => std::env::set_var("APP_ENV", value),
                None => std::env::remove_var("APP_ENV"),
            }
        }
        let answer = app::Headers::new().handle(&request, &|_| base.clone());
        assert_eq!(set(&answer), production, "APP_ENV {value:?}");
        assert!(answer.headers.iter().any(|(name, value)| *name == "X-Kind" && value == b"site"));
    }
}
"#;

/// The site app of `site` with `SITE_MIDDLEWARE` appended and the proxies trusted, and the
/// site demo app's whole `vendor/` linked in for Laravel's request and answer classes; no
/// test that changes a vendor file uses it.
fn with_middleware(root: &Path) {
    let vendor =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
    fs::remove_dir_all(root.join("vendor")).expect("the copied vendor files");
    std::os::unix::fs::symlink(vendor, root.join("vendor")).expect("link vendor");
    let file = root.join("app/Http/Middleware/Headers.php");
    fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
    fs::write(file, SITE_MIDDLEWARE).expect("write");
    replace(
        root,
        "bootstrap/app.php",
        "    ->withMiddleware(function (Middleware $middleware): void {\n        //\n",
        "    ->withMiddleware(function (Middleware $middleware): void {\n        $middleware->trustProxies(at: '*');\n        $middleware->append(\\App\\Http\\Middleware\\Headers::class);\n",
    );
}

/// P2R-733, P2R-734: a site's middleware converts as a class whose `handle()` takes the
/// rest of the pipeline, and its `app()->isProduction()` reads `APP_ENV`.
#[test]
fn a_site_middleware_converts_as_a_class() {
    let Some(dir) = site("middleware", with_middleware) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(0), "")
    );
    let routes = fs::read_to_string(dir.join("out/php2rust/routes.rs")).expect("routes.rs");
    assert!(
        routes.contains("pub const TRUSTED: bool = true;"),
        "{routes}"
    );
    assert!(
        routes.contains("crate::Headers::new().handle(request,"),
        "{routes}"
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/middleware.rs"), MIDDLEWARE_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-730, P2R-733, P2R-734: a middleware call that `withMiddleware` does not read, a
/// class that is no class of the app, `$next` read alone, and a header set to an int stop.
#[test]
fn a_site_middleware_outside_its_form_stops() {
    let from = "        $middleware->trustProxies(at: '*');\n";
    let to = "        $middleware->validateCsrfTokens(except: ['x']);\n";
    let Some(dir) = site("middleware-call", |root| {
        with_middleware(root);
        replace(root, "bootstrap/app.php", from, to);
    }) else {
        return;
    };
    let text = fs::read_to_string(dir.join("app/bootstrap/app.php")).expect("bootstrap");
    // The class that `append` would have named then converts as any class, with its own
    // problems after this line.
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let line = format!(
        "app/bootstrap/app.php:{}: this is outside the form of bootstrap/app.php that the tool reads (P2R-701)\n",
        at(&text, "validateCsrfTokens")
    );
    assert!(String::from_utf8_lossy(&out.stderr).starts_with(&line));
    assert_eq!(out.status.code(), Some(1));
    fs::remove_dir_all(&dir).expect("clean up");
    let from = "\\App\\Http\\Middleware\\Headers::class";
    let to = "\\Illuminate\\Http\\Middleware\\HandleCors::class";
    // The line counts once the rest of the app converts, so the app holds no other class.
    let Some(dir) = site("middleware-foreign", |root| {
        with_middleware(root);
        replace(root, "bootstrap/app.php", from, to);
        fs::remove_file(root.join("app/Http/Middleware/Headers.php")).expect("remove");
    }) else {
        return;
    };
    let text = fs::read_to_string(dir.join("app/bootstrap/app.php")).expect("bootstrap");
    stops(
        &dir,
        &format!(
            "app/bootstrap/app.php:{}: a middleware converts only as a class of the app in the form of P2R-733 (P2R-730)\n",
            at(&text, "\\Illuminate\\Http\\Middleware\\HandleCors")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
    for (test, from, to, needle, message) in [
        (
            "middleware-next",
            "        $response = $next($request);\n",
            "        $step = $next;\n        $response = $next($request);\n",
            "$next;",
            "$next converts only as $next($request) (P2R-733)",
        ),
        (
            "middleware-int",
            "set('X-Kind', 'site')",
            "set('X-Kind', 5)",
            "$response->headers->set('X-Kind', 5)",
            "an answer of a site's middleware converts only in headers->set('<name>', <string>) and headers->remove('<name>') (P2R-734)",
        ),
        (
            "middleware-form",
            "public function handle(Request $request, Closure $next): Response",
            "public function handle(Request $request, Closure $next, string $guard): Response",
            "Headers\n",
            "a middleware of a site converts only as a final class with handle(Request $request, Closure $next): Response (P2R-733)",
        ),
        (
            "middleware-bare-content",
            "        $response = $next($request);\n",
            "        if ($request->query->has('x')) {\n            return response('gone', 410);\n        }\n        $response = $next($request);\n",
            "response('gone', 410)",
            "a middleware answers only with response('', <status>) or new RedirectResponse(<url>, <status>) (P2R-742)",
        ),
        (
            "middleware-bare-status",
            "        $response = $next($request);\n",
            "        if ($request->query->has('x')) {\n            return response('', 204);\n        }\n        $response = $next($request);\n",
            "response('', 204)",
            "a middleware answers only with response('', <status>) or new RedirectResponse(<url>, <status>) (P2R-742)",
        ),
        (
            "middleware-redirect-status",
            "        $response = $next($request);\n",
            "        if ($request->query->has('x')) {\n            return new \\Symfony\\Component\\HttpFoundation\\RedirectResponse('/a', 200);\n        }\n        $response = $next($request);\n",
            "new \\Symfony",
            "a middleware answers only with response('', <status>) or new RedirectResponse(<url>, <status>) (P2R-742)",
        ),
    ] {
        let Some(dir) = site(test, |root| {
            with_middleware(root);
            replace(root, "app/Http/Middleware/Headers.php", from, to);
        }) else {
            return;
        };
        let text = SITE_MIDDLEWARE.replacen(from, to, 1);
        let out = php2rust(&dir, &["app", "-o", "out"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let line = format!(
            "app/app/Http/Middleware/Headers.php:{}: {message}\n",
            at(&text, needle)
        );
        assert!(stderr.contains(&line), "{test}: {stderr}");
        assert_eq!(out.status.code(), Some(1), "{test}");
        fs::remove_dir_all(&dir).expect("clean up");
    }
}

/// P2R-740 to P2R-742: the answers and request reads of a site's middleware convert only
/// in its middleware class; in any other class of the site they stop as before.
#[test]
fn a_middleware_answer_outside_a_middleware_stops() {
    let class = "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Support;\n\nuse Symfony\\Component\\HttpFoundation\\Response;\n\nfinal class Gone\n{\n    public function answer(): Response\n    {\n        return response('', 410);\n    }\n}\n";
    let Some(dir) = site("answer-outside", |root| {
        with_middleware(root);
        let file = root.join("app/Support/Gone.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, class).expect("write");
    }) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let line = format!(
        "app/app/Support/Gone.php:{}: calls to response are not supported (P2R-48)\n",
        at(class, "response('', 410)")
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(&line), "{stderr}");
    assert_eq!(out.status.code(), Some(1));
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-702, P2R-750, P2R-751: a site reads a config file of Laravel's own name in
/// Laravel's forms, and stops at a value outside them, at a key it evaluates outside its
/// forms, and on a `.env` file.
#[test]
fn a_config_file_laravel_reads_and_dotenv_stop() {
    let session = "<?php\n\nreturn [\n    'lifetime' => 1,\n    'files' => strtoupper('x'),\n];\n";
    let app = "<?php\n\nreturn [\n    'url' => storage_path('x'),\n    'name' => database_path('x'),\n];\n";
    let Some(dir) = site("laravel-config", |root| {
        let file = root.join("config/session.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, session).expect("write");
        fs::write(root.join("config/app.php"), app).expect("write");
        fs::write(
            root.join("config/shop.php"),
            "<?php\n\nreturn ['name' => 'x'];\n",
        )
        .expect("write");
        fs::write(root.join(".env"), "APP_NAME=Shop\n").expect("write");
    }) else {
        return;
    };
    stops(
        &dir,
        &format!(
            "app/config/app.php:{}: config key app.name is outside the forms the converted site evaluates (P2R-751)\napp/config/session.php:{}: this config value is outside the forms the tool reads in Laravel's config files (P2R-750)\napp/.env: Laravel reads .env, which a converted app does not read; give its values in the environment (P2R-702)\n",
            at(app, "database_path('x'),\n];"),
            at(session, "strtoupper")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-751, P2R-752: a site's own session config names the cookie, and a value the
/// converted server does not serve ends it at start with one line.
#[test]
fn a_site_config_is_evaluated_at_start() {
    let session = "<?php\n\nuse Illuminate\\Support\\Str;\n\nreturn [\n    'cookie' => env('SESSION_COOKIE', Str::slug((string) env('APP_NAME', 'laravel')) . '-session'),\n];\n";
    let Some(dir) = site("site-config", |root| {
        let file = root.join("config/session.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, session).expect("write");
        fs::write(
            root.join("config/sentry.php"),
            "<?php\n\nreturn [\n    'dsn' => env('SENTRY_LARAVEL_DSN', env('SENTRY_DSN')),\n    'sample_rate' => env('SENTRY_SAMPLE_RATE') === null ? 1.0 : (float) env('SENTRY_SAMPLE_RATE'),\n];\n",
        )
        .expect("write");
        // A zone other than UTC, which `date()` would write in (P2R-754).
        fs::write(
            root.join("config/app.php"),
            "<?php\n\nreturn [\n    'timezone' => env('APP_TIMEZONE', 'UTC'),\n];\n",
        )
        .expect("write");
    }) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(0), "")
    );
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/config.rs"), CONFIG_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test of `a_name_is_slugged_as_laravel_does`: each line of `names.txt` is a name
/// in hex, and the same line of `slugs.txt` is Laravel's `Str::slug($name)`,
/// `Str::slug($name, '_')` and `Str::snake($name)`, each in hex, split by spaces.
const SLUG_TEST: &str = r#"
#[test]
fn every_name_is_slugged_as_laravel_does() {
    use app::php2rust::web::setting::{Value, slug, snake};
    let unhex = |text: &str| {
        String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8")
    };
    let text = |value: Result<Value, String>| match value {
        Ok(Value::Text(text)) => text,
        other => panic!("{other:?}"),
    };
    let names = std::fs::read_to_string("names.txt").expect("names.txt");
    let slugs = std::fs::read_to_string("slugs.txt").expect("slugs.txt");
    let mut wrong = Vec::new();
    for (name, php) in names.lines().zip(slugs.lines()) {
        let name = unhex(name);
        let php: Vec<String> = php.split(' ').map(unhex).collect();
        let rust = vec![
            text(slug(Value::Text(name.clone()), "-")),
            text(slug(Value::Text(name.clone()), "_")),
            text(snake(Value::Text(name.clone()))),
        ];
        if rust != php {
            wrong.push(format!("{name:?}: PHP {php:?}, Rust {rust:?}"));
        }
    }
    assert_eq!(names.lines().count(), slugs.lines().count());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
}
"#;

/// P2R-751: `Str::slug` with either separator and `Str::snake` give Laravel's text for
/// seeded names of ASCII letters, digits, spaces, `-` and `_`, checked against PHP.
#[test]
fn a_name_is_slugged_as_laravel_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    let Some(dir) = site("slug", |_| {}) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parts = [
        "a", "Z", "q", "M", "0", "7", " ", "  ", "-", "_", "--", "__", "-_", "Shop", "my", "HTML",
        "App", "x",
    ];
    let mut state: u64 = 0x0000_0000_5106_0001;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let names: Vec<String> = (0..3000)
        .map(|_| (0..next(6)).map(|_| parts[next(parts.len())]).collect())
        .collect();
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let lines: Vec<String> = names.iter().map(|name| hex(name.as_bytes())).collect();
    fs::write(dir.join("out/names.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; use Illuminate\\Support\\Str; foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { $name = hex2bin($line); echo bin2hex(Str::slug($name)), ' ', bin2hex(Str::slug($name, '_')), ' ', bin2hex(Str::snake($name)), \"\\n\"; }";
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/names.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/slugs.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/slug.rs"), SLUG_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The keys of P2R-751 and P2R-910, in the order `site_config()` gives them.
const EVALUATED_KEYS: [&str; 30] = [
    "app.name",
    "app.env",
    "app.debug",
    "app.key",
    "app.cipher",
    "app.previous_keys",
    "app.asset_url",
    "app.timezone",
    "session.driver",
    "session.lifetime",
    "session.expire_on_close",
    "session.encrypt",
    "session.connection",
    "session.table",
    "session.store",
    "session.lottery",
    "session.cookie",
    "session.path",
    "session.domain",
    "session.secure",
    "session.http_only",
    "session.same_site",
    "session.partitioned",
    "logging.default",
    "logging.channels.stack.driver",
    "logging.channels.stack.channels",
    "logging.channels.single.driver",
    "logging.channels.single.path",
    "logging.channels.single.level",
    "logging.channels.single.replace_placeholders",
];

/// The variables the evaluated keys read.
const CONFIG_VARIABLES: [&str; 23] = [
    "LOG_CHANNEL",
    "LOG_STACK",
    "LOG_LEVEL",
    "APP_NAME",
    "APP_ENV",
    "APP_DEBUG",
    "APP_KEY",
    "APP_PREVIOUS_KEYS",
    "ASSET_URL",
    "SESSION_DRIVER",
    "SESSION_LIFETIME",
    "SESSION_EXPIRE_ON_CLOSE",
    "SESSION_ENCRYPT",
    "SESSION_CONNECTION",
    "SESSION_TABLE",
    "SESSION_STORE",
    "SESSION_COOKIE",
    "SESSION_PATH",
    "SESSION_DOMAIN",
    "SESSION_SECURE_COOKIE",
    "SESSION_HTTP_ONLY",
    "SESSION_SAME_SITE",
    "SESSION_PARTITIONED_COOKIE",
];

/// The crate test of `the_site_config_evaluates_as_laravel_does`: each line of
/// `variables.txt` sets variables as `NAME=<hex>` split by spaces, and the same line of
/// `laravel.txt` is each key's value as Laravel's `config()` gives it, encoded as `encoded`
/// writes it. A start the server refuses is no difference.
const CONFIG_FUZZ_TEST: &str = r#"
fn encoded(value: &app::php2rust::web::setting::Value) -> String {
    use app::php2rust::web::setting::Value;
    let hex = |text: &str| text.bytes().map(|byte| format!("{byte:02x}")).collect::<String>();
    match value {
        Value::Null => "n".to_owned(),
        Value::Bool(value) => format!("b{}", u8::from(*value)),
        Value::Int(value) => format!("i{value}"),
        Value::Text(text) => format!("s{}", hex(text)),
        Value::List(items) => format!("l({})", items.iter().map(encoded).collect::<Vec<_>>().join(",")),
    }
}

#[test]
fn every_config_evaluates_as_laravel_does() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let names = std::fs::read_to_string("names.txt").expect("names.txt");
    let names: Vec<&str> = names.split_whitespace().collect();
    let variables = std::fs::read_to_string("variables.txt").expect("variables.txt");
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    // The server runs in the app's folder, as `php -S` does, where `storage_path()` points.
    std::env::set_current_dir("../app").expect("the app beside the crate");
    let (mut compared, mut wrong) = (0, Vec::new());
    for (set, php) in variables.lines().zip(laravel.lines()) {
        // SAFETY: this crate's one test sets the variables on this thread only.
        unsafe {
            for name in &names {
                std::env::remove_var(name);
            }
            for pair in set.split_whitespace() {
                let (name, value) = pair.split_once('=').expect("a pair");
                std::env::set_var(name, unhex(value));
            }
        }
        let Ok(values) = app::php2rust::routes::site_config() else {
            continue;
        };
        compared += 1;
        let rust: Vec<String> = values.iter().map(|(_, value)| encoded(value)).collect();
        if rust.join(" ") != php {
            wrong.push(format!("{set}\n  PHP  {php}\n  Rust {}", rust.join(" ")));
        }
    }
    assert_eq!(variables.lines().count(), laravel.lines().count());
    assert!(compared > 100, "only {compared} sets compared");
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}
"#;

/// The crate test of `a_route_url_encodes_as_laravel_does`: each value's URL from
/// `route_with` against Laravel's `route()` of it.
const ROUTE_FUZZ_TEST: &str = r#"
#[test]
fn every_route_url_is_laravels() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("values.txt").expect("values.txt");
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    let request = app::php2rust::http::Request::new("GET", "/", "", b"")
        .with_headers(&[("Host".to_owned(), b"localhost".to_vec())], false);
    let mut wrong = Vec::new();
    for (value, php) in values.lines().zip(laravel.lines()) {
        let value = unhex(value);
        // Laravel throws for a value that leaves a parameter's braces; the server panics.
        let rust = std::panic::catch_unwind(|| {
            app::php2rust::web::route_with(&request, "pages.show", &value)
        })
        .unwrap_or_else(|_| "throws".to_owned());
        if rust != php {
            wrong.push(format!("{value:?}\n  PHP  {php}\n  Rust {rust}"));
        }
    }
    assert_eq!(values.lines().count(), laravel.lines().count());
    assert!(values.lines().count() >= 300);
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}
"#;

/// P2R-769: `route('<name>', $value)` gives Laravel's URL for seeded values of characters
/// that `rawurlencode` and Laravel's own table treat differently, checked against PHP.
#[test]
fn a_route_url_encodes_as_laravel_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-route-fuzz-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // A seeded generator, so a failure repeats.
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let pieces = [
        "a",
        "Z",
        "0",
        "-",
        "_",
        ".",
        "~",
        " ",
        "/",
        "?",
        "#",
        "%",
        "&",
        "+",
        "=",
        "@",
        ":",
        ";",
        ",",
        "!",
        "*",
        "|",
        "'",
        "\"",
        "<",
        ">",
        "\\",
        "^",
        "`",
        "{",
        "}",
        "[",
        "]",
        "$",
        "%2F",
        "%3F",
        "\u{e9}",
        "\u{fc}",
        "\u{4e2d}",
        "\u{1f600}",
    ];
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let values: Vec<String> = (0..300)
        .map(|_| {
            (0..1 + next(8))
                .map(|_| pieces[next(pieces.len())])
                .collect()
        })
        .collect();
    fs::write(
        dir.join("out/values.txt"),
        values
            .iter()
            .map(|value| hex(value) + "\n")
            .collect::<String>(),
    )
    .expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; $app = require $argv[1] . '/bootstrap/app.php'; $app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap(); foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { try { echo route('pages.show', hex2bin($line)), \"\\n\"; } catch (Illuminate\\Routing\\Exceptions\\UrlGenerationException) { echo \"throws\\n\"; } }";
    let run = Command::new(&php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/values.txt"))
        .env(
            "APP_KEY",
            "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=",
        )
        .env("APP_ENV", "testing")
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/laravel.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/route.rs"), ROUTE_FUZZ_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test that `a_model_date_reads_as_laravel_does` adds to the converted demo site:
/// the page view's `<time>` line for each stored text, against Laravel's.
const DATE_FUZZ_TEST: &str = r#"
#[test]
fn every_read_date_is_laravels() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("values.txt").expect("values.txt");
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    let request = app::php2rust::http::Request::new("GET", "/", "", b"")
        .with_headers(&[("Host".to_owned(), b"localhost".to_vec())], false);
    // The page view reads the page's tags, from an empty database with their tables.
    let database = std::env::temp_dir().join(format!("php2rust-date-fuzz-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&database);
    rusqlite::Connection::open(&database)
        .and_then(|connection| connection.execute_batch(
            "create table tags (id integer primary key, name text, slug text, created_at text, updated_at text, deleted_at text); create table page_tag (page_id integer, tag_id integer, created_at text, updated_at text);",
        ))
        .expect("the tables");
    app::php2rust::database::open(database.to_str().expect("UTF-8")).expect("the database");
    // The layout reads the Vite manifest below the app, as the server does.
    std::env::set_current_dir("../app").expect("the app");
    std::panic::set_hook(Box::new(|_| {}));
    let (mut wrong, mut read) = (Vec::new(), 0);
    for (value, php) in values.lines().zip(laravel.lines()) {
        let value = unhex(value);
        let page = app::app::models::Page {
            id: 1,
            slug: "a".to_owned(),
            title: "a".to_owned(),
            content: None,
            created_at: Some(value.clone()),
            updated_at: None,
        };
        let rust = std::panic::catch_unwind(|| {
            let html = app::blade_views::view_pages_page(&request, Some(&page), None);
            let line = html.lines().find(|line| line.contains("<time")).expect("a time line").trim().to_owned();
            let (iso, text) = line["<time datetime=\"".len()..line.len() - "</time>".len()].split_once("\">").expect("the attribute");
            format!("{iso}|{text}")
        })
        .unwrap_or_else(|_| "throws".to_owned());
        // A text that Laravel reads as a Unix time or with Carbon::parse panics (P2R-60);
        // every date the Rust gives is Laravel's.
        if rust != "throws" {
            read += 1;
            if rust != php {
                wrong.push(format!("{value:?}\n  PHP  {php}\n  Rust {rust}"));
            }
        }
    }
    drop(std::panic::take_hook());
    assert_eq!(values.lines().count(), laravel.lines().count());
    assert!(read >= 100, "only {read} values read as dates");
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}
"#;

/// P2R-405: a model's date reads as Laravel's `asDateTime` reads the stored text, for seeded
/// texts of the two stored forms with fields of every width and out of range, checked
/// against PHP.
#[test]
fn a_model_date_reads_as_laravel_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-date-fuzz-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // A seeded generator, so a failure repeats.
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let number = |next: &mut dyn FnMut(usize) -> usize, widths: &[usize]| {
        let width = widths[next(widths.len())];
        (0..width)
            .map(|_| char::from(b'0' + next(10) as u8))
            .collect::<String>()
    };
    let values: Vec<String> = (0..400)
        .map(|_| {
            let year = number(&mut next, &[4, 4, 4, 4, 4, 2, 5]);
            let date = format!(
                "{}{}{}{}{}",
                year,
                ["-", "-", "-", "-", "-", "-", "/"][next(7)],
                ["1", "02", "12", "13", "00", "7"][next(6)],
                ["-", "-", "-", "-", "-", "-", "."][next(7)],
                ["1", "09", "28", "29", "30", "31", "32", "00"][next(8)]
            );
            match next(5) {
                0 | 1 => date,
                2 => format!("{date} {}", number(&mut next, &[0, 1])),
                _ => format!(
                    "{date}{}{}:{}:{}",
                    [" ", " ", " ", " ", "T", "  "][next(6)],
                    ["00", "9", "23", "24", "25"][next(5)],
                    ["00", "05", "59", "60", "7"][next(5)],
                    ["00", "30", "59", "60", "1"][next(5)]
                ),
            }
        })
        .collect();
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    fs::write(
        dir.join("out/values.txt"),
        values
            .iter()
            .map(|value| hex(value) + "\n")
            .collect::<String>(),
    )
    .expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; $app = require $argv[1] . '/bootstrap/app.php'; $app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap(); foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { $page = new App\\Models\\Page(); $page->setRawAttributes(['created_at' => hex2bin($line)]); try { echo $page->created_at->toIso8601String(), '|', $page->created_at->format('j F Y \\a\\t H:i'), \"\\n\"; } catch (Throwable) { echo \"throws\\n\"; } }";
    let run = Command::new(&php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/values.txt"))
        .env(
            "APP_KEY",
            "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=",
        )
        .env("APP_ENV", "testing")
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/laravel.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/date.rs"), DATE_FUZZ_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test that `markdown_writes_as_laravel_does` adds to the converted demo site:
/// each text's HTML against Laravel's, where the Rust does not panic.
const MARKDOWN_FUZZ_TEST: &str = r#"
#[test]
fn every_markdown_is_laravels() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("values.txt").expect("values.txt");
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    std::panic::set_hook(Box::new(|_| {}));
    let (mut wrong, mut read) = (Vec::new(), 0);
    for (value, php) in values.lines().zip(laravel.lines()) {
        let value = unhex(value);
        // The panics are the known differences of P2R-60.
        let Ok(rust) = std::panic::catch_unwind(|| app::php2rust::markdown::markdown(&value)) else {
            continue;
        };
        read += 1;
        if rust != unhex(php) {
            wrong.push(format!("{value:?}\n  PHP  {:?}\n  Rust {rust:?}", unhex(php)));
        }
    }
    drop(std::panic::take_hook());
    assert_eq!(values.lines().count(), laravel.lines().count());
    assert!(read * 10 >= values.lines().count() * 9, "only {read} texts converted");
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}
"#;

/// P2R-900: `Str::markdown()` writes league/commonmark's HTML for seeded texts of every
/// common Markdown construct, checked against Laravel on the demo site's vendor.
#[test]
fn markdown_writes_as_laravel_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-markdown-fuzz-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pieces = [
        "# Heading",
        "## Sub *heading*",
        "Plain text",
        "**bold**",
        "*em*",
        "_em_",
        "~~gone~~",
        "~one~",
        "`code`",
        "[link](https://example.test/a?b=1&c=2)",
        "<https://example.test>",
        "www.example.test",
        "www.example.test/path)",
        "https://example.test/path.",
        "https://example.test/a_(b)?c=d#e",
        "mail@example.test",
        "x_y@example.test",
        "![alt](/img.png \"title\")",
        "- item",
        "* item",
        "+ plus",
        "1. first",
        "2) second",
        "10. ten",
        "- [ ] todo",
        "- [x] done",
        "- [X] upper",
        "- [x]",
        "- [x]tight",
        "- item\n\n  [x] second",
        "\\[x] escaped",
        "> quote",
        "> > nested",
        "> - q\n> - r",
        "```php\necho 1;\n```",
        "~~~\nfence\n~~~",
        "    indented code",
        "---",
        "***",
        "* * *",
        "| a | b |\n|---|:-:|\n| 1 | 2 |",
        "|x|y|\n|:-|-:|\n|1|2|3|",
        "<div>raw</div>",
        "<span>inline</span>",
        "<!-- c -->",
        "<b>x</b>",
        "<script>alert(1)</script>",
        "<SCRIPT src=x>",
        "a <iframe src=x> b",
        "</textarea>",
        "<scriptx>",
        "&amp; &copy; &#35;",
        "&nbsp;&lt;",
        "a  \nb",
        "line\\\nnext",
        "\\*not em\\*",
        "\u{e9} \u{fc} \u{4e2d}",
        "Setext\n===",
        "Setext\n---",
        "[ref]\n\n[ref]: https://example.test",
        "[x]: https://example.test/x",
        "\"quotes\" & 'apos'",
        "<",
        "&",
        "_a_b_",
        "**a*b**",
        "**strong**text",
        "1. a\n   - b\n2. c",
        "#5 not heading",
        "\\# escaped",
        "",
        "",
    ];
    // A seeded generator, so a failure repeats.
    let mut seed: u64 = 0x5851_f42d_4c95_7f2d;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let values: Vec<String> = (0..1500)
        .map(|_| {
            let parts: Vec<&str> = (0..1 + next(6))
                .map(|_| pieces[next(pieces.len())])
                .collect();
            parts.join(["\n", "\n\n", " ", "\n\n"][next(4)])
        })
        .collect();
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    fs::write(
        dir.join("out/values.txt"),
        values
            .iter()
            .map(|value| hex(value) + "\n")
            .collect::<String>(),
    )
    .expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { echo bin2hex(Illuminate\\Support\\Str::markdown(hex2bin($line))), \"\\n\"; }";
    let run = Command::new(&php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/values.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/laravel.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/markdown.rs"), MARKDOWN_FUZZ_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-900: `Str::markdown()` with options, or of a value that is no string, stops.
#[test]
fn a_markdown_outside_its_form_stops() {
    let view = "@php\n    use Illuminate\\Support\\Str;\n@endphp\n<div>{!! Str::markdown('a', []) !!}</div>\n<div>{!! Str::markdown(1) !!}</div>\n<p>{{ Storage::url('a', 'b') }}</p>\n<p>{{ __('a', ['n' => 'x']) }}</p>\n<p>{{ __('validation.between') }}</p>\n";
    let Some(dir) = site("markdown-forms", |root| {
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
        fs::remove_dir_all(root.join("vendor")).expect("remove");
        std::os::unix::fs::symlink(demo, root.join("vendor")).expect("link");
        let file = root.join("resources/views/pages/marked.blade.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, view).expect("write");
        fs::write(
            root.join("routes/web.php"),
            "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\nRoute::get('/marked', static fn() => view('pages.marked'));\n",
        )
        .expect("write");
    }) else {
        return;
    };
    let shown = "app/resources/views/pages/marked.blade.php";
    let refused = "Str::markdown converts only with one string argument in a site (P2R-900)";
    stops_first(
        &dir,
        &format!(
            "{shown}:4:10: {refused}\n{shown}:5:24: {refused}\n{shown}:6:7: Storage::url converts only with one string argument in a site (P2R-785)\n{shown}:7:23: __() converts only of a single-quoted literal key, with a literal array of int replacements (P2R-796)\n{shown}:8:7: __('validation.between') reads an item of Laravel's lang/en files that is no string, which __() returns as it is (P2R-796)\n"
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test that `storage_urls_are_laravels` adds to the converted demo site: each
/// path's URL under each disk and `APP_URL`, against Laravel's, and the start check.
const PAGINATION_TEST: &str = r#"
#[test]
fn every_page_number_and_window_is_laravels() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("values.txt").expect("values.txt");
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    let mut answers = laravel.lines();
    let mut wrong = Vec::new();
    for value in values.lines() {
        let text = unhex(value);
        let php = answers.next().expect("an answer");
        let rust = app::php2rust::web::filter_int(&text).map_or("false".to_owned(), |n| n.to_string());
        if rust != php {
            wrong.push(format!("{text:?}: PHP {php}, Rust {rust}"));
        }
    }
    for last in 1..=40 {
        for current in 1..=45 {
            let php = answers.next().expect("an answer");
            let links = app::php2rust::web::PageLinks { current, last, path: "http://example.test/p".to_owned() };
            let rust = links
                .elements(
                    |text| text,
                    |pages| pages.iter().map(|(page, url)| format!("{page}={url}")).collect::<Vec<_>>().join(","),
                )
                .join("|");
            let rust = format!(
                "{rust};{};{};{};{};{:?};{:?}",
                links.has_pages(), links.on_first_page(), links.has_more_pages(), links.current_page(),
                links.previous_page_url(), links.next_page_url()
            );
            if rust != php {
                wrong.push(format!("{current} of {last}:\n  PHP  {php}\n  Rust {rust}"));
            }
        }
    }
    assert!(answers.next().is_none());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}
"#;

/// P2R-798: the page number that `FILTER_VALIDATE_INT` reads from seeded texts, and the
/// window, links and methods of every paginator up to 40 pages, against Laravel's own
/// `LengthAwarePaginator` on the demo site's vendor.
#[test]
fn pagination_is_laravels() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-pages-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pieces = [
        " ",
        "\t",
        "\n",
        "\r",
        "\u{b}",
        "\u{c}",
        "\0",
        "+",
        "-",
        "0",
        "1",
        "2",
        "9",
        "00",
        "a",
        ".",
        "e",
        "x",
        "9223372036854775807",
        "9223372036854775808",
        "\u{a0}",
    ];
    let mut seed: u64 = 0x5d1c_7a39_e4b2_0f86;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut values: Vec<String> = vec![
        String::new(),
        "-0".to_owned(),
        "+0".to_owned(),
        "-9223372036854775808".to_owned(),
    ];
    values.extend((0..2000).map(|_| {
        (0..1 + next(4))
            .map(|_| pieces[next(pieces.len())])
            .collect::<String>()
    }));
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    fs::write(
        dir.join("out/values.txt"),
        values
            .iter()
            .map(|value| hex(value) + "\n")
            .collect::<String>(),
    )
    .expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = r#"require $argv[1] . '/vendor/autoload.php';
foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) {
    $value = filter_var(hex2bin($line), FILTER_VALIDATE_INT);
    echo $value === false ? 'false' : $value, "\n";
}
$bool = fn (bool $value): string => $value ? 'true' : 'false';
$url = fn (?string $value): string => $value === null ? 'None' : 'Some("' . $value . '")';
for ($last = 1; $last <= 40; $last++) {
    for ($current = 1; $current <= 45; $current++) {
        $paginator = new Illuminate\Pagination\LengthAwarePaginator([], $last, 1, $current, ['path' => 'http://example.test/p']);
        $elements = (fn () => $this->elements())->call($paginator);
        $parts = [];
        foreach ($elements as $element) {
            if (is_string($element)) {
                $parts[] = $element;
            } else {
                $parts[] = implode(',', array_map(fn ($page, $link) => $page . '=' . $link, array_keys($element), $element));
            }
        }
        echo implode('|', $parts), ';', $bool($paginator->hasPages()), ';', $bool($paginator->onFirstPage()), ';',
            $bool($paginator->hasMorePages()), ';', $paginator->currentPage(), ';',
            $url($paginator->previousPageUrl()), ';', $url($paginator->nextPageUrl()), "\n";
    }
}"#;
    let run = Command::new(&php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/values.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/laravel.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/pages.rs"), PAGINATION_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test of `email_is_laravels`: each seeded address against Laravel's verdict.
const EMAIL_TEST: &str = r#"
#[test]
fn every_seeded_address_is_judged_as_laravel_does() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("email-values.txt").expect("email-values.txt");
    let laravel = std::fs::read_to_string("email-laravel.txt").expect("email-laravel.txt");
    let mut answers = laravel.lines();
    let mut wrong = Vec::new();
    for value in values.lines() {
        let text = unhex(value);
        let php = answers.next().expect("an answer") == "1";
        if app::php2rust::email::valid(&text) != php {
            wrong.push(format!("{text:?}: PHP {php}"));
        }
    }
    assert!(answers.next().is_none());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}

#[test]
fn every_seeded_address_is_checked_as_symfony_does() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("email-values.txt").expect("email-values.txt");
    let symfony = std::fs::read_to_string("email-symfony.txt").expect("email-symfony.txt");
    let mut answers = symfony.lines();
    let mut wrong = Vec::new();
    let (mut sent, mut refused) = (0, 0);
    for value in values.lines() {
        let text = unhex(value);
        let php = answers.next().expect("an answer");
        if php == "skip" {
            continue;
        }
        let rust = match app::php2rust::mail::address(&text) {
            Ok(address) => {
                sent += 1;
                format!("ok {}", address.bytes().map(|b| format!("{b:02x}")).collect::<String>())
            }
            Err((class, message)) => {
                refused += 1;
                format!("err {class} {}", message.bytes().map(|b| format!("{b:02x}")).collect::<String>())
            }
        };
        if rust != php {
            wrong.push(format!("{text:?}: PHP {php}, Rust {rust}"));
        }
    }
    assert!(answers.next().is_none());
    // A control: the fuzz must reach both outcomes.
    assert!(sent > 100 && refused > 100, "{sent} sent, {refused} refused");
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}

#[test]
fn the_class_table_is_pcres() {
    // Written only by a PHP with the build that P2R-906 measured.
    let Ok(measured) = std::fs::read_to_string("email-plain.txt") else {
        return;
    };
    let table: String = app::php2rust::email::PLAIN.iter().map(|(from, to)| format!("0x{from:X}-0x{to:X}\n")).collect();
    assert_eq!(table, measured);
}
"#;

/// The crate test of `log_is_monologs`: each seeded record against Monolog's bytes.
const LOG_TEST: &str = r#"
#[test]
fn every_seeded_record_is_monologs() {
    use app::php2rust::web::LogValue;
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let cases = std::fs::read_to_string("log-cases.txt").expect("log-cases.txt");
    let monolog = std::fs::read_to_string("log-monolog.txt").expect("log-monolog.txt");
    let mut answers = monolog.lines();
    let mut wrong = Vec::new();
    for line in cases.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let message = unhex(fields[1]);
        let keys: Vec<String> = fields[2..].iter().map(|entry| unhex(entry.split(',').next().expect("a key"))).collect();
        let context: Vec<(&str, LogValue)> = fields[2..]
            .iter()
            .zip(&keys)
            .map(|(entry, key)| {
                let parts: Vec<&str> = entry.split(',').collect();
                let value = match parts[1] {
                    "n" => LogValue::Null,
                    "b" => LogValue::Bool(parts[2] == "1"),
                    "i" => LogValue::Int(parts[2].parse().expect("an int")),
                    _ => LogValue::Text(unhex(parts[2])),
                };
                (key.as_str(), value)
            })
            .collect();
        let php = unhex(answers.next().expect("an answer"));
        let rust = app::php2rust::web::log_record("2026-01-02 03:04:05", "testing", fields[0], &message, &context, true);
        if rust != php {
            wrong.push(format!("{line}\n  PHP  {php:?}\n  Rust {rust:?}"));
        }
    }
    assert!(answers.next().is_none());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(8)].join("\n"));
}
"#;

/// P2R-910: seeded messages and contexts against Monolog 3.13's `PsrLogMessageProcessor`
/// and Laravel's `LineFormatter` on the demo site's vendor, with a fixed time.
#[test]
fn log_is_monologs() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-log-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pieces = [
        "{a}",
        "{b}",
        "{ab}",
        "{a}}",
        "{",
        "}",
        "%message%",
        "%context%",
        "%level%",
        "%level_name%",
        "%channel%",
        "%datetime%",
        "%extra%",
        "%context.x%",
        "%extra.y%",
        "%context.%",
        "%",
        "\n",
        "\r",
        "\\n",
        "\\r",
        "\\\\n",
        "[",
        "{\"",
        "\u{e9}",
        "\u{2028}",
        "/",
        "\"",
        "\\",
        "x",
        " ",
        "\t",
        "\u{1}",
        "{a}{b}",
        "1.5",
        "\u{7f}",
        "{x y}",
        "{}",
    ];
    let keys = [
        "a",
        "b",
        "ab",
        "a}",
        "x y",
        "\u{e9}",
        "",
        "level",
        "context.x",
    ];
    let levels = [
        "debug",
        "info",
        "notice",
        "warning",
        "error",
        "critical",
        "alert",
        "emergency",
    ];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let mut lines = String::new();
    for _ in 0..3000 {
        let message: String = (0..next(7)).map(|_| pieces[next(pieces.len())]).collect();
        let mut used: Vec<&str> = Vec::new();
        let mut fields = vec![levels[next(levels.len())].to_owned(), hex(&message)];
        for _ in 0..next(4) {
            let key = keys[next(keys.len())];
            if used.contains(&key) {
                continue;
            }
            used.push(key);
            let value = match next(4) {
                0 => "n,".to_owned(),
                1 => format!("b,{}", next(2)),
                2 => format!("i,{}", [0, 7, -12, i64::MAX, i64::MIN][next(5)]),
                _ => {
                    let text: String = (0..next(4)).map(|_| pieces[next(pieces.len())]).collect();
                    format!("t,{}", hex(&text))
                }
            };
            fields.push(format!("{},{value}", hex(key)));
        }
        lines.push_str(&fields.join("\t"));
        lines.push('\n');
    }
    fs::write(dir.join("out/log-cases.txt"), &lines).expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = r#"require $argv[1] . '/vendor/autoload.php';
$formatter = new Monolog\Formatter\LineFormatter(null, 'Y-m-d H:i:s', true, true, true);
$processor = new Monolog\Processor\PsrLogMessageProcessor();
$time = new Monolog\JsonSerializableDateTimeImmutable(true, new DateTimeZone('UTC'));
$time = $time->setDate(2026, 1, 2)->setTime(3, 4, 5);
foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) {
    $fields = explode("\t", $line);
    $context = [];
    foreach (array_slice($fields, 2) as $entry) {
        [$key, $type, $value] = explode(',', $entry);
        $context[hex2bin($key)] = match ($type) {
            'n' => null,
            'b' => $value === '1',
            'i' => (int) $value,
            default => hex2bin($value),
        };
    }
    $record = new Monolog\LogRecord($time, 'testing', Monolog\Level::fromName($fields[0]), hex2bin($fields[1]), $context);
    echo bin2hex($formatter->format($processor($record))), "\n";
}"#;
    let run = Command::new(&php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/log-cases.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/log-monolog.txt"), &run.stdout).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/log.rs"), LOG_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-906: seeded addresses, random pieces and near-valid ones, against Laravel's
/// `validateEmail` on the demo site's vendor, with warnings thrown as Laravel's handler
/// throws them. Code points from Unicode 6 only, and no label above ASCII of more than 40
/// bytes, unless the PHP has the intl extension with ICU 79.1 and PCRE2 10.49, which
/// P2R-906 measured; other builds differ there (P2R-60).
#[test]
fn email_is_laravels() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let build = Command::new(&php)
        .arg("-r")
        .arg("echo extension_loaded('intl') ? INTL_ICU_VERSION : 'none', ' ', PCRE_VERSION;")
        .output()
        .expect("PHP runs");
    let measured = String::from_utf8_lossy(&build.stdout).starts_with("79.1 10.49 ");
    let dir = std::env::temp_dir().join(format!("php2rust-email-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut pieces = vec![
        "a", "b", "Z", "x4", "q6", "IPv6", "ipv6", "1", "0", "255", "256", ".", "@", "\"", "\\",
        "(", ")", "[", "]", "-", " ", "\t", ":", "::", ",", ";", "<", ">", "/", "\0", "\u{1}",
        "\u{7f}", "\u{b}", "\u{c}", "!", "#", "_", "+", "'", "=", "?", "{", "}", "~", "\r", "\n",
        "xn--", "xn--zca", "\u{e9}", "\u{fc}", "\u{20ac}", "\u{200b}", "\u{a0}", "\u{17f}",
        "\u{212a}", "\u{bf}", "\u{a1}", "\u{4e2d}", "\u{3000}", "\u{e000}", "\u{301}", "\u{5d0}",
        "\u{3002}", "\u{ad}",
    ];
    let mut repeated = vec!["a", "x."];
    if measured {
        pieces.extend([
            "\u{df}",
            "\u{3c2}",
            "\u{1f600}",
            "\u{378}",
            "\u{ff21}",
            "\u{fb01}",
            "\u{200d}",
            "\u{200c}",
            "\u{627}",
            "\u{2024}",
            "\u{ff0e}",
            "\u{2160}",
            "\u{1e9e}",
            "\u{130}",
            "\u{fdfa}",
            "\u{3300}",
            "\u{88f}",
            "\u{10940}",
        ]);
        repeated.extend([
            "\u{fc}",
            "\u{df}",
            "\u{4e2d}",
            "\u{ff21}",
            "\u{17f}",
            "a\u{2024}",
            "\u{301}",
            "\u{5d0}",
            "\u{200d}",
            "\u{fdfa}",
            "\u{3300}",
            "xn--a",
        ]);
    }
    let words = [
        "ab",
        "x",
        "Z9",
        "\u{fc}ber",
        "q-r",
        "a_b",
        "1",
        "\u{4e2d}\u{6587}",
        "xn--zca",
        "\"q d\"",
        "(c)",
        "[1.2.3.4]",
        "[IPv6::1]",
        "\\@",
    ];
    let mut seed: u64 = 0x2b7e_1516_28ae_d2a6;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let part = |next: &mut dyn FnMut(usize) -> usize, most: usize| -> String {
        (0..1 + next(most))
            .map(|_| {
                if next(12) == 0 {
                    repeated[next(repeated.len())].repeat(5 + next(65))
                } else {
                    pieces[next(pieces.len())].to_owned()
                }
            })
            .collect()
    };
    let values: Vec<String> = (0..20_000)
        .map(|_| match next(4) {
            0 => part(&mut next, 8),
            1 => {
                let word = |next: &mut dyn FnMut(usize) -> usize| {
                    if next(6) == 0 {
                        pieces[next(pieces.len())].to_owned()
                    } else {
                        words[next(words.len())].to_owned()
                    }
                };
                let local: Vec<String> = (0..1 + next(3)).map(|_| word(&mut next)).collect();
                let domain: Vec<String> = (0..1 + next(4)).map(|_| word(&mut next)).collect();
                format!("{}@{}", local.join("."), domain.join("."))
            }
            _ => format!("{}@{}", part(&mut next, 4), part(&mut next, 6)),
        })
        // Another build's `idn_to_ascii` may judge a long label above ASCII otherwise.
        .filter(|value| {
            measured
                || value
                    .split(['.', '@'])
                    .all(|label| label.len() <= 40 || (label.is_ascii() && !label.contains("xn--")))
        })
        .collect();
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    fs::write(
        dir.join("out/email-values.txt"),
        values
            .iter()
            .map(|value| hex(value) + "\n")
            .collect::<String>(),
    )
    .expect("write");
    let script = r#"require $argv[1] . '/vendor/autoload.php';
set_error_handler(function (int $level, string $message, string $file = '', int $line = 0): bool {
    if (in_array($level, [E_DEPRECATED, E_USER_DEPRECATED], true)) {
        return true;
    }
    throw new ErrorException($message, 0, $level, $file, $line);
});
$validator = new Illuminate\Validation\Validator(
    new Illuminate\Translation\Translator(new Illuminate\Translation\ArrayLoader(), 'en'), [], []
);
foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) {
    echo $validator->validateEmail('email', hex2bin($line), []) ? 1 : 0, "\n";
}"#;
    let run = Command::new(&php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("out/email-values.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/email-laravel.txt"), &run.stdout).expect("write");
    // Symfony's `Address` of each value that Laravel's mail passes on, which is every
    // value PHP does not read as false (P2R-918).
    let symfony = r#"ini_set('display_errors', 'stderr');
require $argv[1] . '/vendor/autoload.php';
// Laravel turns a warning into an `ErrorException`, as a request does.
set_error_handler(function (int $level, string $message, string $file = '', int $line = 0): bool {
    if (in_array($level, [E_DEPRECATED, E_USER_DEPRECATED], true)) {
        return true;
    }
    throw new ErrorException($message, 0, $level, $file, $line);
});
foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) {
    $value = hex2bin($line);
    // PHP 8.6's `trim()` also removes a form feed, which P2R-60 lists.
    if (!$value || trim($value) !== trim($value, " \n\r\t\v\0")) {
        echo "skip\n";
        continue;
    }
    try {
        $encoded = (new Symfony\Component\Mime\Address($value))->getEncodedAddress();
        echo 'ok ', bin2hex($encoded), "\n";
    } catch (Throwable $e) {
        echo 'err ', get_class($e), ' ', bin2hex($e->getMessage()), "\n";
    }
}"#;
    let run = Command::new(&php)
        .arg("-r")
        .arg(symfony)
        .arg(&demo)
        .arg(dir.join("out/email-values.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    fs::write(dir.join("out/email-symfony.txt"), &run.stdout).expect("write");
    if measured {
        // The ranges above U+007F that EmailLexer's INVALID_CHARS_REGEX matches.
        let ranges = r#"$start = null;
for ($cp = 0x80; $cp <= 0x110000; $cp++) {
    $plain = $cp < 0x110000 && ($cp < 0xD800 || $cp > 0xDFFF)
        && preg_match('/[^\p{S}\p{C}\p{Cc}]+/iu', mb_chr($cp, 'UTF-8')) === 1;
    if ($plain && $start === null) {
        $start = $cp;
    } elseif (!$plain && $start !== null) {
        printf("0x%X-0x%X\n", $start, $cp - 1);
        $start = null;
    }
}"#;
        let run = Command::new(&php)
            .arg("-r")
            .arg(ranges)
            .output()
            .expect("PHP runs");
        assert!(run.status.success());
        fs::write(dir.join("out/email-plain.txt"), &run.stdout).expect("write");
    }
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/email.rs"), EMAIL_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-917, P2R-918: a mailable outside its form, and a `Mail` call other than the
/// statement that sends one, stop.
#[test]
fn a_mail_outside_its_form_stops() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-mail-stops-{}", std::process::id()));
    let mailable = "app/Mail/NoteReceived.php";
    let controller = "app/Http/Controllers/NoteController.php";
    let form = "NoteReceived.php:18:13: a mailable converts only as a final class with promoted public readonly properties, envelope(), content() and attachments() of P2R-917 (P2R-917)";
    for (file, from, to, expected) in [
        (mailable, "return [];", "return [1];", form),
        (
            mailable,
            "extends Mailable",
            "extends Mailable implements \\Illuminate\\Contracts\\Queue\\ShouldQueue",
            form,
        ),
        (
            mailable,
            "view: 'emails.note-received'",
            "view: 'emails.missing'",
            form,
        ),
        (
            controller,
            "->send(new NoteReceived($letter))",
            "->queue(new NoteReceived($letter))",
            "NoteController.php:66:13: Mail converts only as the statement Mail::to(<address>)->send(new <Mailable>(..)) of P2R-917 (P2R-918)",
        ),
    ] {
        let _ = fs::remove_dir_all(&dir);
        demo_copy(&dir);
        let path = dir.join("app").join(file);
        let text = fs::read_to_string(&path).expect("read");
        assert!(text.contains(from), "{file} holds {from}");
        fs::write(&path, text.replacen(from, to, 1)).expect("write");
        let out = php2rust(&dir, &["app", "-o", "out"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{expected}\n-- in --\n{stderr}");
        assert_eq!(out.status.code(), Some(1));
    }
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-903: a redirect outside its form, and a `with` of a value that is no string, stop;
/// so do an `Http` call and a read of its answer outside P2R-913 and P2R-914.
#[test]
fn a_redirect_outside_its_form_stops() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-redirect-stops-{}", std::process::id()));
    let controller = "app/Http/Controllers/NoteController.php";
    for (from, to, expected) in [
        (
            "->with('status', 'Thanks, your note is with us.');\n        }",
            "->with('status', 3);\n        }",
            "NoteController.php:30:62: ->with() on a redirect converts only of a string literal key and a string value (P2R-903)",
        ),
        (
            "return redirect()->route('note')->with('status', 'Thanks, your note is with us.');\n        }",
            "return redirect('/note');\n        }",
            "NoteController.php:26:21: a page of a controller converts only as one return of view('<name>', compact(..)) or view('<name>', ['<key>' => ..]), or as returns of redirect()->route('<name>') (P2R-781, P2R-903)",
        ),
        (
            "'mood' => ['required', 'in:glad,calm,busy'],",
            "'mood' => ['required', 'email:rfc,dns'],",
            "NoteController.php:33:22: validate() in a site converts only of one literal array of '<key>' => [<rules>], each key of lower-case letters, digits, _ and -, and each rule required, nullable, string, email, min:<n>, max:<n> or in:<a>,.. (P2R-905, P2R-906)",
        ),
        (
            "->withErrors(['check' => self::CHECK_FAILED]);",
            "->withErrors(['check' => 3]);",
            "NoteController.php:55:42: ->withErrors() on a redirect converts only of one literal array of string literal keys and string values (P2R-907)",
        ),
        (
            "$request->only('check'), ['check'",
            "$request->only('name'), ['check'",
            "NoteController.php:42:23: Validator::make() in a site converts only of $request->only('<key>', ..) and a literal array of rules of validate() for those keys, read only by ->fails() (P2R-908)",
        ),
        (
            "if ($checkRules->fails() ||",
            "if ($checkRules === null ||",
            "NoteController.php:26:21: a page of a controller converts only as one return",
        ),
        (
            "Letter::query()->create($validated);",
            "Letter::query()->create($validated);\n        Letter::query()->create(['name' => $validated['name']]);",
            "NoteController.php:26:21: a page of a controller converts only as one return",
        ),
        (
            "'phone' => ['nullable', 'string', 'max:20'],",
            "'phone' => ['nullable', 'max:20'],",
            "NoteController.php:60:19: create converts only with one map of the row's values written [..] (P2R-411)",
        ),
        (
            "'code' => 7,",
            "'code' => 7.5,",
            "NoteController.php:46:27: Log converts only as a statement Log::<level>('<message>', ['<key>' => <value>, ..]) of a string message and string, int, bool or null values (P2R-910)",
        ),
        (
            "Log::error('A note",
            "Log::sum('A note",
            "NoteController.php:58:9: Log converts only as a statement",
        ),
        (
            "->timeout(2)",
            "->timeout(0)",
            "NoteController.php:82:25: Http converts only as $<v> = Http::asForm()->connectTimeout(<n>)->timeout(<n>)->post(<url>, ['<key>' => <value>, ..]) of a string URL and string or null values (P2R-913)",
        ),
        (
            "->connectTimeout(1)",
            "->retry(3)",
            "NoteController.php:82:25: Http converts only as",
        ),
        (
            "'response' => $answer,",
            "'response' => 3,",
            "NoteController.php:82:25: Http converts only as",
        ),
        (
            "$response->status()",
            "$response->body()",
            "NoteController.php:97:81: an HTTP answer converts only through status(), serverError() and json('<key>') === true (P2R-914)",
        ),
        (
            "$response->json('success') === true",
            "$response->json('success.ok') === true",
            "NoteController.php:102:16: an HTTP answer converts only",
        ),
        (
            "catch (ConnectionException $e)",
            "catch (\\Illuminate\\Http\\Client\\RequestException $e)",
            "NoteController.php:90:18: a catch converts only for PHP's built-in exception classes, Exception, Throwable, the exception classes of the input, Laravel's classes of a missing or doubled row and of its HTTP client, and Symfony's mail classes (P2R-214, P2R-392, P2R-420, P2R-913, P2R-918)",
        ),
        (
            "config()->string('services.check.secret')",
            "config()->string('services.check.secret', 3)",
            "NoteController.php:86:33: config()->string() converts only as config()->string('<file>.<key>') or config()->string('<file>.<key>', default: <string>) (P2R-916)",
        ),
        (
            "config()->string('services.check.secret')",
            "config()->string('services.check.secret', fallback: 'x')",
            "NoteController.php:86:33: config()->string() converts only as",
        ),
    ] {
        let _ = fs::remove_dir_all(&dir);
        demo_copy(&dir);
        let file = dir.join("app").join(controller);
        let text = fs::read_to_string(&file).expect("read");
        assert!(text.contains(from), "the controller holds {from}");
        fs::write(&file, text.replacen(from, to, 1)).expect("write");
        let out = php2rust(&dir, &["app", "-o", "out"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{expected}\n-- in --\n{stderr}");
        assert_eq!(out.status.code(), Some(1));
    }
    fs::remove_dir_all(&dir).expect("clean up");
}

/// A copy of the demo site in `dir/app`, without its `storage/` and with its `vendor/`
/// linked, for a test that changes its files.
fn demo_copy(dir: &Path) {
    fn copy(from: &Path, to: &Path, top: bool) {
        fs::create_dir_all(to).expect("mkdir");
        for entry in fs::read_dir(from).expect("read a directory").flatten() {
            let name = entry.file_name();
            if top && (name == "vendor" || name == "storage" || name == "node_modules") {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                copy(&path, &to.join(&name), false);
            } else {
                fs::copy(&path, to.join(&name)).expect("copy a file");
            }
        }
    }
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    copy(&demo, &dir.join("app"), true);
    std::os::unix::fs::symlink(demo.join("vendor"), dir.join("app/vendor")).expect("link vendor");
}

/// P2R-798, P2R-799: a paginator outside its forms, a relation chain whose column the pivot
/// table has too, and `links()` without the site's own pagination view each stop.
#[test]
fn a_paginator_outside_its_forms_stops() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-pager-stops-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    demo_copy(&dir);
    let edit = |path: &str, from: &str, to: &str| {
        let file = dir.join("app").join(path);
        let text = fs::read_to_string(&file).expect("read");
        assert!(text.contains(from), "{path} holds {from}");
        fs::write(&file, text.replacen(from, to, 1)).expect("write");
    };
    let controller = "app/Http/Controllers/PageController.php";
    // The written scope's `created_at` is a column of the pivot table too.
    edit(
        controller,
        "->pages()\n            ->noted()",
        "->pages()\n            ->written()",
    );
    edit(
        controller,
        "->paginate(1);\n\n        return view('pages.index', compact('pages'));",
        "->paginate(0);\n\n        return view('pages.index', compact('pages'));",
    );
    edit(
        "resources/views/pages/index.blade.php",
        "<ol>",
        "<p>{{ $pages->total() }}</p>\n<ol>",
    );
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    for expected in [
        "PageController.php:54:18: paginate() converts only in a site, with one int literal of 1 or more (P2R-798)",
        "PageController.php:88:18: the column created_at is in both tables of the relation's join, which SQLite refuses as ambiguous, so Laravel answers 500 (P2R-799)",
        "index.blade.php:12:7: a paginator converts only in a foreach without a key, in hasPages() and in links() without arguments, and its links only in hasPages(), onFirstPage(), hasMorePages(), currentPage(), previousPageUrl() and nextPageUrl() (P2R-798)",
    ] {
        assert!(stderr.contains(expected), "{expected}\n-- in --\n{stderr}");
    }
    assert_eq!(out.status.code(), Some(1));
    assert!(!dir.join("out").exists(), "a crate was written");
    // Without the site's own pagination view, `links()` has no view to render.
    fs::remove_dir_all(&dir).expect("clean up");
    demo_copy(&dir);
    fs::remove_file(dir.join("app/resources/views/vendor/pagination/tailwind.blade.php"))
        .expect("remove the pagination view");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let expected = "index.blade.php:20:8: links() converts only where the site has its own resources/views/vendor/pagination/tailwind.blade.php, because Laravel's own view uses forms the tool does not convert (P2R-798)";
    assert!(stderr.contains(expected), "{expected}\n-- in --\n{stderr}");
    assert_eq!(out.status.code(), Some(1));
    // A where of another indexed column may make SQLite walk that index (P2R-793).
    fs::remove_dir_all(&dir).expect("clean up");
    demo_copy(&dir);
    let file = dir.join("app").join(controller);
    let text = fs::read_to_string(&file).expect("read");
    fs::write(
        &file,
        text.replacen(
            "->orderByDesc('created_at')",
            "->where('title', 'Entry 3')->orderByDesc('created_at')",
            1,
        ),
    )
    .expect("write");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let expected = "PageController.php:54:18: the order of rows with equal created_at depends on the index SQLite picks, because a link of this chain is not a where of a column without an index or of created_at itself (P2R-793)";
    assert!(stderr.contains(expected), "{expected}\n-- in --\n{stderr}");
    assert_eq!(out.status.code(), Some(1));
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The locale settings of the translation test, as `APP_LOCALE` and `APP_FALLBACK_LOCALE`;
/// an empty value leaves the variable unset (P2R-796). The first is English, and
/// `TRANSLATION_TEST` lists the same settings.
const LOCALES: [(&str, &str); 6] = [
    ("", ""),
    ("en", "en"),
    ("nl", ""),
    ("nl", "en"),
    ("en", "nl"),
    ("nl", "nl"),
];

/// The keys of the translation test: lines of three groups and a key no file holds.
const TRANSLATED_KEYS: [&str; 5] = [
    "pagination.next",
    "pagination.previous",
    "auth.failed",
    "passwords.reset",
    "Pagination Navigation",
];

const TRANSLATION_TEST: &str = r#"
#[test]
fn every_line_is_laravels() {
    let keys = std::fs::read_to_string("keys.txt").expect("keys.txt");
    let keys: Vec<&str> = keys.lines().collect();
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    let mut answers = laravel.lines();
    let mut english = Vec::new();
    let mut wrong = Vec::new();
    for (locale, fallback) in [("", ""), ("en", "en"), ("nl", ""), ("nl", "en"), ("en", "nl"), ("nl", "nl")] {
        // SAFETY: the test runs alone in its process, so no thread reads the environment.
        unsafe {
            for (name, value) in [("APP_LOCALE", locale), ("APP_FALLBACK_LOCALE", fallback)] {
                if value.is_empty() {
                    std::env::remove_var(name);
                } else {
                    std::env::set_var(name, value);
                }
            }
        }
        for (at, key) in keys.iter().enumerate() {
            let php = answers.next().expect("an answer").to_owned();
            // Laravel's own lines, from the first setting, which is English.
            if english.len() < keys.len() {
                english.push(php.clone());
            }
            let rust = app::php2rust::web::english_line(&english[at], key);
            if rust != php {
                wrong.push(format!("{locale:?} {fallback:?} {key}: PHP {php:?}, Rust {rust:?}"));
            }
        }
    }
    assert!(answers.next().is_none());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
"#;

/// P2R-796: the line `__()` gives for a key of Laravel's English files, or the key itself,
/// under each locale setting, against Laravel on the demo site.
#[test]
fn translations_are_laravels() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-lang-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::write(dir.join("out/keys.txt"), TRANSLATED_KEYS.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; $app = require $argv[1] . '/bootstrap/app.php'; $app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap(); foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $key) { echo __($key), \"\\n\"; }";
    let mut laravel = Vec::new();
    for (locale, fallback) in LOCALES {
        let mut command = Command::new(&php);
        command
            .arg("-r")
            .arg(script)
            .arg(&demo)
            .arg(dir.join("out/keys.txt"))
            .env(
                "APP_KEY",
                "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=",
            )
            .env("APP_ENV", "testing");
        for (name, value) in [("APP_LOCALE", locale), ("APP_FALLBACK_LOCALE", fallback)] {
            if value.is_empty() {
                command.env_remove(name);
            } else {
                command.env(name, value);
            }
        }
        let run = command.output().expect("PHP runs");
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        laravel.extend(run.stdout);
    }
    fs::write(dir.join("out/laravel.txt"), &laravel).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/lang.rs"), TRANSLATION_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

const STORAGE_FUZZ_TEST: &str = r#"
#[test]
fn every_storage_url_is_laravels() {
    let unhex = |text: &str| String::from_utf8((0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex")).collect()).expect("UTF-8");
    let values = std::fs::read_to_string("values.txt").expect("values.txt");
    let laravel = std::fs::read_to_string("laravel.txt").expect("laravel.txt");
    let mut answers = laravel.lines();
    let mut wrong = Vec::new();
    for disk in ["local", "public"] {
        for url in ["", "https://example.test", "https://example.test/sub/"] {
            // SAFETY: the test runs alone in its process, so no thread reads the environment.
            unsafe {
                std::env::set_var("FILESYSTEM_DISK", disk);
                if url.is_empty() {
                    std::env::remove_var("APP_URL");
                } else {
                    std::env::set_var("APP_URL", url);
                }
            }
            for value in values.lines() {
                let path = unhex(value);
                let php = unhex(answers.next().expect("an answer"));
                let rust = app::php2rust::web::storage_url(&path);
                if rust != php {
                    wrong.push(format!("{disk} {url:?} {path:?}\n  PHP  {php:?}\n  Rust {rust:?}"));
                }
            }
        }
    }
    assert!(answers.next().is_none());
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
    // SAFETY: as above.
    unsafe {
        std::env::set_var("FILESYSTEM_DISK", "s3");
        std::env::set_var("APP_KEY", "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=");
    }
    let refused = app::php2rust::web::start().expect_err("an s3 disk");
    assert!(refused.contains("config filesystems.default gives"), "{refused}");
}
"#;

/// P2R-785: `Storage::url()` gives Laravel's URL for seeded paths under the `local` and
/// `public` disks and three values of `APP_URL`, checked against PHP, and the server ends
/// at start on a disk that is not local.
#[test]
fn storage_urls_are_laravels() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("php2rust-storage-fuzz-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    std::os::unix::fs::symlink(&demo, dir.join("app")).expect("link the demo site");
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pieces = [
        "a", "posts", "/", "//", "public", "public/", "storage", ".", "..", " ", "%", "?", "#",
        "\u{e9}", "x.png", "-", "_",
    ];
    let mut seed: u64 = 0x2f69_3c1e_8d54_b7a3;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut values: Vec<String> =
        vec![String::new(), "public/x".to_owned(), "/public/x".to_owned()];
    values.extend((0..150).map(|_| {
        (0..1 + next(5))
            .map(|_| pieces[next(pieces.len())])
            .collect::<String>()
    }));
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    fs::write(
        dir.join("out/values.txt"),
        values
            .iter()
            .map(|value| hex(value) + "\n")
            .collect::<String>(),
    )
    .expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; $app = require $argv[1] . '/bootstrap/app.php'; $app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap(); foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { echo bin2hex(Illuminate\\Support\\Facades\\Storage::url(hex2bin($line))), \"\\n\"; }";
    let mut laravel = Vec::new();
    for disk in ["local", "public"] {
        for url in ["", "https://example.test", "https://example.test/sub/"] {
            let mut command = Command::new(&php);
            command
                .arg("-r")
                .arg(script)
                .arg(&demo)
                .arg(dir.join("out/values.txt"))
                .env(
                    "APP_KEY",
                    "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=",
                )
                .env("APP_ENV", "testing")
                .env("FILESYSTEM_DISK", disk)
                .env_remove("APP_URL");
            if !url.is_empty() {
                command.env("APP_URL", url);
            }
            let run = command.output().expect("PHP runs");
            assert!(
                run.status.success(),
                "{}",
                String::from_utf8_lossy(&run.stderr)
            );
            laravel.extend(run.stdout);
        }
    }
    fs::write(dir.join("out/laravel.txt"), &laravel).expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/storage.rs"), STORAGE_FUZZ_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-751: `site_config()` gives what Laravel's `config()` gives for each evaluated key, on
/// a site whose own `config/session.php` sets two keys over Laravel's copy, for seeded
/// values of the variables, checked against PHP.
#[test]
fn the_site_config_evaluates_as_laravel_does() {
    let session = "<?php\n\nuse Illuminate\\Support\\Str;\n\nreturn [\n    'lifetime' => (int) env('SESSION_LIFETIME', 120),\n    'cookie' => env('SESSION_COOKIE', Str::slug((string) env('APP_NAME', 'laravel')) . '-session'),\n];\n";
    let Some(dir) = site("config-fuzz", |root| {
        let vendor =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site/vendor");
        fs::remove_dir_all(root.join("vendor")).expect("the copied vendor files");
        std::os::unix::fs::symlink(vendor, root.join("vendor")).expect("link vendor");
        let file = root.join("config/session.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, session).expect("write");
    }) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Laravel writes its package manifest there when it boots.
    fs::create_dir_all(dir.join("app/bootstrap/cache")).expect("mkdir");
    let values = [
        "",
        "true",
        "(TRUE)",
        "false",
        "null",
        "(null)",
        "empty",
        "\"quoted\"",
        "'q'",
        "0",
        "1",
        "120",
        "-5",
        "abc",
        "My App",
        "my-app",
        "x_Y z",
        "a,b",
        ",,",
        "lax",
        "database",
        "sessions",
        "/",
    ];
    let mut state: u64 = 0x0000_0000_c0f1_6001;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; $app = require $argv[1] . '/bootstrap/app.php'; $app->make(Illuminate\\Contracts\\Console\\Kernel::class)->bootstrap(); function enc($v) { if ($v === null) { return 'n'; } if (is_bool($v)) { return 'b' . (int) $v; } if (is_int($v)) { return 'i' . $v; } if (is_string($v)) { return 's' . bin2hex($v); } if (is_array($v)) { return 'l(' . implode(',', array_map('enc', array_values($v))) . ')'; } return '?'; } echo implode(' ', array_map(fn ($key) => enc(config($key)), explode(',', $argv[2])));";
    let (mut sets, mut answers) = (Vec::new(), Vec::new());
    for _ in 0..240 {
        let mut set: Vec<(&str, &str)> = Vec::new();
        for _ in 0..next(5) {
            let name = CONFIG_VARIABLES[next(CONFIG_VARIABLES.len())];
            if set.iter().all(|(other, _)| *other != name) {
                set.push((name, values[next(values.len())]));
            }
        }
        let mut run = Command::new(&php);
        run.arg("-r")
            .arg(script)
            .arg(dir.join("app"))
            .arg(EVALUATED_KEYS.join(","));
        for name in CONFIG_VARIABLES {
            run.env_remove(name);
        }
        for (name, value) in &set {
            run.env(name, value);
        }
        let run = run.output().expect("PHP runs");
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        sets.push(
            set.iter()
                .map(|(name, value)| format!("{name}={}", hex(value.as_bytes())))
                .collect::<Vec<_>>()
                .join(" "),
        );
        answers.push(String::from_utf8_lossy(&run.stdout).into_owned());
    }
    fs::write(dir.join("out/names.txt"), CONFIG_VARIABLES.join(" ")).expect("write");
    fs::write(dir.join("out/variables.txt"), sets.join("\n") + "\n").expect("write");
    fs::write(dir.join("out/laravel.txt"), answers.join("\n") + "\n").expect("write");
    fs::create_dir_all(dir.join("out/tests")).expect("mkdir");
    fs::write(dir.join("out/tests/config.rs"), CONFIG_FUZZ_TEST).expect("write");
    cargo_test(&dir);
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The crate test of `a_site_config_is_evaluated_at_start`: the cookie takes the site's
/// name, and a session driver the server does not serve ends the start.
const CONFIG_TEST: &str = r#"
#[test]
fn the_config_names_the_cookie_and_refuses_a_driver() {
    use app::php2rust::web::setting::{Value, slug, snake};
    // SAFETY: this crate's one test sets the variables on this thread only.
    unsafe {
        std::env::set_var("APP_KEY", "base64:cGhwMnJ1c3Qtc2l0ZS1kZW1vLWFwcC1rZXktMzJieXQ=");
        std::env::set_var("APP_NAME", "My Shop");
        std::env::set_var("SESSION_DRIVER", "file");
    }
    assert_eq!(
        app::php2rust::web::start(),
        Err("config session.driver gives 'file', which a converted site does not serve (P2R-752)".to_owned())
    );
    unsafe {
        std::env::remove_var("SESSION_DRIVER");
        std::env::set_var("SENTRY_DSN", "https://key@sentry.example.test/1");
    }
    assert_eq!(
        app::php2rust::web::start(),
        Err("config sentry.dsn gives a value that is set, which a converted site does not serve (P2R-752)".to_owned())
    );
    unsafe {
        std::env::remove_var("SENTRY_DSN");
        std::env::set_var("APP_TIMEZONE", "Europe/Amsterdam");
    }
    assert_eq!(
        app::php2rust::web::start(),
        Err("config app.timezone gives 'Europe/Amsterdam', which a converted site does not serve (P2R-752)".to_owned())
    );
    unsafe { std::env::remove_var("APP_TIMEZONE") };
    assert_eq!(app::php2rust::web::start(), Ok(()));
    let values = app::php2rust::routes::site_config().expect("the config");
    let cookie = values.iter().find(|(key, _)| *key == "session.cookie").map(|(_, value)| value.clone());
    assert_eq!(cookie, Some(Value::Text("my-shop-session".to_owned())));
    assert_eq!(slug(Value::Text("x-Y z_W".to_owned()), "_"), Ok(Value::Text("x_y_z_w".to_owned())));
    assert_eq!(snake(Value::Text("x-Y z_W".to_owned())), Ok(Value::Text("x-_y_z__w".to_owned())));
    assert!(snake(Value::Text("caf\u{e9}".to_owned())).is_err());
}
"#;

/// P2R-919: an admin panel whose provider names its path stays in PHP: its files and the
/// user model only it reads are left out, and the site converts.
#[test]
fn an_admin_panel_behind_a_split_deployment_is_left_out() {
    let Some(dir) = site("split", |root| {
        for (path, text) in [
            (
                "app/Filament/Resources/NoteResource.php",
                "<?php\n\nnamespace App\\Filament\\Resources;\n\nfinal class NoteResource extends Missing {}\n",
            ),
            (
                "app/Providers/Filament/AdminPanelProvider.php",
                "<?php\n\nnamespace App\\Providers\\Filament;\n\nfinal class AdminPanelProvider extends Missing\n{\n    public function panel($panel)\n    {\n        return $panel->default()->id('admin')->path('manage');\n    }\n}\n",
            ),
            (
                "app/Models/User.php",
                "<?php\n\nnamespace App\\Models;\n\nuse Filament\\Models\\Contracts\\FilamentUser;\nuse Illuminate\\Foundation\\Auth\\User as Authenticatable;\n\nclass User extends Authenticatable implements FilamentUser\n{\n}\n",
            ),
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            fs::write(file, text).expect("write");
        }
    }) else {
        return;
    };
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let written = fs::read_to_string(dir.join("out/lib.rs")).unwrap_or_default();
    assert!(!written.contains("AdminPanelProvider") && !written.contains("NoteResource"));
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-728: each file of an admin panel on Filament stops by name and is not converted,
/// and a provider that names no path stops by P2R-919.
#[test]
fn an_admin_panel_on_filament_stops() {
    let Some(dir) = site("panel", |root| {
        for path in [
            "app/Filament/Resources/NoteResource.php",
            "app/Providers/Filament/AdminPanelProvider.php",
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
            fs::write(
                file,
                "<?php\n\nnamespace App\\Panel;\n\nfinal class Note extends Missing {}\n",
            )
            .expect("write");
        }
    }) else {
        return;
    };
    let message = "an admin panel built on Filament does not convert, because its behaviour lives in vendor/filament and vendor/livewire, which php2rust does not convert (P2R-728)";
    stops(
        &dir,
        &format!(
            "app/app/Filament/Resources/NoteResource.php:1:1: {message}\napp/app/Providers/Filament/AdminPanelProvider.php:1:1: the admin panel's provider names its path only as ->path('<prefix>') of a string literal (P2R-919)\n"
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-720: a site app's `bootstrap/app.php` with a middleware call stops.
#[test]
fn a_site_bootstrap_outside_its_form_stops() {
    let from = "        //\n    })\n    ->withExceptions";
    // `trustProxies`, `prepend` and `append` read (P2R-730); this call does not.
    let to = "        $middleware->redirectGuestsTo('/login');\n    })\n    ->withExceptions";
    let Some(dir) = site("bootstrap", |root| {
        replace(root, "bootstrap/app.php", from, to)
    }) else {
        return;
    };
    let text = SITE_BOOTSTRAP.replacen(from, to, 1);
    stops(
        &dir,
        &format!(
            "app/bootstrap/app.php:{}: this is outside the form of bootstrap/app.php that the tool reads (P2R-701)\n",
            at(&text, "redirectGuestsTo")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-720: `routes/console.php` with another command stops, and without `commands:` it is
/// a file the app does not convert.
#[test]
fn a_console_file_outside_its_form_stops() {
    let Some(dir) = site("console", |root| {
        replace(root, "routes/console.php", "'inspire'", "'greet'");
    }) else {
        return;
    };
    let text = fs::read_to_string(dir.join("app/routes/console.php")).expect("console.php");
    stops(
        &dir,
        &format!(
            "app/routes/console.php:{}: this is outside the form of routes/console.php that the tool reads (P2R-720)\n",
            at(&text, "'greet'")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
    let from = "        commands: __DIR__ . '/../routes/console.php',\n";
    let Some(dir) = site("console-unnamed", |root| {
        replace(root, "bootstrap/app.php", from, "");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/routes/console.php:1:1: a Laravel app converts no PHP file at this path (P2R-700)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-721: a closure that answers another status, and a `where` on a redirect, stop.
#[test]
fn a_web_route_outside_its_form_stops() {
    let from = "response('', 410))->where";
    let to = "response('', 404))->where";
    let Some(dir) = site("web", |root| replace(root, "routes/web.php", from, to)) else {
        return;
    };
    let text = SITE_WEB.replacen(from, to, 1);
    stops(
        &dir,
        &format!(
            "app/routes/web.php:{}: this is outside the form of routes/web.php that the tool reads (P2R-721)\n",
            at(&text, "404")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
    let from = "'/posts');";
    let to = "'/posts')->where('x', '.*');";
    let Some(dir) = site("web-where", |root| {
        replace(root, "routes/web.php", from, to)
    }) else {
        return;
    };
    let text = SITE_WEB.replacen(from, to, 1);
    stops(
        &dir,
        &format!(
            "app/routes/web.php:{}: this is outside the form of routes/web.php that the tool reads (P2R-721)\n",
            at(&text, "'x'")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-727: a `lang/` directory, a Blade directive outside the compiled forms, and a view
/// of the app's own stop; P2R-700 names the view.
#[test]
fn a_site_view_outside_its_forms_stops() {
    let Some(dir) = site("lang", |root| {
        fs::create_dir_all(root.join("lang/en")).expect("mkdir");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/lang: a site app converts only without a lang directory, whose translations __() would read (P2R-727)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
    let view = "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/views/404.blade.php";
    let Some(dir) = site("view", |root| {
        replace(
            root,
            view,
            "@section('code', '404')",
            "@foreach ($codes as $code)",
        );
    }) else {
        return;
    };
    let text = fs::read_to_string(dir.join("app").join(view)).expect("the view");
    stops(
        &dir,
        &format!(
            "app/{view}:{}: this Blade view is outside the forms the tool compiles (P2R-727)\n",
            at(&text, "@foreach")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
    let Some(dir) = site("own-view", |root| {
        // The site serves its own 404, 419 and 500 and never answers 403, 429 or 503;
        // another status's own view stops.
        let file = root.join("resources/views/errors/402.blade.php");
        fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
        fs::write(file, "<p>Broken</p>\n").expect("write");
    }) else {
        return;
    };
    stops(
        &dir,
        "app/resources/views/errors/402.blade.php:1:1: a site's own error view replaces Laravel's, which the converted site does not serve yet (P2R-760)\n",
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// P2R-760, P2R-761: a site's own views lower to PHP, and a stop in a view prints the
/// view's own line and column: a directive the lowering does not read, a value `e()` does
/// not take, and a converter's stop in a copied expression.
#[test]
fn a_site_view_stops_at_its_own_line() {
    let layout = "@props(['title' => 'Example'])\n<title>{{ $title }}</title>\n{{ $slot }}\n";
    let page = "<x-layouts.page title=\"Start\">\n    @switch(1)\n</x-layouts.page>\n";
    let views = |page: &'static str| {
        move |root: &Path| {
            // Laravel's `Request` and helpers, which the lowered views name.
            let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/differential/apps/site/vendor");
            fs::remove_dir_all(root.join("vendor")).expect("the copied vendor files");
            std::os::unix::fs::symlink(vendor, root.join("vendor")).expect("link vendor");
            for (path, text) in [
                ("resources/views/components/layouts/page.blade.php", layout),
                ("resources/views/pages/start.blade.php", page),
            ] {
                let file = root.join(path);
                fs::create_dir_all(file.parent().expect("a parent")).expect("mkdir");
                fs::write(file, text).expect("write");
            }
            // A route names the page, so it is rendered and lowered (P2R-760).
            let routes =
                format!("{SITE_WEB}Route::get('/start', static fn() => view('pages.start'));\n");
            fs::write(root.join("routes/web.php"), routes).expect("write");
        }
    };
    let Some(dir) = site("view-directive", views(page)) else {
        return;
    };
    stops(
        &dir,
        &format!(
            "app/resources/views/pages/start.blade.php:{}: this Blade form is outside the forms the tool lowers (P2R-760)\n",
            at(page, "@switch")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
    let page = "<x-layouts.page>\n    <p>{{ 1.5 }} and {{ $missing }}</p>\n</x-layouts.page>\n";
    let Some(dir) = site("view-values", views(page)) else {
        return;
    };
    stops(
        &dir,
        &format!(
            "app/resources/views/pages/start.blade.php:{}: a view converts e() only of a string and route() only of a route's name (P2R-761)\napp/resources/views/pages/start.blade.php:{}: the variable $missing is not assigned on every path to this read (P2R-34)\n",
            at(page, "1.5 }}"),
            at(page, "$missing")
        ),
    );
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The header and body writing of a site crate's mail module (P2R-918), with entry points
/// for the fuzz.
mod mail_header {
    #![allow(dead_code)]
    include!("../src/convert/helper_code/mail_header.rs");

    pub fn subject(text: &[u8]) -> Vec<u8> {
        header_line("Subject", &encode_words("Subject", text))
    }

    pub fn list(name: &str, addresses: &[&str]) -> Vec<u8> {
        header_line(name, addresses.join(", ").as_bytes())
    }

    pub fn body(text: &str) -> String {
        canonical_lines(text)
    }

    pub fn qp(text: &[u8]) -> Vec<u8> {
        qp_body(text)
    }

    pub fn date(seconds: i64) -> String {
        rfc2822(seconds)
    }
}

/// P2R-918: the Subject, To and Date headers and the body of the `log` transport are what
/// symfony/mime writes, for seeded subjects of words, spaces, tabs, line breaks, control
/// bytes, characters above ASCII and bytes that are no UTF-8, seeded address lists, bodies
/// and times, checked against the demo's vendor.
#[test]
fn a_mail_is_written_as_symfony_writes_it() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let pieces: [&[u8]; 30] = [
        b"A",
        b"new",
        b"note",
        b"from",
        b" ",
        b"  ",
        b"\t",
        b"\r\n",
        b"\n",
        b"\r",
        b"=",
        b"?",
        b"_",
        b"=?utf-8?Q?x?=",
        b"\xc3\xa9",
        b"\xe4\xb8\xad",
        b"\xf0\x9f\x98\x80",
        b"\x01",
        b"\x7f",
        b"\xff",
        b"\xc3",
        b"\x80\x80",
        b"(",
        b")",
        b"\"",
        b"averyveryveryveryveryverylongword",
        b"!*+-/",
        b",",
        b"0",
        b"\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9\xc3\xa9",
    ];
    let mut state: u64 = 0x0000_0000_5109_1800;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let subjects: Vec<Vec<u8>> = (0..3000)
        .map(|_| {
            (0..next(12))
                .flat_map(|_| pieces[next(pieces.len())].to_vec())
                .collect()
        })
        .collect();
    let words = ["a", "bb", "studio", "x.y", "long-name", "z9"];
    let lists: Vec<Vec<String>> = (0..300)
        .map(|_| {
            (0..1 + next(5))
                .map(|_| {
                    format!(
                        "{}@{}.test",
                        words[next(words.len())].repeat(1 + next(4)),
                        words[next(words.len())]
                    )
                })
                .collect()
        })
        .collect();
    let bodies: Vec<String> = (0..500)
        .map(|_| {
            let parts = [
                "<p>", "x", " ", "\t", "\n", "\r", "\r\n", "=", "\u{e9}", "a b ", "</p>", "\n\r",
            ];
            (0..next(30)).map(|_| parts[next(parts.len())]).collect()
        })
        .collect();
    let times: Vec<i64> = (0..300)
        .map(|_| i64::try_from(next(4_102_444_800)).expect("fits"))
        .collect();
    let mut lines = Vec::new();
    lines.extend(subjects.iter().map(|subject| format!("s {}", hex(subject))));
    lines.extend(
        lists
            .iter()
            .map(|list| format!("l {}", hex(list.join(",").as_bytes()))),
    );
    lines.extend(
        bodies
            .iter()
            .map(|body| format!("b {}", hex(body.as_bytes()))),
    );
    lines.extend(times.iter().map(|time| format!("d {time}")));
    // Quoted-printable bodies: the seeded bodies, and long lines of words, UTF-8 and
    // spaces before line breaks, which reach the 75-byte wrap at every offset.
    let mut encoded_bodies: Vec<Vec<u8>> =
        bodies.iter().map(|body| body.as_bytes().to_vec()).collect();
    for length in 60..90 {
        for piece in ["a", "\u{e9}", "\u{4e2d}", "\u{1f600}", " ", "=", "\t"] {
            let mut body = "x".repeat(length);
            body.push_str(piece);
            body.push_str(" \r\nnext line\n\r.dot\r\n");
            encoded_bodies.push(body.into_bytes());
        }
    }
    lines.extend(encoded_bodies.iter().map(|body| format!("q {}", hex(body))));
    let dir = std::env::temp_dir().join(format!("php2rust-mail-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("cases.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php';
use Symfony\\Component\\Mime\\Address;
use Symfony\\Component\\Mime\\Encoder\\QpContentEncoder;
use Symfony\\Component\\Mime\\Header\\DateHeader;
use Symfony\\Component\\Mime\\Header\\MailboxListHeader;
use Symfony\\Component\\Mime\\Header\\UnstructuredHeader;
foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) {
    [$kind, $value] = explode(' ', $line, 2) + [1 => ''];
    $out = match ($kind) {
        's' => (new UnstructuredHeader('Subject', hex2bin($value)))->toString(),
        'l' => (new MailboxListHeader('To', array_map(static fn (string $a): Address => new Address($a), explode(',', hex2bin($value)))))->toString(),
        'b' => quoted_printable_decode((new QpContentEncoder())->encodeString(hex2bin($value))),
        'd' => (new DateHeader('Date', new DateTimeImmutable('@' . $value)))->getBodyAsString(),
        'q' => (new QpContentEncoder())->encodeString(hex2bin($value)),
    };
    echo bin2hex($out), \"\\n\";
}";
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("cases.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let answers: Vec<String> = String::from_utf8_lossy(&run.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(answers.len(), lines.len(), "one answer per case");
    let mut answers = answers.iter();
    let mut encoded = 0;
    for subject in &subjects {
        let php = answers.next().expect("an answer");
        let rust = hex(&mail_header::subject(subject));
        encoded += usize::from(rust.contains("3d3f7574662d383f513f"));
        assert_eq!(&rust, php, "subject {:?}", String::from_utf8_lossy(subject));
    }
    // A control: the fuzz must reach encoded words, or it checks only plain subjects.
    assert!(encoded > 500, "{encoded} subjects encoded");
    for list in &lists {
        let addresses: Vec<&str> = list.iter().map(String::as_str).collect();
        let rust = hex(&mail_header::list("To", &addresses));
        assert_eq!(&rust, answers.next().expect("an answer"), "list {list:?}");
    }
    for body in &bodies {
        let rust = hex(mail_header::body(body).as_bytes());
        assert_eq!(&rust, answers.next().expect("an answer"), "body {body:?}");
    }
    for time in &times {
        let rust = hex(mail_header::date(*time).as_bytes());
        assert_eq!(&rust, answers.next().expect("an answer"), "time {time}");
    }
    for body in &encoded_bodies {
        let rust = hex(&mail_header::qp(body));
        assert_eq!(
            &rust,
            answers.next().expect("an answer"),
            "qp body {:?}",
            String::from_utf8_lossy(body)
        );
    }
    fs::remove_dir_all(&dir).expect("clean up");
}

/// The JSON check of an answer, as the client module of a site crate holds it (P2R-914).
mod answer_json {
    include!("../src/convert/helper_code/answer_json.rs");
}

/// P2R-914: `json_true` gives what Laravel's `$response->json('success') === true` gives,
/// for seeded bodies built from JSON pieces, broken ones included, and for nesting at
/// PHP's depth limit, checked against the demo's vendor packages.
#[test]
fn an_answer_reads_json_as_laravel_does() {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/differential/apps/site");
    if !demo.join("vendor/autoload.php").is_file() {
        return;
    }
    let pieces: [&[u8]; 40] = [
        b"{",
        b"}",
        b"[",
        b"]",
        b":",
        b",",
        b" ",
        b"\n",
        b"\t",
        b"\r",
        b"\"success\"",
        b"\"succ\\u0065ss\"",
        b"\"x\"",
        b"\"\"",
        b"true",
        b"false",
        b"null",
        b"TRUE",
        b"1",
        b"0",
        b"-0.5e3",
        b"01",
        b"1.",
        b".5",
        b"1e",
        b"\"\\u00e9\"",
        b"\"\\ud800\"",
        b"\"\\ud83d\\ude00\"",
        b"\"\\udc00\"",
        b"\"\\x\"",
        b"\"\x01\"",
        b"\"\xff\"",
        b"\"\xc3\xa9\"",
        b"\"\xed\xa0\x80\"",
        b"\xef\xbb\xbf",
        b"\"a\\\"b\"",
        b"\"success\":true",
        b"{\"success\":true}",
        b"\"success\":",
        b"\"\\/\"",
    ];
    let mut state: u64 = 0x0000_0000_5109_1400;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).expect("fits") % bound
    };
    let mut bodies: Vec<Vec<u8>> = (0..4000)
        .map(|_| {
            let mut body = b"{\"success\":true}".to_vec();
            for _ in 0..next(4) {
                let at = next(body.len() + 1);
                if next(3) == 0 && at < body.len() {
                    body.remove(at);
                } else {
                    let piece = pieces[next(pieces.len())];
                    body.splice(at..at, piece.iter().copied());
                }
            }
            body
        })
        .collect();
    for depth in [510, 511, 512, 513] {
        let mut body = b"{\"success\":true,\"d\":".to_vec();
        body.extend(std::iter::repeat_n(b'[', depth));
        body.extend(std::iter::repeat_n(b']', depth));
        body.push(b'}');
        bodies.push(body);
    }
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let dir = std::env::temp_dir().join(format!("php2rust-answer-json-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let lines: Vec<String> = bodies.iter().map(|body| hex(body)).collect();
    fs::write(dir.join("bodies.txt"), lines.join("\n") + "\n").expect("write");
    let php = std::env::var("PHP2RUST_PHP").unwrap_or_else(|_| "php".to_owned());
    let script = "require $argv[1] . '/vendor/autoload.php'; foreach (file($argv[2], FILE_IGNORE_NEW_LINES) as $line) { $answer = new Illuminate\\Http\\Client\\Response(new GuzzleHttp\\Psr7\\Response(200, [], hex2bin($line))); echo $answer->json('success') === true ? '1' : '0'; }";
    let run = Command::new(php)
        .arg("-r")
        .arg(script)
        .arg(&demo)
        .arg(dir.join("bodies.txt"))
        .output()
        .expect("PHP runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let verdicts = String::from_utf8_lossy(&run.stdout).into_owned();
    assert_eq!(verdicts.len(), bodies.len(), "one verdict per body");
    let trues = verdicts.bytes().filter(|byte| *byte == b'1').count();
    // A control: the fuzz must reach both verdicts, or it checks nothing.
    assert!(
        trues > 100 && trues < bodies.len() - 100,
        "{trues} true of {}",
        bodies.len()
    );
    for (body, verdict) in bodies.iter().zip(verdicts.bytes()) {
        assert_eq!(
            answer_json::json_true(body, "success"),
            verdict == b'1',
            "body {:?}",
            String::from_utf8_lossy(body)
        );
    }
    fs::remove_dir_all(&dir).expect("clean up");
}
