fn main() {
    println!("cargo:rerun-if-changed=../../assets/file-manager.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Windows defaults to a 1 MB main-thread stack, which debug builds of
        // GPUI / gpui-kit can exceed during component layout and rendering.
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
