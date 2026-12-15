// The prebuilt libduckdb.dylib ships next to the binary (feature `duckdb-download`): look for it there, whatever the working directory.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path");
    }
}
