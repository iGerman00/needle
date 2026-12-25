//! Everything that asks for the window from outside it: a second start, the
//! quick key, the tray. A hidden window does not draw, so what to do is settled
//! here, on whichever thread the asking happens.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use eframe::egui::Context;
#[cfg(not(target_os = "macos"))]
use eframe::egui::ViewportCommand;

/// Long enough for a click on the tray, which takes the focus before it counts.
const JUST_LEFT: Duration = Duration::from_millis(400);
/// A double click is one wish, not two.
const ONE_CLICK: Duration = Duration::from_millis(600);

pub enum Ask {
    /// Needle was started again, or the quick key pressed.
    Call(Vec<PathBuf>),
    TrayClick,
    Show,
    ChooseFiles,
    Quit,
}

/// What the window should do about it.
#[derive(Debug, PartialEq)]
pub enum Order {
    Show(Vec<PathBuf>),
    PutAway,
    ChooseFiles,
    Quit,
}

#[derive(Default)]
struct Front {
    now: bool,
    left: Option<Instant>,
    /// Put away by us, and not brought back since. Word that the focus is gone
    /// can come late.
    hidden: bool,
    /// Hidden so that only we can bring it back. X11 may still call it focused.
    gone: bool,
    /// What the window library last said about the focus.
    said: bool,
    clicked: Option<Instant>,
}

impl Front {
    fn saw(&mut self, focused: bool) {
        if focused && !self.said && !self.gone {
            self.hidden = false;
        }
        self.said = focused;
        let now = focused && !self.hidden;
        if self.now && !now && !self.hidden {
            self.left = Some(Instant::now());
        }
        self.now = now;
    }

    fn order(&mut self, ask: Ask) -> Option<Order> {
        let order = match ask {
            Ask::Call(paths) if paths.is_empty() && self.now && !self.hidden => Order::PutAway,
            Ask::Call(paths) => Order::Show(paths),
            Ask::TrayClick => {
                if self.clicked.is_some_and(|t| t.elapsed() < ONE_CLICK) {
                    return None;
                }
                self.clicked = Some(Instant::now());
                let here = !self.hidden && (self.now || self.left.is_some_and(|t| t.elapsed() < JUST_LEFT));
                if here { Order::PutAway } else { Order::Show(Vec::new()) }
            }
            Ask::Show => Order::Show(Vec::new()),
            Ask::ChooseFiles => Order::ChooseFiles,
            Ask::Quit => Order::Quit,
        };
        if order != Order::PutAway && order != Order::Quit {
            self.hidden = false;
            self.gone = false;
        }
        Some(order)
    }
}

type Raise = Box<dyn Fn(Option<String>) + Send + Sync>;

pub struct Bell {
    front: Mutex<Front>,
    raise: Raise,
    orders: Sender<Order>,
    ctx: Context,
}

impl Bell {
    pub fn new(raise: impl Fn(Option<String>) + Send + Sync + 'static, orders: Sender<Order>, ctx: Context) -> Self {
        Self { front: Mutex::new(Front { now: true, said: true, ..Default::default() }), raise: Box::new(raise), orders, ctx }
    }

    fn front(&self) -> std::sync::MutexGuard<'_, Front> {
        self.front.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `token` is the desktop's permission to come forward, where there is one.
    pub fn ring(&self, ask: Ask, token: Option<String>) {
        let Some(order) = self.front().order(ask) else { return };
        if matches!(order, Order::Show(_) | Order::ChooseFiles) {
            // macOS does all of it natively. It ignores a request for focus while the window is still unfolding.
            #[cfg(not(target_os = "macos"))]
            {
                self.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                self.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                self.ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            (self.raise)(token);
        }
        let _ = self.orders.send(order);
        self.ctx.request_repaint();
    }

    /// Tells whether the window is in front, on every pass, drawn or not.
    pub fn in_front(&self, now: bool) {
        self.front().saw(now);
    }

    /// `gone`: there is no taskbar button or the like to bring it back with.
    pub fn put_away(&self, gone: bool) {
        let mut f = self.front();
        f.hidden = true;
        f.gone = gone;
        f.left = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_again_puts_it_away_and_back() {
        let mut f = Front { now: true, ..Default::default() };
        assert_eq!(f.order(Ask::Call(vec![])), Some(Order::PutAway));
        f.now = false;
        assert_eq!(f.order(Ask::Call(vec![])), Some(Order::Show(vec![])));
        f.now = true;
        assert_eq!(f.order(Ask::Call(vec!["a.wav".into()])), Some(Order::Show(vec!["a.wav".into()])));
    }

    #[test]
    fn a_tray_click_takes_the_focus_first() {
        let mut f = Front { left: Some(Instant::now()), ..Default::default() };
        assert_eq!(f.order(Ask::TrayClick), Some(Order::PutAway));
        assert_eq!(f.order(Ask::TrayClick), None, "second half of a double click");
        let long_ago = Instant::now().checked_sub(Duration::from_secs(5));
        let mut f = Front { left: long_ago, clicked: long_ago, ..Default::default() };
        assert_eq!(f.order(Ask::TrayClick), Some(Order::Show(vec![])));
    }

    #[test]
    fn a_hidden_window_comes_back_even_if_called_focused() {
        let hidden = || Front { now: true, said: true, hidden: true, ..Default::default() };
        let mut f = hidden();
        f.saw(true);
        assert_eq!(f.order(Ask::Call(vec![])), Some(Order::Show(vec![])));
        f.saw(true);
        assert_eq!(f.order(Ask::Call(vec![])), Some(Order::PutAway));
        let mut f = Front { gone: true, ..hidden() };
        f.saw(false);
        f.saw(true);
        assert_eq!(f.order(Ask::Call(vec![])), Some(Order::Show(vec![])));
        assert_eq!(hidden().order(Ask::TrayClick), Some(Order::Show(vec![])));
    }

    #[test]
    fn brought_back_from_the_taskbar_it_counts_as_in_front() {
        let mut f = Front { now: true, said: true, hidden: true, ..Default::default() };
        f.saw(false);
        assert_eq!(f.left, None, "it was put away, not left");
        f.saw(true);
        assert_eq!(f.order(Ask::Call(vec![])), Some(Order::PutAway));
    }
}
