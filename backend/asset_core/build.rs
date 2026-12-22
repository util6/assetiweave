#![allow(clippy::disallowed_methods)] // Build scripts read Cargo-provided env by design.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=migrations");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let migrations_dir = manifest_dir.join("migrations");
    if let Ok(entries) = fs::read_dir(&migrations_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "sql") {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}
