//! Linux: Hyprland tells everything itself. On other desktops X11 does, and through XWayland also
//! for most games on Wayland. Other Wayland windows can't be seen there.

use rune_x11::XcbConn;
use rune_x11::xproto::KeyButMask;

use super::hyprland::{self, Hyprland};
use super::{Button, Plan, Program, Send};

pub struct System {
    hyprland: Option<Hyprland>,
    x11: Option<X11>,
}

/// The program a process runs. Wine writes the Windows path here, so it's `RustClient.exe` for a
/// game that runs through Proton too.
fn process(pid: u32) -> Option<String> {
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let path = String::from_utf8_lossy(line.split(|b| *b == 0).next()?).into_owned();
    path.rsplit(['/', '\\']).next().map(Into::into).filter(|name: &String| !name.is_empty())
}

/// Windows programs go by their file, others by the class of their window, since many share a
/// file such as `java`.
pub fn program(pid: Option<u32>, class: String, title: String) -> Option<Program> {
    if pid == Some(std::process::id()) {
        return None;
    }
    let file = pid.and_then(process);
    let class = Some(class).filter(|c| !c.is_empty());
    let windows = file.as_ref().is_some_and(|f| f.to_lowercase().ends_with(".exe"));
    let (name, alias) = if windows || class.is_none() { (file?, class) } else { (class?, file) };
    Some(Program { alias: alias.filter(|a| *a != name), name, title, icon: None })
}

impl System {
    pub fn new(send: Option<Send>) -> Self {
        Self { hyprland: Hyprland::new(send), x11: None }
    }

    pub fn prepare(&mut self, plan: &Plan) {
        if let Some(hyprland) = &mut self.hyprland {
            hyprland.bind(plan);
        }
    }

    /// Hyprland reports buttons as they are pressed.
    pub fn polls_buttons(&self) -> bool {
        self.hyprland.is_none() || !hyprland::takes_bindings()
    }

    fn x11<T>(&mut self, ask: impl FnOnce(&X11) -> Option<T>) -> Option<T> {
        if self.x11.as_ref().is_some_and(|x| x.conn.sync().is_err()) {
            self.x11 = None;
        }
        if self.x11.is_none() {
            self.x11 = X11::connect();
        }
        ask(self.x11.as_ref()?)
    }

    pub fn front(&mut self) -> Option<Program> {
        match &self.hyprland {
            Some(hyprland) => hyprland.front(),
            None => self.x11(|x| x.program(*x.windows(x.root, x.active).first()?, false)),
        }
    }

    pub fn open(&mut self) -> Vec<Program> {
        match &self.hyprland {
            Some(hyprland) => hyprland.open(),
            None => {
                let all = |x: &X11| x.windows(x.root, x.clients).iter().filter_map(|w| x.program(*w, true)).collect();
                self.x11(|x| Some(all(x))).unwrap_or_default()
            }
        }
    }

    pub fn pressed(&mut self, button: Button) -> bool {
        let mask = match button {
            Button::Right => KeyButMask::BUTTON3,
            Button::Middle => KeyButMask::BUTTON2,
            // X11 tells about five buttons only, and the wheel takes two of them.
            Button::Back | Button::Forward => return false,
        };
        self.x11(|x| x.conn.query_pointer(x.root).ok()?.reply().ok()).is_some_and(|p| p.mask.bits() & mask.bits() != 0)
    }
}

struct X11 {
    conn: XcbConn,
    root: u32,
    active: u32,
    clients: u32,
    pid: u32,
    title: u32,
}

const CARDINAL: u32 = 6;
const WINDOW: u32 = 33;
const WM_NAME: u32 = 39;
const WM_CLASS: u32 = 67;
const ANY: u32 = 0;

impl X11 {
    fn connect() -> Option<Self> {
        let (conn, screen) = rune_x11::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atom = |name: &str| Some(conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom);
        let (active, clients) = (atom("_NET_ACTIVE_WINDOW")?, atom("_NET_CLIENT_LIST")?);
        let (pid, title) = (atom("_NET_WM_PID")?, atom("_NET_WM_NAME")?);
        Some(Self { root, active, clients, pid, title, conn })
    }

    fn numbers(&self, window: u32, property: u32, kind: u32) -> Vec<u32> {
        let reply = self.conn.get_property(false, window, property, kind, 0, 1024).ok().and_then(|c| c.reply().ok());
        reply.and_then(|r| r.value32().map(Iterator::collect)).unwrap_or_default()
    }

    fn windows(&self, window: u32, property: u32) -> Vec<u32> {
        self.numbers(window, property, WINDOW).into_iter().filter(|w| *w != 0).collect()
    }

    fn text(&self, window: u32, property: u32) -> String {
        let reply = self.conn.get_property(false, window, property, ANY, 0, 1024).ok().and_then(|c| c.reply().ok());
        reply.map(|r| String::from_utf8_lossy(&r.value).into_owned()).unwrap_or_default()
    }

    fn program(&self, window: u32, titled: bool) -> Option<Program> {
        // Two names, each with a zero at its end. The second one is the class.
        let class = self.text(window, WM_CLASS).split('\0').nth(1).unwrap_or_default().to_owned();
        let title =
            [self.title, WM_NAME].iter().filter(|_| titled).map(|p| self.text(window, *p)).find(|t| !t.is_empty());
        program(self.numbers(window, self.pid, CARDINAL).first().copied(), class, title.unwrap_or_default())
    }
}
