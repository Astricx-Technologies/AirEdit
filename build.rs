use std::{env, path::PathBuf, process::Command};

fn main() {
    // Generated QA captures and reports are never inputs to the build.
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(fltk_pdf)");
    build_editor_binding();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/print/core_text.cpp");
        println!("cargo:rerun-if-changed=src/fonts/prepare.cpp");
        cc::Build::new()
            .cpp(true)
            .file("src/fonts/prepare.cpp")
            .file("src/print/core_text.cpp")
            .compile("airedit_face");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    const RESOURCE: &str = "packaging/windows/AirEdit.rc";
    println!("cargo:rerun-if-changed={RESOURCE}");
    println!("cargo:rerun-if-changed=assets/app-icon/AirEdit.ico");
    println!("cargo:rerun-if-env-changed=RC");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let target = env::var("TARGET").expect("Cargo target");
    let env = env::var("CARGO_CFG_TARGET_ENV").expect("Cargo target environment");

    let (mut compiler, output) = if env == "msvc" {
        let output = output_dir.join("airedit-icon.res");
        let mut compiler = resource_compiler()
            .or_else(|| find_msvc_tools::find(&target, "rc.exe"))
            .unwrap_or_else(|| Command::new("rc.exe"));
        compiler
            .arg("/nologo")
            .arg("/fo")
            .arg(&output)
            .arg(RESOURCE);
        (compiler, output)
    } else {
        let output = output_dir.join("airedit-icon.o");
        let architecture = target.split('-').next().expect("target architecture");
        let mut compiler = resource_compiler()
            .unwrap_or_else(|| Command::new(format!("{architecture}-w64-mingw32-windres")));
        compiler
            .args(["-J", "rc", "-O", "coff", "-i", RESOURCE, "-o"])
            .arg(&output);
        (compiler, output)
    };
    let status = compiler
        .status()
        .expect("run the Windows resource compiler (set RC to override)");
    assert!(
        status.success(),
        "Windows app icon resource compilation failed"
    );
    println!("cargo:rustc-link-arg-bin=airedit={}", output.display());
}

fn toolkit_cpp() -> cc::Build {
    let mut build = cc::Build::new();
    build.cpp(true);
    // fltk-sys already links the MinGW C++ runtime (supc++). Loading
    // libstdc++ ahead of cfltk imports a second operator new on Windows.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
    {
        build.cpp_link_stdlib(None);
    }
    build
}

// Use the same installed headers and ABI as the pinned fltk-sys build.
// System-only toolkits without matching headers keep the public setter.
fn build_editor_binding() {
    println!("cargo:rustc-check-cfg=cfg(indexed_binding)");
    println!("cargo:rustc-check-cfg=cfg(native_viewport)");
    println!("cargo:rustc-check-cfg=cfg(pixel_scroll)");
    println!("cargo:rerun-if-changed=src/buffer/binding.cpp");
    println!("cargo:rerun-if-changed=src/buffer/wide.hpp");
    let Some(include) = env::var_os("DEP_CFLTK_ROOT")
        .map(|path| PathBuf::from(path).join("include"))
        .filter(|root| {
            root.join("FL/Fl_Text_Editor.H").is_file() && root.join("cfltk/cfl_lock.h").is_file()
        })
    else {
        println!("cargo:warning=FLTK headers unavailable, using standard buffer binding");
        return;
    };
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
        && include.join("FL/Fl_PDF_File_Surface.H").is_file()
    {
        println!("cargo:rerun-if-changed=src/print/surface.cpp");
        toolkit_cpp()
            .include(&include)
            .file("src/print/surface.cpp")
            .compile("airedit_pdf");
        println!("cargo:rustc-cfg=fltk_pdf");
    }
    let mut binding = toolkit_cpp();
    // Linux and Cocoa share bounded painting of wide records. Only
    // Cocoa supplies precise wheel deltas and handles palette insertion.
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(os.as_str(), "macos" | "linux") && include.join("cfltk/cfl_widget.hpp").is_file() {
        println!("cargo:rerun-if-changed=src/buffer/viewport.cpp");
        println!("cargo:rustc-cfg=native_viewport");
        if os == "macos" {
            if env::var_os("CARGO_FEATURE_DESKTOP_QA").is_some() {
                binding.define("AIREDIT_DESKTOP_QA", None);
            }
            println!("cargo:rerun-if-changed=src/buffer/plain_font.hpp");
            println!("cargo:rustc-cfg=pixel_scroll");
        }
        binding
            .define("AIREDIT_VIEWPORT", None)
            .file("src/buffer/viewport.cpp")
            .std("c++17");
    }
    if os == "windows" {
        println!("cargo:rerun-if-changed=packaging/windows/window_icon.cpp");
        binding.file("packaging/windows/window_icon.cpp");
    }
    binding.include(include).file("src/buffer/binding.cpp");
    // Match the pinned FLTK library for the line count on large files.
    if env::var("OPT_LEVEL").as_deref() == Ok("0") {
        binding.opt_level(2);
    }
    binding.compile("airedit_binding");
    println!("cargo:rustc-cfg=indexed_binding");
}

fn resource_compiler() -> Option<Command> {
    env::var_os("RC").map(Command::new)
}
