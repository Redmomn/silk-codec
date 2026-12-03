use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const SILK_SDK_PATH: &str = "silk/src/SILK_SDK_SRC_FIX_v1.0.9";

fn collect_sources(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).expect("failed to read SILK SDK src directory") {
        let path = entry.expect("failed to read directory entry").path();
        let is_source = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext, "c" | "S"));
        if is_source {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn main() {
    let sdk_path = Path::new(SILK_SDK_PATH);
    let interface_path = sdk_path.join("interface");
    let src_path = sdk_path.join("src");
    let header_path = interface_path.join("SKP_Silk_SDK_API.h");

    println!("cargo:rerun-if-changed={}", src_path.display());
    println!("cargo:rerun-if-changed={}", interface_path.display());

    let files = collect_sources(&src_path);
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
    }

    cc::Build::new()
        .warnings(false)
        .includes([&src_path, &interface_path])
        .files(&files)
        .compile("silk");

    let bindings = bindgen::Builder::default()
        .header(header_path.to_str().expect("non-UTF-8 header path"))
        .allowlist_function("SKP_Silk_SDK_.*")
        .allowlist_type("SKP_SILK_SDK_.*")
        .allowlist_type("SKP_Silk_TOC_struct")
        .allowlist_var("SILK_.*")
        .layout_tests(false)
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("unable to generate SILK SDK bindings");

    let out_path = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    bindings
        .write_to_file(out_path.join("silk_bindings.rs"))
        .expect("failed to write SILK SDK bindings");
}
