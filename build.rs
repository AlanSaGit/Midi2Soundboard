fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Midi2Soundboard");
        res.set("FileDescription", "Midi2Soundboard");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icone nao embutido no exe: {e}");
        }
    }
}
