//! Records which engine commit this binary was built against, from Cargo.lock.
fn main() {
    println!("cargo:rerun-if-changed=Cargo.lock");
    let lock = std::fs::read_to_string("Cargo.lock").unwrap_or_default();
    let mut rev = String::from("unknown");
    let mut in_core = false;
    for line in lock.lines() {
        if line.starts_with("name = ") {
            in_core = line == "name = \"antikythera-core\"";
        } else if in_core && line.starts_with("source = ") {
            if let Some(h) = line.trim_end_matches('"').rsplit('#').next() {
                rev = h.to_string();
            }
        }
    }
    println!("cargo:rustc-env=ENGINE_REV={rev}");

    // The pilots' code is part of a study's identity: hash the sources, so
    // a changed pilot gives new study ids (a git rev would miss
    // uncommitted edits).
    use std::hash::{Hash, Hasher};
    let mut files: Vec<_> = std::fs::read_dir("src")
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        std::fs::read(f).unwrap_or_default().hash(&mut h);
    }
    println!("cargo:rustc-env=HILLSIM_SOURCE={:016x}", h.finish());
}
