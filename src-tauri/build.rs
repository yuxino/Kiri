fn main() {
    // Tauri embeds the ICNS in dev binaries and bundles the same desktop
    // assets for production. Keep icon-only edits from reusing a stale build.
    for icon in [
        "icons/32x32.png",
        "icons/128x128.png",
        "icons/128x128@2x.png",
        "icons/icon.icns",
        "icons/icon.ico",
    ] {
        println!("cargo:rerun-if-changed={icon}");
    }

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").expect("missing target platform");
    if target_os == "macos" {
        println!("cargo:rerun-if-changed=src/frame_read.m");
        println!("cargo:rerun-if-changed=src/macos_media.m");
        println!("cargo:rerun-if-changed=src/macos_audio.m");
        println!("cargo:rerun-if-changed=src/video_export.m");
        println!("cargo:rerun-if-changed=src/macos_startup.m");
        cc::Build::new()
            .file("src/frame_read.m")
            .file("src/macos_media.m")
            .file("src/macos_audio.m")
            .file("src/video_export.m")
            .file("src/macos_startup.m")
            .flag("-fobjc-arc")
            .flag("-fmodules")
            .compile("kiri_macos_media");
        for framework in [
            "AVFoundation",
            "CoreGraphics",
            "CoreImage",
            "CoreMedia",
            "CoreVideo",
            "Foundation",
            "ImageIO",
            "UniformTypeIdentifiers",
            "ServiceManagement",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }

    println!("cargo:rerun-if-changed=ocr/runtime.mjs");
    println!("cargo:rerun-if-changed=ocr/kiri-ocr.rs");
    let target = std::env::var("TARGET").expect("missing Cargo target");
    let prepared = std::process::Command::new("node")
        .args(["ocr/runtime.mjs", "--prepare", &target])
        .status()
        .expect("Node.js is required to prepare the OCR runtime");
    assert!(prepared.success(), "could not verify the OCR runtime");
    if std::env::var("CARGO_CFG_TARGET_OS").expect("missing target os") != "windows" {
        compile_kiri_ocr_wrapper(&target);
    }

    tauri_build::build()
}

fn compile_kiri_ocr_wrapper(target: &str) {
    let output = std::path::Path::new("target/ocr-runtime").join(format!("kiri-ocr-{target}"));
    let staged = output.with_extension("new");
    // Tauri watches this path. Replacing it when the bytes are unchanged makes
    // every later `cargo test` rebuild the app, which blows the FIFO QA budget.
    let status =
        std::process::Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
            .env(
                "KIRI_VERSION",
                std::env::var("CARGO_PKG_VERSION").expect("missing package version"),
            )
            .args([
                "ocr/kiri-ocr.rs",
                "--edition=2021",
                "--crate-name=kiri_ocr",
                "-C",
                "opt-level=3",
                "--target",
                target,
                "-o",
            ])
            .arg(&staged)
            .status()
            .expect("rustc is required to build kiri-ocr");
    assert!(status.success(), "could not build the kiri-ocr wrapper");
    if std::fs::read(&output).ok() == std::fs::read(&staged).ok() {
        std::fs::remove_file(&staged).expect("could not discard the unchanged kiri-ocr wrapper");
        return;
    }
    std::fs::rename(&staged, &output).expect("could not install the kiri-ocr wrapper");
}
