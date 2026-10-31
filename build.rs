fn main() {
    slint_build::compile("ui/main.slint").expect("failed to compile ui/main.slint");

    // 两层门控,缺一不可:
    // - 外层 `#[cfg(target_os = "windows")]` 判的是 build 脚本的宿主:winresource 是
    //   target 专属 build-dependency,Cargo 按**宿主**平台过滤(实测交叉编译亦然),
    //   macOS 宿主上该 crate 不在依赖图中,引用必须被 cfg 裁掉才能编译。
    // - 内层 CARGO_CFG_TARGET_OS 判的是构建目标:交叉编译(Windows 宿主 → aarch64
    //   -apple-darwin)时宿主仍是 Windows,只有按目标判断才能避免对 macOS 目标误跑 windres。
    #[cfg(target_os = "windows")]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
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
}
