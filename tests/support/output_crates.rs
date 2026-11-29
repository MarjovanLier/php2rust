//! The crates that output names, built once from `tests/support/crates` for the folder
//! tests and the differential harness alike (P2R-243, P2R-263, P2R-551).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// The rustc arguments that give output its crates, indexmap 2.14.2 for maps, regex
/// 1.13.1 for patterns and fancy-regex 0.20.2 for patterns with look-around, built once
/// from the support project (P2R-243, P2R-263, P2R-551). An unused `--extern` loads nothing.
pub fn crate_args() -> &'static [String] {
    static ARGS: OnceLock<Vec<String>> = OnceLock::new();
    ARGS.get_or_init(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let target = root.join("target").join("output-crates");
        let manifest = root.join("tests/support/crates/Cargo.toml");
        let build = Command::new("cargo")
            .args([
                "build",
                "--release",
                "--locked",
                "--manifest-path",
                manifest.to_str().expect("UTF-8 path"),
                "--target-dir",
                target.to_str().expect("UTF-8 path"),
            ])
            .current_dir(&root)
            .output()
            .unwrap_or_else(|err| panic!("cannot run cargo: {err}"));
        assert!(
            build.status.success(),
            "cannot build the crates of the map and pattern cases (P2R-243, P2R-263): {}",
            String::from_utf8_lossy(&build.stderr)
        );
        // Cargo 1.100 puts each crate in `release/build/<crate>/<hash>/out`, with no
        // shared `deps` folder, so rustc gets every `out` folder for the dependencies.
        let read = |dir: &Path| -> Vec<PathBuf> {
            fs::read_dir(dir)
                .expect("readable build folder")
                .map(|entry| entry.expect("readable build entry").path())
                .collect()
        };
        let outs: Vec<PathBuf> = read(&target.join("release").join("build"))
            .iter()
            .flat_map(|krate| read(krate))
            .map(|unit| unit.join("out"))
            .filter(|out| out.is_dir())
            .collect();
        let mut args = Vec::new();
        // Each package with the name its library takes in Rust.
        for (package, name) in [
            ("indexmap", "indexmap"),
            ("regex", "regex"),
            ("fancy-regex", "fancy_regex"),
        ] {
            let prefix = format!("lib{name}-");
            let rlibs: Vec<PathBuf> = outs
                .iter()
                .filter(|out| {
                    out.parent()
                        .and_then(Path::parent)
                        .and_then(Path::file_name)
                        == Some(package.as_ref())
                })
                .flat_map(|out| read(out))
                .filter(|path| {
                    path.file_name()
                        .and_then(|file| file.to_str())
                        .is_some_and(|file| file.starts_with(&prefix) && file.ends_with(".rlib"))
                })
                .collect();
            assert_eq!(rlibs.len(), 1, "expected one {name} rlib, found {rlibs:?}");
            args.push("--extern".to_owned());
            args.push(format!("{name}={}", rlibs[0].display()));
        }
        for out in &outs {
            args.push("-L".to_owned());
            args.push(format!("dependency={}", out.display()));
        }
        args
    })
}
