fn main() {
    // NativeActivity must be able to resolve every symbol at load time.
    println!("cargo:rustc-link-arg=-Wl,--no-undefined");
    slint_build::compile("../../ui/mobile/probe.slint").unwrap();
}
