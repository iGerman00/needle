//! Dragging files out on X11, following the XDND protocol. The window keeps its
//! pointer grab during a drag, so this watches the pointer instead of taking it.

use std::error::Error;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware, XdndSelection, XdndEnter, XdndPosition, XdndStatus, XdndLeave, XdndDrop, XdndFinished, XdndActionCopy,
        TARGETS,
        URIS: b"text/uri-list",
    }
}

const VERSION: u32 = 5;

struct Drag<'a> {
    x: &'a RustConnection,
    atoms: Atoms,
    me: Window,
    uris: &'a str,
    target: Window,
    accepted: bool,
    /// A position was sent and not yet answered.
    waiting: Option<Instant>,
    finished: bool,
}

/// Blocks until the button is released and the files are handed over.
pub fn drag(own: Window, uris: &str) -> Result<(), Box<dyn Error>> {
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let atoms = Atoms::new(&x)?.reply()?;
    let me = x.generate_id()?;
    x.create_window(0, me, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?;
    x.set_selection_owner(me, atoms.XdndSelection, CURRENT_TIME)?;
    let mut d = Drag { x: &x, atoms, me, uris, target: NONE, accepted: false, waiting: None, finished: false };
    let mut last = (i16::MIN, i16::MIN);
    loop {
        d.answer()?;
        let at = x.query_pointer(root)?.reply()?;
        if !at.mask.contains(KeyButMask::BUTTON1) {
            break;
        }
        let over = d.aware_window(root, own)?;
        if over != d.target {
            d.leave()?;
            d.target = over;
            if over != NONE {
                d.send(atoms.XdndEnter, [me, VERSION << 24, atoms.URIS, 0, 0])?;
            }
            last = (i16::MIN, i16::MIN);
        }
        let ready = d.waiting.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        if d.target != NONE && ready && last != (at.root_x, at.root_y) {
            last = (at.root_x, at.root_y);
            d.point(last)?;
        }
        x.flush()?;
        std::thread::sleep(Duration::from_millis(12));
    }
    // Let the target answer the final position before deciding.
    let patience = Instant::now();
    while d.target != NONE && d.waiting.is_some() && patience.elapsed() < Duration::from_millis(500) {
        d.answer()?;
        std::thread::sleep(Duration::from_millis(5));
    }
    if d.target == NONE || !d.accepted {
        d.leave()?;
        x.flush()?;
        return Ok(());
    }
    d.send(atoms.XdndDrop, [me, 0, CURRENT_TIME, 0, 0])?;
    x.flush()?;
    let patience = Instant::now();
    while !d.finished && patience.elapsed() < Duration::from_secs(10) {
        d.answer()?;
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

impl Drag<'_> {
    fn send(&self, kind: Atom, data: [u32; 5]) -> Result<(), Box<dyn Error>> {
        let event = ClientMessageEvent::new(32, self.target, kind, data);
        self.x.send_event(false, self.target, EventMask::NO_EVENT, event)?;
        Ok(())
    }

    fn point(&mut self, (x, y): (i16, i16)) -> Result<(), Box<dyn Error>> {
        let at = (x as u16 as u32) << 16 | y as u16 as u32;
        self.send(self.atoms.XdndPosition, [self.me, 0, at, CURRENT_TIME, self.atoms.XdndActionCopy])?;
        self.waiting = Some(Instant::now());
        Ok(())
    }

    fn leave(&mut self) -> Result<(), Box<dyn Error>> {
        if self.target != NONE {
            self.send(self.atoms.XdndLeave, [self.me, 0, 0, 0, 0])?;
        }
        self.target = NONE;
        self.accepted = false;
        self.waiting = None;
        Ok(())
    }

    /// The outermost window under the pointer that takes drops; none over ourselves.
    fn aware_window(&self, root: Window, own: Window) -> Result<Window, Box<dyn Error>> {
        let mut w = root;
        for _ in 0..32 {
            // Windows can vanish between two questions.
            let Ok(p) = self.x.query_pointer(w)?.reply() else { return Ok(NONE) };
            w = p.child;
            if w == NONE || w == own {
                return Ok(NONE);
            }
            let aware = self.x.get_property(false, w, self.atoms.XdndAware, AtomEnum::ANY, 0, 1)?.reply();
            if aware.is_ok_and(|a| a.value_len > 0) {
                return Ok(w);
            }
        }
        Ok(NONE)
    }

    fn answer(&mut self) -> Result<(), Box<dyn Error>> {
        while let Some(event) = self.x.poll_for_event()? {
            match event {
                Event::ClientMessage(m) if m.type_ == self.atoms.XdndStatus => {
                    let d = m.data.as_data32();
                    if d[0] == self.target {
                        self.accepted = d[1] & 1 == 1;
                        self.waiting = None;
                    }
                }
                Event::ClientMessage(m) if m.type_ == self.atoms.XdndFinished => self.finished = true,
                Event::SelectionRequest(r) => {
                    let property = if r.property == NONE { r.target } else { r.property };
                    let given = if r.target == self.atoms.URIS {
                        self.x.change_property8(PropMode::REPLACE, r.requestor, property, self.atoms.URIS, self.uris.as_bytes())?;
                        property
                    } else if r.target == self.atoms.TARGETS {
                        self.x.change_property32(PropMode::REPLACE, r.requestor, property, AtomEnum::ATOM, &[self.atoms.TARGETS, self.atoms.URIS])?;
                        property
                    } else {
                        NONE
                    };
                    let reply = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: r.time, requestor: r.requestor, selection: r.selection, target: r.target, property: given };
                    self.x.send_event(false, r.requestor, EventMask::NO_EVENT, reply)?;
                    self.x.flush()?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// A minimized window is unmapped already, so hiding it goes unnoticed unless the
/// window manager is told (ICCCM 4.1.4).
pub fn withdraw(window: u32) -> Result<(), Box<dyn Error>> {
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let event = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: root, window, from_configure: false };
    c.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event)?.check()?;
    Ok(())
}
