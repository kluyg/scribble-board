fn main() {
    slint_build::compile("ui/app.slint").expect("ui/app.slint should compile");

    // Some crates ask for libdl. musl has those functions in libc itself and
    // normally ships an empty libdl.a for this, but Rust's bundled musl doesn't.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
        let dir = std::env::var("OUT_DIR").unwrap();
        std::fs::write(format!("{dir}/libdl.a"), "!<arch>\n").expect("OUT_DIR is writable");
        println!("cargo:rustc-link-search=native={dir}");
    }
}
