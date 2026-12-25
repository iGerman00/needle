//! What Wayland leaves out and KWin will do when asked over D-Bus: bring our window up
//! without a pass, and hide it. A Wayland window cannot hide without closing, but KWin
//! can minimize it and leave it out of the taskbar and the window switcher.

use std::path::PathBuf;

use super::bus;

const TOOLS: &str = "
const every = workspace.windowList ? workspace.windowList() : workspace.clientList();
const ours = (w) => w.pid === PID && w.normalWindow;
const mine = every.filter(ours);
function tuck(w, away) { w.skipTaskbar = away; w.skipPager = away; w.skipSwitcher = away; }
";
/// Brought back by other means, it gets its place in the taskbar back as well.
const HIDE: &str = "
for (const w of mine) {
    w.minimizedChanged.connect(() => { if (!w.minimized) tuck(w, false); });
    tuck(w, true);
    w.minimized = true;
}
";
const SHOW: &str = "
for (const w of mine) {
    tuck(w, false);
    w.minimized = false;
    if ('activeWindow' in workspace) workspace.activeWindow = w; else workspace.activeClient = w;
}
";
/// The first window may not be up yet.
const FOLLOW: &str = "
const follow = (w) => w.minimizedChanged.connect(() => tuck(w, w.minimized));
mine.forEach(follow);
(workspace.windowAdded || workspace.clientAdded).connect((w) => { if (ours(w)) follow(w); });
";
const NAMES: [&str; 3] = ["hide", "show", "follow"];

fn plugin(name: &str) -> String {
    format!("needle-{}-{name}", std::process::id())
}

/// KWin reads the script after it has answered, so the file has to outlast the call.
fn file(name: &str) -> PathBuf {
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join(plugin(name) + ".js")
}

fn call(method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> zbus::Result<zbus::Message> {
    bus()?.call_method(Some("org.kde.KWin"), "/Scripting", Some("org.kde.kwin.Scripting"), method, body)
}

fn run(name: &str, script: &str) -> zbus::Result<()> {
    let file = file(name);
    std::fs::write(&file, format!("const PID = {};{TOOLS}{script}", std::process::id())).map_err(|e| zbus::Error::Failure(e.to_string()))?;
    call("unloadScript", &plugin(name))?;
    let id: i32 = call("loadScript", &(file.to_string_lossy().as_ref(), plugin(name)))?.body().deserialize()?;
    if id < 0 {
        return Err(zbus::Error::Failure("KWin did not take the script".into()));
    }
    call("start", &())?;
    Ok(())
}

pub fn hide() -> zbus::Result<()> {
    run("hide", HIDE)
}

/// Brings our own window up, hidden or not.
pub fn show() -> zbus::Result<()> {
    run("show", SHOW)
}

/// Whether minimizing also takes the window off the taskbar.
pub fn follow(on: bool) -> zbus::Result<()> {
    if on { run("follow", FOLLOW) } else { call("unloadScript", &plugin("follow")).map(drop) }
}

pub fn tidy() {
    for name in NAMES {
        let file = file(name);
        if file.exists() {
            let _ = call("unloadScript", &plugin(name));
            let _ = std::fs::remove_file(file);
        }
    }
}

/// The session is ending, and waits for every window to close.
pub fn leaving() -> bool {
    let ask = || -> zbus::Result<bool> {
        bus()?.call_method(Some("org.kde.ksmserver"), "/KSMServer", Some("org.kde.KSMServerInterface"), "isShuttingDown", &())?.body().deserialize()
    };
    ask().unwrap_or(false)
}
