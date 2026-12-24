//! KDE starts us from its quick key without the pass that Wayland asks for
//! before a window may come forward. KWin will bring a window up when asked over
//! D-Bus, the way KDE's own window search does.

use std::collections::HashMap;

use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

const KWIN: &str = "org.kde.KWin";

/// id, title, icon, kind of match, relevance, extras
type Found = (String, String, String, i32, f64, HashMap<String, OwnedValue>);

/// Brings our own window up, and no other that happens to share its name.
pub fn raise() -> zbus::Result<()> {
    let bus = Connection::session()?;
    let runner = Some("org.kde.krunner1");
    let found: Vec<Found> = bus.call_method(Some(KWIN), "/WindowsRunner", runner, "Match", &"Needle")?.body().deserialize()?;
    for (id, ..) in found {
        // "0_{window}": the number is what to do with it, and 0 is bring it up.
        let Some(window) = id.strip_prefix("0_") else { continue };
        let about: HashMap<String, OwnedValue> = bus.call_method(Some(KWIN), "/KWin", Some(KWIN), "getWindowInfo", &window)?.body().deserialize()?;
        let ours = about.get("pid").and_then(|p| i32::try_from(p).ok()) == i32::try_from(std::process::id()).ok();
        if ours {
            bus.call_method(Some(KWIN), "/WindowsRunner", runner, "Run", &(id.as_str(), ""))?;
        }
    }
    Ok(())
}
