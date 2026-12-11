//! Embeds the app icon and version details in the Windows executable.
//!
//! The icon goes in as resource id 1, which gpui loads as the window and
//! taskbar icon; Explorer and the installer's shortcuts show it too. Other
//! targets build without resources.

use std::env;
use std::io;

const ICON: &str = "assets/icon.ico";

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    // FileVersion and ProductVersion come from the package version.
    winresource::WindowsResource::new()
        .set_icon_with_id(ICON, "1")
        .set("ProductName", "Transactions")
        .set("FileDescription", "Transactions")
        .compile()
}
