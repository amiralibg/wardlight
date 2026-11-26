//! Embeds the app icon on Windows. macOS gets its icon from the bundle
//! metadata in Cargo.toml (`cargo bundle`), Linux from the .desktop file.
fn main() {
    println!("cargo:rerun-if-changed=../assets/icon/windows/wardlight.ico");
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
