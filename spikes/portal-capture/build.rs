fn main() {
    println!("cargo:rerun-if-changed=src/shim.c");
    let pw = pkg_config::Config::new().atleast_version("0.3.40").probe("libpipewire-0.3").expect("libpipewire-0.3-dev");
    let mut b = cc::Build::new();
    for p in &pw.include_paths {
        b.flag("-isystem").flag(p.to_str().unwrap());
    }
    b.file("src/shim.c").define("_GNU_SOURCE", None).compile("shim");
}
