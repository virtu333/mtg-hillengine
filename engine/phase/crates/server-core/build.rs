use std::process::Command;

fn main() {
    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .and_then(|out| {
            if out.status.success() {
                String::from_utf8(out.stdout)
                    .ok()
                    .map(|s| s.trim().to_owned())
            } else {
                None
            }
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "dev".to_owned());

    println!("cargo:rustc-env=PHASE_BUILD_COMMIT={commit}");

    // Rebuild when HEAD moves (new commit, branch switch, rebase). Git says where
    // these live: this workspace can sit inside a larger repository, and Cargo
    // reruns the script on every build when it watches a file that doesn't exist.
    // `packed-refs` is where refs go after `git gc`.
    println!("cargo:rerun-if-changed=build.rs");
    for file in ["HEAD", "refs/heads", "packed-refs"] {
        let path = Command::new("git")
            .args(["rev-parse", "--git-path", file])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| String::from_utf8(out.stdout).ok());
        if let Some(path) = path.as_deref().map(str::trim) {
            if std::path::Path::new(path).exists() {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }
}
