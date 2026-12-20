fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=icon.ico");
        winresource::WindowsResource::new()
            .set_icon("icon.ico")
            .set("ProductName", "Ovra")
            .set("FileDescription", "Ovra")
            .compile()
            .expect("embed the Windows application icon");
    }
}
