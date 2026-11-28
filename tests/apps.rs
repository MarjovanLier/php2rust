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
        ("routes/api.php", "<?php\n\ndeclare(strict_types=1);\n"),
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
    let dir = app("converts", |_| {});
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(dir.join("out/lib.rs").is_file());
    fs::remove_dir_all(&dir).expect("clean up");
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
    let out = php2rust(&dir, &["app", "-o", "out"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
        "demo/database/",
    ] {
        assert!(!stderr.contains(read), "{read} stops:\n{stderr}");
    }
    let _ = fs::remove_dir_all(&out);
}
