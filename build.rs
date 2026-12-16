// Gives lizi.exe the Lizi island icon in Explorer, the taskbar and Alt+Tab.
fn main() {
    println!("cargo:rerun-if-changed=assets/lizi.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/lizi.ico");
        res.set("ProductName", "Lizi");
        res.set("FileDescription", "Lizi - private screen helper");
        if let Err(e) = res.compile() {
            // Missing Windows SDK resource compiler: build still works, just no exe icon.
            println!("cargo:warning=exe icon not embedded: {e}");
        }
    }
}
