use std::env;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=QUILL_DIR");
    println!("cargo:rerun-if-env-changed=SDKTARGETSYSROOT");

    if env::var_os("CARGO_FEATURE_TAKEOVER").is_none() {
        return;
    }

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let quill_dir = env::var_os("QUILL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../quill"));
    let quill_library = quill_dir.join("build/libquill.so");

    if !quill_library.is_file() {
        panic!(
            "{} is missing; run ./build-takeover.sh ferrari or ./build-takeover.sh rm2",
            quill_library.display()
        );
    }

    verify_quill_architecture(
        &quill_library,
        &env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default(),
    );

    println!("cargo:rerun-if-changed={}", quill_library.display());
    println!(
        "cargo:rustc-link-search=native={}",
        quill_dir.join("build").display()
    );

    let vendor_dir = quill_dir.join("vendor");
    println!("cargo:rustc-link-search=native={}", vendor_dir.display());

    if let Some(sysroot) = env::var_os("SDKTARGETSYSROOT").map(PathBuf::from) {
        let sdk_usr_lib = sysroot.join("usr/lib");
        let sdk_scenegraph = sdk_usr_lib.join("plugins/scenegraph");
        println!(
            "cargo:rustc-link-search=native={}",
            sdk_scenegraph.display()
        );
        emit_rpath_link(&sdk_usr_lib);
        emit_rpath_link(&sdk_scenegraph);
    }

    println!("cargo:rustc-link-lib=dylib=quill");
    println!("cargo:rustc-link-lib=dylib=qsgepaper");
    println!(
        "cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:/home/root/quill:/usr/lib/plugins/scenegraph"
    );
}

fn emit_rpath_link(path: &Path) {
    println!("cargo:rustc-link-arg=-Wl,-rpath-link,{}", path.display());
}

fn verify_quill_architecture(library: &Path, target_arch: &str) {
    let header = std::fs::read(library)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", library.display()));
    if header.len() < 20 || &header[..4] != b"\x7fELF" || header[5] != 1 {
        panic!("{} is not a little-endian ELF library", library.display());
    }

    let elf_class = header[4];
    let machine = u16::from_le_bytes([header[18], header[19]]);
    let matches_target = match target_arch {
        "aarch64" => elf_class == 2 && machine == 183,
        "arm" => elf_class == 1 && machine == 40,
        _ => false,
    };
    if !matches_target {
        panic!(
            "{} does not match Cargo target architecture {target_arch}; rebuild it through ./build-takeover.sh",
            library.display()
        );
    }
}
