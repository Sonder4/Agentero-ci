//! Build script shared by the app's crates. It makes `CARGO_PKG_VERSION` the
//! version in `src-tauri/tauri.conf.json`.
//!
//! Cargo puts a crate's version into the name of everything it builds and never
//! deletes the old names. With the release number in every `Cargo.toml`, one
//! version bump left about 7 GB of dead files in `target/`. The manifests stay
//! at `0.0.0` instead, so a new version overwrites the previous build.

use std::{env, fs, path::Path};

pub fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by Cargo");
    let config = Path::new(&manifest_dir)
        .ancestors()
        .map(|dir| dir.join("src-tauri/tauri.conf.json"))
        .find(|path| path.is_file())
        .expect("src-tauri/tauri.conf.json not found above the crate");
    println!("cargo:rerun-if-changed={}", config.display());

    let text = fs::read_to_string(&config).expect("read src-tauri/tauri.conf.json");
    let version = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("\"version\":"))
        .and_then(|value| value.split('"').nth(1))
        .expect("src-tauri/tauri.conf.json has no \"version\" line");
    println!("cargo:rustc-env=CARGO_PKG_VERSION={version}");
}
