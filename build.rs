fn main() {
    println!("cargo:rerun-if-changed=assets/gatekeeper.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/gatekeeper.ico");
        res.set_manifest_file("app.manifest");
        res.set("ProductName", "Gatekeeper");
        res.set("FileDescription", "Gatekeeper");
        res.compile().expect("resource compile failed");
    }
}
