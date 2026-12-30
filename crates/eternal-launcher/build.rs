fn main() {
    println!("cargo:rerun-if-changed=../../assets/eternal.ico");
    // `cfg` in a build script is about the machine that compiles; the icon depends on the target.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/eternal.ico")
            .set("ProductName", "Eternal Launcher")
            .set("FileDescription", "Eternal Launcher")
            .compile()
            .expect("o ícone do executável não compilou");
    }
}
