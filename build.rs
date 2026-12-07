fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "Symphony Canvas");
        res.set(
            "FileDescription",
            "Symphony Canvas - Multi-Prompt AI Canvas",
        );
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 yhlee. Licensed under Apache-2.0.",
        );
        if let Err(e) = res.compile() {
            eprintln!("icon resource skipped: {e}");
        }
    }
}
