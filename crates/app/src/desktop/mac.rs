//! Hiding and showing the way macOS programs do. Hiding hands the focus back to
//! the program that had it, which folding the window into the Dock does not.

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;

/// Runs once the current event is dealt with, so the window library is never
/// called back in the middle of its own work.
fn soon(work: impl FnOnce(&NSApplication) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(main) = MainThreadMarker::new() {
            work(&NSApplication::sharedApplication(main));
        }
    });
}

pub fn hide() {
    soon(|app| app.hide(None));
}

/// Whether the window is folded into the Dock. Only the main thread can tell.
pub fn minimized() -> bool {
    MainThreadMarker::new().is_some_and(|main| NSApplication::sharedApplication(main).windows().iter().any(|w| w.isMiniaturized()))
}

/// Works from any thread, and whether Needle is hidden, in the Dock or behind others.
pub fn show() {
    soon(|app| {
        app.unhide(None);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        for window in app.windows() {
            // Leaves out the menu bar icon, which is a window too.
            if window.canBecomeMainWindow() || window.isMiniaturized() {
                if window.isMiniaturized() {
                    window.deminiaturize(None);
                }
                window.makeKeyAndOrderFront(None);
                window.orderFrontRegardless();
            }
        }
    });
}
