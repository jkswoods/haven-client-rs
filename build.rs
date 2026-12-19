fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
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
