//! Icono y datos del .exe en Windows.
fn main() {
    println!("cargo:rerun-if-changed=caldera.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("caldera.ico").set("ProductName", "Caldera").set("FileDescription", "Caldera para PC");
        if let Err(e) = r.compile() {
            println!("cargo:warning=sin icono: {e}");
        }
    }
}
