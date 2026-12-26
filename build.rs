//! Puts the Apex Rally icon (and name) into apex.exe on Windows, so Explorer, the taskbar and
//! shortcuts show it. The icon comes from packaging/icon/make_icon.py.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/windows/apex.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    // id 1: the window loads it back from here for the title bar and taskbar
    res.set_icon_with_id("packaging/windows/apex.ico", "1");
    res.set("ProductName", "The Last Delivery");
    res.set("FileDescription", "The Last Delivery");
    if let Err(e) = res.compile() {
        // a missing resource compiler should not stop the game from building
        println!("cargo:warning=could not embed the app icon: {e}");
    }
}
