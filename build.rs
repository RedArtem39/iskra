#[cfg(not(windows))]
fn main() {}
#[cfg(windows)]
fn main() {
    println!("cargo:rerun-if-changed=assets/iskra.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon_with_id("assets/iskra.ico", "1").set("ProductName", "Iskra").set("FileDescription", "Iskra");
    r.set_manifest(r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness><activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage><longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware></windowsSettings></application></assembly>"#);
    r.compile().expect("ресурсы");
}
