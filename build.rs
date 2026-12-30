use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/rusta.rc");
    println!("cargo:rerun-if-changed=assets/rusta.manifest");
    println!("cargo:rerun-if-changed=assets/rusta.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let res = out_dir.join("rusta.res");
    let has_rcat = Command::new("rcat.exe")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let mut windres = Command::new("windres");
    windres.args([
        "-O",
        "coff",
        "-I",
        "assets",
        "-i",
        "assets/rusta.rc",
        "-o",
    ]);
    windres.arg(&res);
    if has_rcat {
        windres.arg("--preprocessor=rcat.exe");
    }
    let status = windres.status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", res.display());
        }
        _ => {
            // Missing resource compiler (e.g. an MSVC-only setup): the app still builds, just
            // without the visual-styles/DPI manifest embedded.
            println!("cargo:warning=windres not available; building without embedded manifest");
        }
    }
}
