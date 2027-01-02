fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "wasi") {
        // `Memory` in ui/src/web/host.ts has to start with at least this, and may not be
        // allowed more than this.
        println!("cargo::rustc-link-arg-bins=--initial-memory=67108864");
        println!("cargo::rustc-link-arg-bins=--max-memory=4294967296");
        println!("cargo::rustc-link-arg-bins=-zstack-size=2097152");
        // The page's audio threads set these up for themselves; see src/audio.rs.
        for name in ["render_main", "render_cue", "phones", "__stack_pointer", "__tls_size", "__wasm_init_tls"] {
            println!("cargo::rustc-link-arg-bins=--export={name}");
        }
    }
}
