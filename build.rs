//! Windows only: the program's icon, manifest and version details, and a C++ runtime that
//! is built in, so DPLocker stays a single file.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=winres");
    if env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let out = env::var("OUT_DIR").expect("set by cargo");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        // The toolkit asks for "stdc++". A folder that only has the static one, searched
        // first, keeps the linker from choosing the DLL beside it.
        let answer = Command::new("gcc").arg("-print-file-name=libstdc++.a").output().expect("gcc is needed to build");
        let library = String::from_utf8_lossy(&answer.stdout).trim().to_string();
        fs::copy(&library, Path::new(&out).join("libstdc++.a")).expect("libstdc++.a comes with gcc");
        println!("cargo:rustc-link-search=native={out}");
    }
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("winres/app.ico").set_manifest_file("winres/DPLocker.manifest").set_language(0x0409);
    for (name, value) in [
        ("CompanyName", "DATAL Projects"),
        ("FileDescription", "DPLocker"),
        ("InternalName", "DPLocker"),
        ("LegalCopyright", "Copyright (c) 2026 DATAL Projects. MIT License."),
        ("OriginalFilename", "DPLocker.exe"),
        ("ProductName", "DPLocker"),
    ] {
        resource.set(name, value);
    }
    resource.compile().expect("windres is needed to build");
}
