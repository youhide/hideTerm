//! Gives the Windows executable hideTerm's icon. GPUI loads the icon with
//! resource ID 1 for every window, which is the ID `set_icon` uses.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/hideterm.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/icons/hideterm.ico");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=the executable gets no icon: {error}");
        }
    }
}
