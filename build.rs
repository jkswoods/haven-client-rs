fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    // cc uses the requested target. build.rs itself runs on the host,
    // which can be a different OS during a cross-build.
    let target = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo target OS");
    if target == "macos" {
        let source = "src/voice/screen/game_audio/mac.m";
        let alerts = "src/notifications/alerts/mac.m";
        println!("cargo:rerun-if-changed={alerts}");
        let movie = "src/media_ui/video/mac.m";
        let camera = "src/voice/screen/capture/camera/mac.m";
        println!("cargo:rerun-if-changed={camera}");
        println!("cargo:rerun-if-changed={movie}");
        println!("cargo:rerun-if-changed={source}");
        cc::Build::new()
            .file(source)
            .file(movie)
            .file(camera)
            .file(alerts)
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("haven_app_audio");
        for framework in [
            "AppKit",
            "UserNotifications",
            "CoreMedia",
            "ScreenCaptureKit",
            "AudioToolbox",
            "AVFoundation",
            "CoreGraphics",
            "CoreVideo",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    if target == "windows" {
        println!("cargo:rerun-if-changed=src/media/windows_rgb32.h");
        let source = "src/voice/screen/game_audio/windows.cpp";
        let alerts = "src/notifications/alerts/windows.cpp";
        println!("cargo:rerun-if-changed={alerts}");
        let movie = "src/media_ui/video/windows.cpp";
        let camera = "src/voice/screen/capture/camera/windows.cpp";
        println!("cargo:rerun-if-changed={camera}");
        println!("cargo:rerun-if-changed={movie}");
        println!("cargo:rerun-if-changed={source}");
        cc::Build::new()
            .cpp(true)
            .include("src/media")
            .file(source)
            .file(movie)
            .file(camera)
            .file(alerts)
            // C++/WinRT needs standard coroutines with current MSVC.
            .std("c++20")
            .flag_if_supported("/EHsc")
            .compile("haven_app_audio");
        println!("cargo:rustc-link-lib=WindowsApp");
        println!("cargo:rustc-link-lib=Shell32");
        println!("cargo:rustc-link-lib=Mmdevapi");
        println!("cargo:rustc-link-lib=Ole32");
        for lib in ["Mf", "Mfplat", "Mfreadwrite", "Mfuuid", "Shlwapi", "Uuid"] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
    if target == "linux" {
        let source = "src/voice/screen/capture/camera/linux.c";
        println!("cargo:rerun-if-changed={source}");
        cc::Build::new().file(source).compile("haven_camera");
    }
    #[cfg(windows)]
    if target == "windows" {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "Haven Native")
            .set("FileDescription", "Haven Native")
            .set("OriginalFilename", "haven-native.exe")
            .set("InternalName", "haven-native")
            .set("CompanyName", "Haven Native contributors")
            .compile()
            .expect("Unable to embed Windows application resources");
    }
}
