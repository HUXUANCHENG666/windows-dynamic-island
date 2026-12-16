fn main() {
    println!("cargo:rerun-if-changed=../../assets/island.ico");
    println!("cargo:rerun-if-changed=../../assets/app.manifest");

    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/island.ico");
        res.set_manifest_file("../../assets/app.manifest");
        res.set("ProductName", "灵动岛");
        res.set("FileDescription", "Windows 桌面灵动岛（Rust 低功耗原生版）");
        res.set("LegalCopyright", "Copyright © 2026");
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource failed: {err}");
        }
    }
}
