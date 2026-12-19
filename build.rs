fn main() {
    #[cfg(windows)]
    {
        if std::path::Path::new("assets/app.ico").exists() {
            println!("cargo:rerun-if-changed=assets/app.ico");
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/app.ico");
            res.set("ProductName", "AC Server Launcher");
            res.set("FileDescription", "Assetto Corsa & AssettoServer Launcher");
            res.set("OriginalFilename", "ac-server-launcher.exe");
            res.compile().expect("Failed to embed Windows icon resource");
        }
    }
}
