// Static linking against DuckDB's official prebuilt static archives
// (`DUCKDB_STATIC=1 DUCKDB_LIB_DIR=<dir of the unpacked duckdb-static-libs-<platform>.tar.gz>`).
// libduckdb-sys links `duckdb_static` only. The extensions are separate archives that the application registers itself
// (`duckdb_register_static_extension`, see `static_ext` in lib.rs), so they are linked here and the cfg `duckdb_static_ext` is set.
// Nothing happens without DUCKDB_STATIC.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(duckdb_static_ext)");
    println!("cargo:rerun-if-env-changed=DUCKDB_STATIC");
    println!("cargo:rerun-if-env-changed=DUCKDB_LIB_DIR");
    let on = std::env::var("DUCKDB_STATIC").map(|v| v != "0").unwrap_or(false);
    let Ok(dir) = std::env::var("DUCKDB_LIB_DIR") else { return };
    if !on { return }
    println!("cargo:rustc-cfg=duckdb_static_ext");
    println!("cargo:rustc-link-search=native={dir}");
    for l in ["core_functions_extension", "parquet_extension", "json_extension", "icu_extension", "autocomplete_extension"] {
        println!("cargo:rustc-link-lib=static={l}");
    }
    println!("cargo:rustc-link-lib=c++");
}
