fn main() {
    let here = std::env::current_dir().unwrap();
    assert_eq!(std::env::var("TARGET").unwrap(), "x86_64-apple-darwin");
    cc::Build::new()
        .files(["guard.m", "../project/src-tauri/src/frame_read.m"])
        .flag("-fobjc-arc")
        .flag("-fmodules")
        .compile("kiri_visible");
    for name in ["AVFoundation", "CoreVideo", "CoreMedia", "Foundation", "CoreGraphics", "AppKit", "WebKit"] {
        println!("cargo:rustc-link-lib=framework={name}");
    }
    println!("cargo:rustc-link-arg=-Wl,-sectcreate,__TEXT,__info_plist,{}", here.join("Info.plist").display());
    tauri_build::build()
}
