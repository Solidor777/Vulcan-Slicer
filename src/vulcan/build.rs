// SPDX-License-Identifier: AGPL-3.0-only
//! Gives the Windows program file its icon.

use std::io::{self, Write as _};

fn main() -> io::Result<()> {
    // Cargo reads these instructions from the standard output.
    writeln!(io::stdout(), "cargo::rerun-if-changed=build.rs")?;
    #[cfg(windows)]
    windows_icon()?;
    Ok(())
}

/// Writes the icon into the program file's resources.
#[cfg(windows)]
fn windows_icon() -> io::Result<()> {
    let icon = "../../assets/icon/vulcan-slicer.ico";
    writeln!(io::stdout(), "cargo::rerun-if-changed={icon}")?;
    let mut resources = winresource::WindowsResource::new();
    resources.set_icon(icon);
    resources.set("ProductName", "Vulcan Slicer");
    resources.set("FileDescription", "Vulcan Slicer");
    resources.compile()
}
