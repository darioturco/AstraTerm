use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/astraterm.ico");
    println!("cargo:rerun-if-changed=assets/windows.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("astraterm.res");
    let compiler = env::var_os("RC").map(PathBuf::from).unwrap_or_else(|| {
        let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").expect("ProgramFiles(x86)"))
            .join("Windows Kits/10/bin");
        let mut candidates: Vec<_> = fs::read_dir(sdk)
            .expect("Windows SDK bin directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("x64/rc.exe"))
            .filter(|path| path.is_file())
            .collect();
        candidates.sort();
        candidates.pop().expect("Windows SDK resource compiler")
    });
    let status = Command::new(compiler)
        .args(["/nologo", "/I", "assets", "/fo"])
        .arg(&output)
        .arg("assets/windows.rc")
        .status()
        .expect("Run Windows resource compiler");
    assert!(
        status.success(),
        "Could not compile AstraTerm icon resource"
    );
    println!("cargo:rustc-link-arg-bin=astra-term={}", output.display());
}
