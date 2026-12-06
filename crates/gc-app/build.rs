//! Embeds the application icon and version info into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Delay-loaded: dxgi and tbs are missing from WinPE, and opengl32 has to be chosen at run
        // time (see src/opengl.rs).
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        for dll in ["dxgi.dll", "tbs.dll", "opengl32.dll"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        // The DLLs loaded before main come from System32 only, never from the exe's folder.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        winresource::WindowsResource::new()
            .set_icon("../../assets/icon.ico")
            .set("ProductName", "Ghost Commander")
            .set("FileDescription", "Ghost Commander - dual-pane file manager")
            .compile()
            .expect("failed to embed Windows resources (is the Windows SDK rc.exe installed?)");
    }
}
