fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        // Harro opens the world on the main thread. Match the client's 64 MiB reserve and one-page commit.
        println!("cargo:rustc-link-arg-bin=client-harrogath=/STACK:67108864,4096");
    }
}
