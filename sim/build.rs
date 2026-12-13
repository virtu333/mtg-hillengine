//! Records which engine commit and which hillsim sources this binary was built from.
fn main() {
    // The last commit that touched the vendored engine, marked "-dirty"
    // when it has uncommitted changes. Card definitions are identified
    // separately by antikythera_dsl::card_db_hash().
    println!("cargo:rerun-if-changed=../engine/antikythera");
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/index");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let mut rev = git(&["log", "-1", "--format=%H", "--", "../engine/antikythera"])
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into());
    if git(&["status", "--porcelain", "--", "../engine/antikythera"]).is_some_and(|s| !s.is_empty()) {
        rev.push_str("-dirty");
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
