fn main() {
    println!("cargo:rerun-if-changed=assets");
    winresource::WindowsResource::new()
        .set("FileDescription", "SnapView")
        .set("ProductName", "SnapView")
        .set_icon("assets/snapview.ico")
        .set_manifest_file("assets/snapview.manifest")
        .compile()
        .expect("resource compiler");

    // Loading these up front adds 20-30 ms before main; the first frame loads what it needs in parallel.
    for dll in [
        "d2d1",
        "d3d11",
        "dwrite",
        "shell32",
        "shlwapi",
        "propsys",
        "ole32",
        "oleaut32",
        "advapi32",
        "comdlg32",
        "uiautomationcore",
        "api-ms-win-core-winrt-l1-1-0",
        "api-ms-win-core-winrt-error-l1-1-0",
    ] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    // Builds that do not import from all of them, such as tests, are fine.
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
}
