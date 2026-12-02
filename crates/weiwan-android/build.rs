fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    // NativeActivity must be able to resolve every symbol at load time.
    println!("cargo:rustc-link-arg=-Wl,--no-undefined");
    slint_build::compile("../../ui/mobile/mobile.slint").unwrap();
}
