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
}
