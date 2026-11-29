use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        bundle_conpty();
    }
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

fn bundle_conpty() {
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => panic!("Unsupported Windows ConPTY architecture"),
    };
    let source = PathBuf::from("assets/conpty");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let profile = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|name| name == "build"))
        .and_then(|p| p.parent())
        .expect("Cargo profile directory");
    for (from, name) in [
        (source.join(arch).join("conpty.dll"), "conpty.dll"),
        (source.join(arch).join("OpenConsole.exe"), "OpenConsole.exe"),
        (source.join("LICENSE.txt"), "CONPTY-LICENSE.txt"),
    ] {
        println!("cargo:rerun-if-changed={}", from.display());
        let bytes = fs::read(&from).expect("Bundled ConPTY asset; run tools/update_conpty.py");
        for folder in [
            out.clone(),
            profile.to_path_buf(),
            profile.join("deps"),
            profile.join("examples"),
        ] {
            fs::create_dir_all(&folder).expect("Create runtime output folder");
            let destination = folder.join(name);
            if fs::read(&destination).ok().as_deref() != Some(bytes.as_slice()) {
                fs::write(destination, &bytes).expect("Copy app-local ConPTY runtime");
            }
        }
    }
}
