// Windows exe icon and version info. The manifest (asInvoker, PerMonitorV2) is not set here:
// gpui-pre's default `windows-manifest` feature already embeds one, and a second would collide.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/icons/controlify.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../packaging/icons/controlify.ico")
        .set("ProductName", "Controlify")
        // Windows shows FileDescription as the app name (Task Manager); default is the package name.
        .set("FileDescription", "Controlify");
    res.compile().expect("compile Windows resources");
}
