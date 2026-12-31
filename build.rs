fn main() {
    println!("cargo:rerun-if-changed=assets/icon.res");

    // Resource icon + version info (dikompilasi dengan llvm-rc/rc.exe ke
    // assets/icon.res). Hanya untuk link MSVC Windows.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let res = std::path::Path::new(&manifest).join("assets").join("icon.res");
        if res.is_file() {
            println!("cargo:rustc-link-arg-bin=tinyxdroid={}", res.display());
        }
    }
}
