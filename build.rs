fn main() {
    // Put the icon into the .exe so Explorer, the taskbar and pinning show it.
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "TxtDeck");
        res.set("FileDescription", "TxtDeck");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed icon: {e}");
        }
    }
}
