fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/weiwan.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/weiwan.ico")
            .set("ProductName", "未完 / Weiwan")
            .set("FileDescription", "未完 · 本地音乐播放器")
            .set("OriginalFilename", "Weiwan.exe")
            .compile()
            .expect("Windows icon and version resources");
    }
    slint_build::compile("../../ui/desktop/main.slint").unwrap();
}
