fn main() {
    slint_build::compile("ui/main.slint").unwrap();
    // Icon and names shown by Explorer and the taskbar.
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("ui/icon.ico")
        .set("FileDescription", "dnspick")
        .set("ProductName", "dnspick")
        .compile()
        .unwrap();
}
