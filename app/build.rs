//! Embeds the app icon on Windows and, on macOS, compiles the Secure Enclave
//! code (CryptoKit is Swift only). macOS gets its icon from the bundle
//! metadata in Cargo.toml (`cargo bundle`), Linux from the .desktop file.
fn main() {
    println!("cargo:rerun-if-changed=../assets/icon/windows/wardlight.ico");
    println!("cargo:rerun-if-changed=native/enclave.swift");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        swift();
    }
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/icon/windows/wardlight.ico");
        res.set("ProductName", "Wardlight");
        res.set("FileDescription", "Wardlight");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the icon: {e}");
        }
    }
}

/// native/enclave.swift as a static library. The Swift runtime is part of
/// macOS; the toolchain's folder holds the small compatibility libraries.
fn swift() {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target = std::env::var("CARGO_CFG_TARGET_ARCH");
    let arch = match target.as_deref() {
        Ok("aarch64") => "arm64",
        Ok(a) => a,
        Err(e) => panic!("{e}"),
    };
    let run = |args: &[&str]| {
        let o = Command::new("xcrun").args(args).output().expect("xcrun (install Xcode)");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_owned()
    };
    let lib = out.join("libwardenclave.a");
    run(&[
        "--sdk", "macosx", "swiftc", "-O", "-parse-as-library", "-emit-library", "-static", "-module-name", "WardEnclave",
        "-target", &format!("{arch}-apple-macosx12.0"), "native/enclave.swift", "-o", lib.to_str().unwrap(),
    ]);
    let swiftc = run(&["--find", "swiftc"]);
    let toolchain = Path::new(&swiftc).parent().unwrap().parent().unwrap();
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", toolchain.join("lib/swift/macosx").display());
    println!("cargo:rustc-link-search=native={}/usr/lib/swift", run(&["--sdk", "macosx", "--show-sdk-path"]));
    println!("cargo:rustc-link-lib=static=wardenclave");
    for f in ["CryptoKit", "LocalAuthentication", "Security", "Foundation"] {
        println!("cargo:rustc-link-lib=framework={f}");
    }
}
