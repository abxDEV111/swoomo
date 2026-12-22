fn main() {
    println!("cargo:rerun-if-changed=src/portal/shim.c");
    // Only the headers: the library itself is loaded at runtime.
    let pw = pkg_config::Config::new()
        .atleast_version("0.3.40")
        .cargo_metadata(false)
        .probe("libpipewire-0.3")
        .expect("install libpipewire-0.3-dev");
    let mut b = cc::Build::new();
    for p in &pw.include_paths {
        b.flag("-isystem").flag(p.to_str().expect("include path"));
    }
    b.file("src/portal/shim.c").define("_GNU_SOURCE", None).compile("shim");
    println!("cargo:rustc-link-lib=dl");
}
