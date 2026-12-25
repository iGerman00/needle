//! Gives the Windows program its icon and name, which Explorer, the taskbar and
//! the Start menu read from the file itself.

use std::path::{Path, absolute};

fn main() {
    println!("cargo:rerun-if-changed=assets/needle.rc");
    println!("cargo:rerun-if-changed=assets/needle.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.split('.').map(|n| n.parse::<u16>().unwrap_or(0).to_string()).chain(["0".into()]).collect::<Vec<_>>().join(",");
    let icon = absolute("assets/needle.ico").expect("the project folder is readable");
    let text = std::fs::read_to_string("assets/needle.rc")
        .expect("assets/needle.rc is part of the project")
        .replace("ICON_FILE", &icon.display().to_string().replace('\\', "\\\\"))
        .replace("VERSION_NUMBERS", &numbers)
        .replace("VERSION_TEXT", version);
    let filled = Path::new(&std::env::var_os("OUT_DIR").expect("set by cargo")).join("needle.rc");
    std::fs::write(&filled, text).expect("OUT_DIR is writable");
    let made = embed_resource::compile(&filled, embed_resource::NONE).manifest_required();
    // Only a build meant for others has to have the icon; a check from another system may do without.
    match made {
        Err(e) if std::env::var("PROFILE").as_deref() == Ok("release") => panic!("no icon for needle.exe: {e}"),
        Err(e) => println!("cargo:warning=needle.exe will have no icon: {e}"),
        Ok(()) => {}
    }
}
