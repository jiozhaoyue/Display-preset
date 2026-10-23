fn main() {
    slint_build::compile("ui/main.slint").expect("failed to compile ui/main.slint");

    #[cfg(target_os = "windows")]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/display-rig.ico");
        resource.set("ProductName", "Display Rig");
        resource.set("FileDescription", "Display Rig");
        resource.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        resource.set("FileVersion", env!("CARGO_PKG_VERSION"));
        resource.set("LegalCopyright", "MIT");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=Windows resource compilation failed: {error}");
        }
    }
}
