//! The WordPress corpus stays out of the repository (P2R-624), and the stop report counts a
//! corpus as section 54 says (P2R-621, P2R-623). The real release is never fetched here: the
//! report runs on a small corpus written by hand, in a temporary directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn no_tracked_file_lies_under_corpus() {
    let ignore = fs::read_to_string(format!("{ROOT}/.gitignore")).expect(".gitignore is committed");
    assert!(
        ignore.lines().any(|line| line.trim() == "/corpus/"),
        ".gitignore does not list /corpus/ (P2R-624)"
    );
    // A checkout owned by another user, as in the CI container, needs safe.directory.
    let out = Command::new("git")
        .args([
            "-c",
            "safe.directory=*",
            "-C",
            ROOT,
            "ls-files",
            "--",
            "corpus",
        ])
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stdout.is_empty(),
        "files under corpus/ are tracked (P2R-624):\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

const STRICT: &str = "<?php\n\ndeclare(strict_types=1);\n\nfunction wp_double(int $n): int\n{\n    return $n * 2;\n}\n";
const LOOSE: &str = "<?php\n\nfunction wp_loose(int $n): int\n{\n    return $n;\n}\n";

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    fs::write(path, text).expect("write");
}

/// Runs the report script on the corpus `dir` and gives the report's text.
fn report(dir: &Path) -> String {
    let out = Command::new("bash")
        .arg(format!("{ROOT}/scripts/corpus-report.sh"))
        .env("PHP2RUST_CORPUS", dir)
        .env("PHP2RUST_WORDPRESS", "7.1.5")
        .env("PHP2RUST_BIN", env!("CARGO_BIN_EXE_php2rust"))
        .output()
        .expect("bash runs");
    assert!(
        out.status.success(),
        "the report script failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    assert!(
        path.starts_with(dir.join("reports")),
        "the report is not in reports/: {path:?}"
    );
    assert!(
        path.with_extension("tsv").is_file(),
        "no .tsv beside {path:?}"
    );
    fs::read_to_string(&path).expect("the report exists")
}

#[test]
fn the_report_counts_each_target_and_the_change() {
    let dir = std::env::temp_dir().join(format!("php2rust-corpus-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let release = dir.join("wordpress-7.1.5");
    write(&release.join("wp-includes/plain.php"), STRICT);
    write(&release.join("wp-includes/loose.php"), LOOSE);
    write(&release.join("wp-admin/loose.php"), LOOSE);
    write(&release.join("index.php"), LOOSE);
    write(&release.join("wp-content/plugins/left-out.php"), LOOSE);
    write(
        &dir.join("wordpress-7.1.5.manifest"),
        "version: 7.1.5\nsha1: hand-written\n",
    );

    let first = report(&dir);
    assert!(
        first.contains("- sha1: hand-written"),
        "no manifest line:\n{first}"
    );
    for target in ["8.3", "8.4", "8.5", "8.6"] {
        let section = format!(
            "## PHP {target}\n\n- files: 4\n- convert: 1\n- stop: 3\n- fail: 0\n- stop lines: 3\n"
        );
        assert!(first.contains(&section), "no counts for {target}:\n{first}");
    }
    assert!(
        first.contains("| P2R-12 | 3 | 3 |"),
        "no ranked requirement:\n{first}"
    );
    assert!(
        first.contains("wp-admin/loose.php:3:1"),
        "no example location:\n{first}"
    );
    assert!(
        !first.contains("wp-content"),
        "wp-content/ was read:\n{first}"
    );
    assert!(
        first.contains("No PHP binary was given, so no fixture ran."),
        "{first}"
    );
    assert!(first.ends_with("no earlier report\n"), "{first}");

    write(&release.join("wp-includes/more.php"), LOOSE);
    let second = report(&dir);
    assert!(second.contains("- files: 5\n"), "{second}");
    assert!(
        second.contains("- PHP 8.6: stop 3 -> 4"),
        "no changed count:\n{second}"
    );
    assert!(
        second.contains("- PHP 8.6: P2R-12 3 -> 4"),
        "no changed requirement:\n{second}"
    );

    fs::remove_dir_all(&dir).expect("clean up");
}
