fn main() {
    println!("cargo::rerun-if-changed=shim.cpp");
    println!("cargo::rerun-if-changed=vendor");
    let mut build = cc::Build::new();
    if std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32") {
        build.flag("-fno-exceptions").flag("-msimd128");
        // Where wasi-sdk keeps the C++ library that goes with this.
        if let (Ok(sysroot), Ok(target)) = (std::env::var("WASI_SYSROOT"), std::env::var("TARGET")) {
            println!("cargo::rustc-link-search=native={sysroot}/lib/{target}/noeh");
        }
    }
    build
        .cpp(true)
        .std("c++14")
        .include("vendor")
        .include("vendor/signalsmith-stretch")
        .define("_USE_MATH_DEFINES", None)
        // Too slow for real time without optimisation, even in debug builds.
        .opt_level(3)
        .debug(false)
        .warnings(false)
        .file("shim.cpp")
        .compile("djstretch");
}
