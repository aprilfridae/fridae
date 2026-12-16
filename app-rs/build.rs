// The version and the release repository live in one place: ../python/rbxpaths.py.
use std::fs;

fn pick(src: &str, key: &str) -> String {
    for line in src.lines() {
        if let Some(rest) = line.strip_prefix(&format!("{key} = \"")) {
            return rest.split('"').next().unwrap_or("").to_string();
        }
    }
    String::new()
}

fn main() {
    println!("cargo:rerun-if-changed=../python/rbxpaths.py");
    let src = fs::read_to_string("../python/rbxpaths.py").unwrap_or_else(|e| panic!("can't read ../python/rbxpaths.py for the version: {e}"));
    // a build with no version or no release repository would never update: stop instead
    for key in ["VERSION", "UPDATE_REPO"] {
        if pick(&src, key).is_empty() {
            panic!("../python/rbxpaths.py has no {key} = \"...\" line");
        }
    }
    println!("cargo:rustc-env=FRIDAE_VERSION={}", pick(&src, "VERSION"));
    println!("cargo:rustc-env=FRIDAE_REPO={}", pick(&src, "UPDATE_REPO"));
    println!("cargo:rustc-env=FRIDAE_FORMER_REPO={}", pick(&src, "FORMER_REPO"));
    println!("cargo:rerun-if-env-changed=FRIDAE_UPDATE_PUBKEY");
    let pubkey = std::env::var("FRIDAE_UPDATE_PUBKEY").unwrap_or_else(|_| pick(&src, "UPDATE_PUBKEY"));
    println!("cargo:rustc-env=FRIDAE_UPDATE_PUBKEY={pubkey}");
}
