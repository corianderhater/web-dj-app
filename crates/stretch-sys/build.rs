fn main() {
    println!("cargo::rerun-if-changed=shim.cpp");
    println!("cargo::rerun-if-changed=vendor");
    cc::Build::new()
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
