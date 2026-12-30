// Image builds supply a verified header and libraries. Cargo never fetches a model
// or a native SDK. Ordinary CI builds exercise the same wire with a test double.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(has_sherpa)");
    println!("cargo:rerun-if-env-changed=YANTRIK_SHERPA_DIR");
    println!("cargo:rerun-if-changed=src/parakeet.c");
    let Some(dir) = std::env::var_os("YANTRIK_SHERPA_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir)
        .canonicalize()
        .expect("Sherpa SDK directory");
    let header = dir.join("include/sherpa-onnx/c-api/c-api.h");
    let lib = dir.join("lib/libsherpa-onnx-c-api.so");
    println!("cargo:rerun-if-changed={}", header.display());
    println!("cargo:rerun-if-changed={}", lib.display());
    cc::Build::new()
        .include(dir.join("include"))
        .file("src/parakeet.c")
        .compile("parakeet");
    // Keep native inference out of every binary that consumes the client library.
    println!("cargo:rustc-link-arg-bin=yantrik-hearing={}", lib.display());
    println!("cargo:rustc-link-arg-bin=yantrik-hearing=-Wl,-rpath,$ORIGIN");
    println!("cargo:rustc-cfg=has_sherpa");
}
