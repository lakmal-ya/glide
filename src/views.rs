//! What the menu bar, the dock and the panels look like. A view paints itself and, in the same pass, writes down what
//! can be clicked, so the two cannot disagree.
use crate::chat::Who;
use crate::hear::Now;
use crate::app::{Found, Panel, State};
use crate::apps::Shape;
use crate::dock;
use crate::gfx::{rect, Align::*, Painter, Rect, Rgba};
use crate::query;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Start,
    Spotlight,
    Home,
    /// Every window out of the way, or back.
    Desktop,
    Quick,
    System,
    /// The menu of the program in front.
    Front,
    App(String),
    /// A page of the Windows settings, a folder or a program.
    Go(&'static str),
    OpenNew(String),
    Admin(String),
    Pin(String),
    Focus(isize),
    Close(isize),
    CloseAll(String),
    /// All its windows side by side.
    Windows(String),
    /// Coloured buttons or those of Windows.
    Buttons(String),
    Hide(String),
    Reveal(String),
    EmptyBin,
    Pick(usize),
    /// The downloads in the dock, one of them, their folder.
    Stack,
    /// Out of a folder in it, back to the one around it.
    StackBack,
    Download(usize),
    Downloads,
    Toggle,
    /// One line of the list of players.
    Play(u32),
    Next,
    Previous,
    Seek,
    Volume,
    Mute,
    Brightness,
    /// What uses the memory and what starts with Windows.
    Memory,
    Starter(usize),
    /// What Windows shows without being asked: one kind of it, all off, as it was.
    Calm,
    Kind(usize),
    CalmAll,
    CalmBack,
    /// A menu of the program in front, and a line of it.
    BarMenu(usize),
    BarLine(usize),
    Activity,
    /// The window with everything that runs.
    Tasks,
    /// The same window, with the programs that can be removed.
    Remove,
    /// The network, looked after: page, range, one column of the graph, a program.
    Network,
    Tab(usize),
    Range(usize),
    Column(usize),
    Scan,
    Block(String),
    BlockAll,
    StopLinux,
    /// A window nobody used for a while.
    CloseIdle(isize),
    Timer(u64),
    TimerStop,
    Wifi,
    Bluetooth,
    Refresh,
    Dark,
    NightLight,
    Taskbar,
    Power(usize),
    Month(i32),
    /// A day of the calendar; the things to do on it: write one down, done, gone.
    Day((i32, i32, i32)),
    Write,
    Done(u32),
    Forget(u32),
    /// The island: open what it is about; put the message away.
    Isle,
    IsleAway,
    /// What its buttons do: write it down, open the program to answer.
    IsleRemind,
    IsleReply,
    /// Talking with an AI: open it, with this one, begin anew, send or stop, copy an answer.
    Chat,
    ChatTo(Who),
    ChatNew,
    ChatSend,
    ChatCopy(usize),
    /// Speak instead of typing; and that, from the search.
    Mic,
    Talk,
    /// The weather and the live wallpaper; one of the towns that were found; its name is typed.
    Weather,
    Town(usize),
    Lock,
    Sleep,
    /// Off, with everything that is open kept on the disk.
    Keep,
    Restart,
    ShutDown,
    Settings,
    /// The file with everything that has no switch.
    File,
    Set(Opt),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opt {
    Size(u8),
    Magnify,
    AutoHide,
    FullScreen,
    Corners,
    Genie,
    Lights,
    Nap,
    /// What was busy, for 30 days.
    Remember,
    Ready,
    Again,
    /// The terminal opens the light Linux.
    Light,
    Load,
    Net,
    /// Short messages about the network.
    Tell,
    Clock,
    Calendar,
    System,
    Music,
    Ai,
    Todo,
    Weather,
    /// Fahrenheit.
    Degrees,
    /// What moves over the wallpaper.
    Live(u8),
    Side,
    StackView(u8),
    StackSort(u8),
    StackLook(u8),
    Accent(usize),
    Glass(usize),
    /// One of `THEMES`.
    Theme(usize),
    Island,
    /// Buttons for messages that ask for something; the small AI.
    Suggest,
    Brain,
    /// Reading aloud.
    Speak,
    Hear,
    Profile(usize),
    Font(i8),
    Keys,
    Gestures,
    Login,
}

const ACTIVITY: f32 = 470.0;
const NETWORK: f32 = 540.0;
const UP: u32 = 0xff9f0a;

/// Windows in the list of those nobody uses.
pub const IDLE: usize = 4;

/// Small, medium and large icons in the dock.
pub const SIZES: [f32; 3] = [36.0, 44.0, 54.0];

impl Act {
    pub fn slides(&self) -> bool {
        matches!(self, Act::Seek | Act::Volume | Act::Brightness)
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub text: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub tint: Rgba,
    /// Of the menu bar and the dock, which show more of what is behind them.
    pub thin: Rgba,
    pub rim: Rgba,
}

pub const WARN: Rgba = Rgba(1.0, 0.62, 0.2, 1.0);
pub const GOOD: Rgba = Rgba(0.3, 0.8, 0.48, 1.0);
pub const BAD: Rgba = Rgba(0.95, 0.33, 0.33, 1.0);

/// The first `OFFERED` can be chosen one by one; the others belong to a theme.
pub const ACCENTS: [u32; 14] = [0x0a84ff, 0xbf5af2, 0xff375f, 0xff453a, 0xff9f0a, 0xffd60a, 0x32d74b, 0x8e8e93, 0xff8a5c, 0x35c9bd, 0xff6b3d, 0x2fcf8b, 0x9182ff, 0xff7f9d];
pub const OFFERED: usize = 8;
/// A glass and an accent that are taken from the wallpaper, `Config::tone`.
pub const WALLPAPER: usize = 14;
/// Name, glass, accent.
pub const THEMES: [(&str, usize, usize); 8] = [("Clear", LIQUID, 0), ("Wallpaper", WALLPAPER, WALLPAPER), ("Dunes", 8, 8), ("Aurora", 9, 9), ("Ember", 10, 10), ("Emerald", 11, 11), ("Midnight", 12, 12), ("Sakura", 13, 13)];

/// Clear glass, whose edges bend what is behind them, and with light on it.
pub fn bends(style: usize) -> bool {
    style == LIQUID || style >= OFFERED
}
/// Dark, light, how much of it.
pub fn style(i: usize, tone: [u32; 3]) -> (u32, u32, f32) {
    if i == WALLPAPER { (tone[0], tone[1], THEMED) } else { STYLES[i.min(STYLES.len() - 1)] }
}
pub fn accent(i: usize, tone: [u32; 3]) -> u32 {
    if i == WALLPAPER { tone[2] } else { ACCENTS[i.min(ACCENTS.len() - 1)] }
}
const THEMED: f32 = 0.8;

/// The one that is clear, with edges that bend the light.
pub const LIQUID: usize = 1;
/// Colours of the glass: dark, light, and how much of it there is.
pub const STYLES: [(u32, u32, f32); 14] = [(0x1e1e20, 0xf5f5f7, 1.0), (0x08080c, 0xffffff, 0.45), (0x3c3c44, 0xffffff, 1.2), (0x040406, 0xe2e2ea, 1.3), (0x0a2c4c, 0xc9e3fb, 1.1), (0x4a1a2e, 0xfbd3e0, 1.1), (0x2c1a52, 0xdfd2fb, 1.1), (0x0f3524, 0xcdf0da, 1.1), (0x3a1734, 0xf9dce6, THEMED), (0x0b2b3a, 0xcfeff0, THEMED), (0x3d150f, 0xfbdfd0, THEMED), (0x06302b, 0xcdf1e3, THEMED), (0x17143b, 0xdcdbf9, THEMED), (0x4a2034, 0xfde2e8, THEMED)];

/// Black can be read on it better than white.
fn bright(c: u32) -> bool {
    let [_, r, g, b] = c.to_be_bytes().map(|v| v as f32);
    0.299 * r + 0.587 * g + 0.114 * b > 148.0
}

impl Theme {
    /// The same with another glass. What can be read stays readable.
    fn glass(self, (d, l, much): (u32, u32, f32), dark: bool) -> Theme {
        let c = Rgba::hex(if dark { d } else { l });
        // Without transparency there is none in any colour.
        // Never so clear that nothing can be read on it.
        let see = |was: Rgba, least: f32| if was.3 >= 1.0 { c } else { c.a((was.3 * much).clamp(least, 0.94)) };
        Theme { tint: see(self.tint, 0.5), thin: see(self.thin, 0.12), ..self }
    }
    /// White on black, whatever the rest looks like.
    pub fn island(self) -> Theme {
        Theme { text: Rgba::hex(0xffffff), tint: Rgba::hex(0), thin: Rgba::hex(0), rim: Rgba(1.0, 1.0, 1.0, 0.1), ..self }
    }
    /// As the user chose it.
    pub fn of(c: &crate::config::Config, dark: bool, clear: bool) -> Theme {
        Theme::new(dark, clear, accent(c.accent, c.tone)).glass(style(c.glass, c.tone), dark)
    }
    pub fn new(dark: bool, clear: bool, accent: u32) -> Theme {
        let see = |a: f32| if clear { a } else { 1.0 };
        let on_accent = Rgba::hex(if bright(accent) { 0x1d1d1f } else { 0xffffff });
        let accent = Rgba::hex(accent);
        match dark {
            true => Theme { text: Rgba::hex(0xf5f5f7), accent, on_accent, tint: Rgba::hex(0x1e1e20).a(see(0.74)), thin: Rgba::hex(0x1e1e20).a(see(0.46)), rim: Rgba(1.0, 1.0, 1.0, 0.16) },
            false => Theme { text: Rgba::hex(0x1d1d1f), accent, on_accent, tint: Rgba::hex(0xf5f5f7).a(see(0.76)), thin: Rgba::hex(0xf5f5f7).a(see(0.52)), rim: Rgba(1.0, 1.0, 1.0, 0.55) },
        }
    }
    pub fn soft(&self) -> Rgba {
        self.text.a(0.62)
    }
    pub fn card(&self) -> Rgba {
        self.text.a(0.065)
    }
}

pub struct Ui<'a, 'b> {
    pub p: &'a Painter<'b>,
    pub s: &'a State,
    pub t: Theme,
    pub hits: Vec<(Rect, Act)>,
    pub hover: Option<Act>,
}

/// Height of the menu bar.
pub const BAR: f32 = 30.0;
/// Height of a short message below it.
const NOTE: f32 = 44.0;
const COLUMN: f32 = 300.0;
const OPTION: f32 = 32.0;
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const LINE: f32 = 28.0;
/// The answer to why it is slow, with the gap below it.
const WHY: f32 = 64.0;
const FIELD: f32 = 60.0;
const CELL: f32 = 106.0;
const PAD: f32 = 16.0;
/// One thing in the grid of downloads, a line of the list, a step of the fan.
const STACK_CELL: (f32, f32) = (120.0, 120.0);
const STACK_LINE: f32 = 34.0;
const STACK_STEP: f32 = 62.0;
const STACK_TOP: f32 = 46.0;
const STACK_FOOT: f32 = 12.0;
/// A fan has so many things and no more.
const FAN: usize = 10;
/// The names of those at the top are turned and need some air above them.
const FAN_HEAD: f32 = 34.0;
/// Width of the fan, and where in it the icon next to the dock has its middle.
const FAN_WIDE: f32 = 400.0;
pub const FAN_AT: f32 = 268.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shelf {
    Fan,
    Grid,
    List,
}

/// How the downloads are shown now: as on a Mac the newest in a fan, unless somebody chose
/// something else. A folder that was opened in there is never a fan.
pub fn shelf_view(s: &State) -> Shelf {
    match s.cfg.stack_view {
        _ if s.stack.items.is_empty() => Shelf::Grid,
        3 => Shelf::List,
        2 => Shelf::Grid,
        _ if !s.stack_dirs.is_empty() => Shelf::Grid,
        _ => Shelf::Fan,
    }
}

/// Where the things are: how many beside each other, the height of a row, of what is seen and of all.
pub struct Rows {
    pub beside: usize,
    pub row: f32,
    pub seen: f32,
    pub all: f32,
}
pub fn shelf_rows(s: &State) -> Rows {
    // One more leads to the folder.
    let n = s.stack.items.len() + 1;
    let (beside, row, most) = match shelf_view(s) {
        Shelf::List => (1, STACK_LINE, 15),
        _ => (match n { 0..=6 => 3, 7..=12 => 4, _ => 5 }, STACK_CELL.1, 4),
    };
    let rows = n.div_ceil(beside);
    // The dock is below it, and the menu bar above.
    let fit = ((s.room - s.shelf() - 50.0 - STACK_TOP - STACK_FOOT) / row).max(1.0) as usize;
    Rows { beside, row, seen: rows.min(most).min(fit) as f32 * row, all: rows as f32 * row }
}
pub fn fan_shown(s: &State) -> usize {
    let fit = ((s.room - s.shelf() - 50.0 - FAN_HEAD) / STACK_STEP).max(2.0) as usize - 1;
    s.stack.items.len().min(FAN).min(fit)
}
/// What a click on this one does. The last one is no file.
pub fn stack_act(s: &State, i: usize) -> Act {
    let files = if shelf_view(s) == Shelf::Fan { fan_shown(s) } else { s.stack.items.len() };
    if i < files { Act::Download(i) } else { Act::Downloads }
}
/// The bow of the fan so many steps from the dock: how far to the right, how far up, how much turned.
fn bow(i: f32) -> (f32, f32, f32) {
    const BEND: f32 = 0.75;
    (BEND * i * i, STACK_STEP * i, (2.0 * BEND * i / STACK_STEP).atan())
}
fn shelf_size(s: &State) -> (f32, f32) {
    let r = shelf_rows(s);
    match shelf_view(s) {
        _ if s.stack.items.is_empty() => (STACK_CELL.0 * 3.0 + 2.0 * PAD, STACK_TOP + 104.0),
        Shelf::Fan => (FAN_WIDE, FAN_HEAD + STACK_STEP * (fan_shown(s) + 1) as f32),
        Shelf::Grid => (STACK_CELL.0 * r.beside as f32 + 2.0 * PAD, STACK_TOP + r.seen + STACK_FOOT),
        Shelf::List => (380.0, STACK_TOP + r.seen + STACK_FOOT),
    }
}
const ROW: f32 = 40.0;
pub const COLUMNS: usize = 6;
pub const SHOWN: usize = 18;
pub const ROWS: usize = 9;

mod sym {
    pub const SEARCH: u32 = 0xE721;
    pub const PLAY: u32 = 0xF5B0;
    pub const PAUSE: u32 = 0xF8AE;
    pub const NEXT: u32 = 0xF8AD;
    pub const PREVIOUS: u32 = 0xF8AC;
    pub const MUSIC: u32 = 0xEC4F;
    pub const TIMER: u32 = 0xE916;
    pub const WIFI: [u32; 4] = [0xE872, 0xE873, 0xE874, 0xE701];
    pub const NO_NET: u32 = 0xF384;
    pub const WIRED: u32 = 0xE839;
    pub const VOLUME: [u32; 4] = [0xE992, 0xE993, 0xE994, 0xE995];
    pub const MUTE: u32 = 0xE74F;
    pub const BELL: u32 = 0xEA8F;
    pub const CHECK: u32 = 0xE73E;
    pub const PLUS: u32 = 0xE710;
    pub const BLUETOOTH: u32 = 0xE702;
    pub const SCREEN: u32 = 0xE7F4;
    pub const DARK: u32 = 0xE708;
    pub const NIGHT: u32 = 0xF08C;
    pub const TASKBAR: u32 = 0xE90E;
    pub const SUN: u32 = 0xE706;
    pub const GEAR: u32 = 0xE713;
    pub const LEFT: u32 = 0xE76B;
    pub const RIGHT: u32 = 0xE76C;
    pub const CLOSE: u32 = 0xE8BB;
    pub const CALC: u32 = 0xE8EF;
    pub const WEB: u32 = 0xE774;
    pub const BOLT: u32 = 0xE945;
    pub const APP: u32 = 0xECAA;
}
pub use sym::{BELL, BOLT, MUTE, TIMER, VOLUME, WEB};

pub fn volume_symbol(v: f32, mute: bool) -> u32 {
    if mute { MUTE } else { VOLUME[(v * 3.0).ceil().clamp(0.0, 3.0) as usize] }
}

impl Ui<'_, '_> {
    fn hot(&self, a: &Act) -> bool {
        self.hover.as_ref() == Some(a)
    }
    fn hit(&mut self, r: Rect, a: Act) -> bool {
        let hot = self.hot(&a);
        self.hits.push((r, a));
        hot
    }
    fn round(&mut self, code: u32, r: Rect, size: f32, a: Act) {
        if self.hit(r, a) {
            self.p.fill(r, r.h / 2.0, self.t.text.a(0.10));
        }
        self.p.symbol(code, r, size, self.t.text);
    }
    /// Previous, play or pause, next; grey is what the program does not offer.
    fn player_buttons(&mut self, x: f32, y: f32, playing: bool, can: [bool; 3]) {
        let all = [(sym::PREVIOUS, 15.0, Act::Previous), (if playing { sym::PAUSE } else { sym::PLAY }, 18.0, Act::Toggle), (sym::NEXT, 15.0, Act::Next)];
        for (i, (code, size, a)) in all.into_iter().enumerate() {
            let r = rect(x + 42.0 * i as f32, y, 34.0, 34.0);
            if can[i] {
                self.round(code, r, size, a);
            } else {
                self.p.symbol(code, r, size, self.t.text.a(0.25));
            }
        }
    }
    fn chip(&mut self, label: &str, r: Rect, on: bool, a: Act) {
        let hot = self.hit(r, a);
        let (bg, fg) = if on { (self.t.accent, self.t.on_accent) } else { (self.t.text.a(if hot { 0.14 } else { 0.07 }), self.t.text) };
        self.p.fill(r, 10.0, bg);
        self.p.text(label, r, 13.0, 500, Center, fg);
    }
    /// A thick capsule that fills up, with its symbol inside.
    fn slider(&mut self, code: u32, r: Rect, v: f32, icon: Option<Act>, a: Act) {
        let hot = self.hit(r, a);
        self.p.fill(r, r.h / 2.0, self.t.text.a(if hot { 0.20 } else { 0.15 }));
        let full = rect(r.x, r.y, r.h + (r.w - r.h) * v, r.h);
        self.p.fill(full, r.h / 2.0, Rgba::hex(0xffffff));
        let left = rect(r.x, r.y, r.h, r.h);
        self.p.symbol(code, left, 14.0, Rgba::hex(0x55555a));
        if let Some(i) = icon {
            self.hits.push((left, i));
        }
    }
    /// The icon of a program on a tile of the same shape for all.
    fn icon(&self, key: &str, r: Rect) {
        let round = r.w * 0.23;
        if key == crate::apps::FILES {
            // A folder on blue.
            let u = r.w / 44.0;
            self.p.fill(r, round, Rgba::hex(0x2a8cf7));
            self.p.fill(rect(r.x + 9.0 * u, r.y + 11.0 * u, 13.0 * u, 10.0 * u), 2.5 * u, Rgba::hex(0xcfe6ff));
            self.p.fill(rect(r.x + 9.0 * u, r.y + 14.0 * u, 26.0 * u, 19.0 * u), 3.0 * u, Rgba::hex(0xcfe6ff));
            self.p.fill(rect(r.x + 9.0 * u, r.y + 18.0 * u, 26.0 * u, 15.0 * u), 3.0 * u, Rgba::hex(0xffffff));
            return;
        }
        if key == crate::apps::TASKS {
            // A pulse on black.
            let u = r.w / 44.0;
            self.p.fill(r, round, Rgba::hex(0xd9dade));
            self.p.fill(r.inset(2.5 * u), round * 0.85, Rgba::hex(0x17181b));
            let at = [(6.0, 24.0), (14.0, 24.0), (18.0, 13.0), (24.0, 33.0), (28.0, 19.0), (31.0, 24.0), (38.0, 24.0)].map(|(x, y): (f32, f32)| (r.x + x * u, r.y + y * u));
            for l in at.windows(2) {
                self.p.line(l[0], l[1], 2.2 * u, Rgba::hex(0x3ddc84));
            }
            return;
        }
        if key == crate::apps::TERMINAL {
            // A grey frame around a black screen, as on a Mac.
            self.p.fill(r, round, Rgba::hex(0xc9cace));
            let screen = r.inset(r.w * 0.05);
            self.p.fill(screen, screen.w * 0.21, Rgba::hex(0x1b1b1d));
            self.p.text(">_", rect(screen.x + r.w * 0.11, screen.y + r.w * 0.02, screen.w, r.w * 0.5), r.w * 0.31, 700, Left, Rgba::hex(0xffffff));
            return;
        }
        match self.s.icons.get(key) {
            Some(Some(i)) if i.shape == Shape::Full => self.p.image(i, r, round, 1.0),
            Some(Some(i)) => {
                self.p.fill(r, round, Rgba::hex(if i.shape == Shape::OnDark { 0x2b2b30 } else { 0xf6f6f9 }));
                self.p.image(i, r.inset(r.w * 0.14), 0.0, 1.0);
            }
            Some(None) => {
                self.p.fill(r, round, Rgba::hex(0xf6f6f9));
                self.p.symbol(sym::APP, r, r.h * 0.55, Rgba::hex(0x77777c));
            }
            None => {
                self.p.fill(r, round, self.t.card());
                self.s.want(key);
            }
        }
    }
    fn battery(&self, r: Rect) {
        let b = &self.s.battery;
        let body = rect(r.x, r.mid().1 - 6.0, 24.0, 12.0);
        self.p.stroke(body, 3.5, self.t.text.a(0.7), 1.2);
        self.p.fill(rect(body.right() + 1.2, body.y + 3.5, 2.0, 5.0), 1.0, self.t.text.a(0.7));
        let c = if b.plugged { GOOD } else if b.percent <= 10 { BAD } else if b.percent <= 20 { WARN } else { self.t.text };
        self.p.fill(rect(body.x + 2.2, body.y + 2.2, (body.w - 4.4) * b.percent as f32 / 100.0, body.h - 4.4), 1.8, c);
    }

    // ───── the dock ─────

    /// `w`, `h`: the canvas, which is larger than the glass so that icons can grow out of it.
    /// The newest downloads or a folder; how much has come, or how many are new.
    fn stack_icon(&self, r: Rect) {
        let u = r.w / 44.0;
        if self.s.panel == Some(crate::app::Panel::Downloads) {
            // What is in it stands above; the arrow puts it away.
            self.p.fill(r, r.w * 0.23, Rgba::hex(0xeef0f4));
            return self.p.symbol(0xE70D, r, 20.0 * u, Rgba::hex(0x1d7cf2));
        }
        let newest: Vec<_> = self.s.stack.items.iter().take(3).filter_map(|i| i.pic.as_ref()).collect();
        if self.s.cfg.stack_look == 0 && !newest.is_empty() {
            // The newest lies on top, those before look out from under it.
            for (i, pic) in newest.into_iter().enumerate().rev() {
                let room = r.inset(r.w * [0.03, 0.09, 0.12][i]);
                let k = (room.w / pic.w as f32).min(room.h / pic.h as f32);
                let (w, h) = (pic.w as f32 * k, pic.h as f32 * k);
                let at = rect(r.mid().0 - w / 2.0, r.mid().1 - h / 2.0, w, h);
                self.p.turned([0.0, -0.16, 0.15][i], r.mid(), || self.p.image(pic, at, 3.0 * u, 1.0));
            }
        } else {
            self.p.fill(rect(r.x + 3.0 * u, r.y + 6.0 * u, 19.0 * u, 14.0 * u), 4.0 * u, Rgba::hex(0x3b9ae8));
            self.p.fill(rect(r.x + 1.5 * u, r.y + 11.0 * u, 41.0 * u, 28.0 * u), 5.0 * u, Rgba::hex(0x62bbf7));
            self.p.symbol(0xE896, rect(r.x, r.y + 11.0 * u, r.w, 28.0 * u), 17.0 * u, Rgba::hex(0x2b7fcb));
        }
        let (n, bytes) = self.s.stack.coming;
        if n > 0 {
            let b = rect(r.x + 2.0 * u, r.bottom() - 13.0 * u, r.w - 4.0 * u, 11.0 * u);
            self.p.fill(b, 5.5 * u, self.t.accent);
            self.p.text(&crate::peek::amount(bytes), b, 8.0 * u, 700, Center, self.t.on_accent);
        } else if self.s.fresh > 0 {
            let b = rect(r.right() - 12.0 * u, r.y - 4.0 * u, 16.0 * u, 16.0 * u);
            self.p.fill(b, 8.0 * u, BAD);
            self.p.text(&self.s.fresh.min(9).to_string(), b, 10.0 * u, 700, Center, Rgba::hex(0xffffff));
        }
    }

    pub fn downloads(&mut self) {
        let s = self.s;
        if shelf_view(s) == Shelf::Fan {
            return self.fan();
        }
        let (w, h) = shelf_size(s);
        if !s.stack_dirs.is_empty() {
            self.round(sym::LEFT, rect(PAD - 4.0, 9.0, 28.0, 28.0), 12.0, Act::StackBack);
        }
        let (n, bytes) = s.stack.coming;
        let name = s.stack_dirs.last().map_or("Downloads", |d| d.rsplit('\\').next().unwrap_or(d));
        let coming = if n > 0 { format!("  {} coming…", crate::peek::amount(bytes)) } else { String::new() };
        self.p.text(&format!("{name}{coming}"), rect(PAD + 28.0, 10.0, w - 2.0 * PAD - 56.0, 26.0), 14.0, 600, Center, self.t.text);
        if s.stack.items.is_empty() {
            self.p.text(if s.stack_dirs.is_empty() { "Nothing here yet" } else { "Empty folder" }, rect(0.0, STACK_TOP, w, 50.0), 13.0, 400, Center, self.t.soft());
            return self.chip("Open in Files", rect(w / 2.0 - 60.0, STACK_TOP + 56.0, 120.0, 28.0), false, Act::Downloads);
        }
        let r = shelf_rows(s);
        let list = shelf_view(s) == Shelf::List;
        let see = rect(0.0, STACK_TOP, w, h - STACK_TOP - STACK_FOOT);
        let down = s.stack_at.pos;
        let first = (down / r.row).max(0.0) as usize * r.beside;
        let last = ((down + see.h) / r.row).ceil().max(0.0) as usize * r.beside;
        let mut cells = vec![];
        for i in first..last.min(s.stack.items.len() + 1) {
            let y = STACK_TOP + r.row * (i / r.beside) as f32 - down;
            let c = if list { rect(8.0, y, w - 16.0, r.row) } else { rect(PAD + STACK_CELL.0 * (i % r.beside) as f32, y, STACK_CELL.0, r.row) };
            // Only the part that is seen can be clicked.
            let (top, end) = (c.y.max(see.y), c.bottom().min(see.bottom()));
            if end - top < 2.0 {
                continue;
            }
            let hot = self.hit(rect(c.x, top, c.w, end - top), stack_act(s, i));
            cells.push((i, c, hot || s.stack_pick == Some(i)));
        }
        self.p.clipped(see, || {
            for (i, c, hot) in cells {
                // The last one leads to all of them.
                let f = s.stack.items.get(i);
                let name = f.map_or("Open in Files", |f| f.name());
                if list {
                    if hot {
                        self.p.fill(c.inset(1.0), 7.0, self.t.accent);
                    }
                    let ink = if hot { self.t.on_accent } else { self.t.text };
                    let at = rect(c.x + 10.0, c.y + 5.0, 24.0, 24.0);
                    match f {
                        Some(f) => self.shelf_picture(f, at, 2.0),
                        None => self.p.symbol(0xE72A, at, 13.0, ink),
                    }
                    self.p.text(&self.short(name, 13.0, 400, c.w - 74.0), rect(c.x + 44.0, c.y, c.w - 72.0, c.h), 13.0, 400, Left, ink);
                    if f.is_some_and(|f| f.folder) {
                        self.p.symbol(sym::RIGHT, rect(c.right() - 26.0, c.y, 18.0, c.h), 10.0, ink);
                    }
                    continue;
                }
                if hot {
                    self.p.fill(c.inset(2.0), 12.0, self.t.text.a(0.10));
                }
                let at = rect(c.x + 14.0, c.y + 8.0, c.w - 28.0, 80.0);
                match f {
                    Some(f) => self.shelf_picture(f, at, 4.0),
                    None => self.onward(rect(at.mid().0 - 30.0, at.mid().1 - 30.0, 60.0, 60.0), self.t.text.a(0.10)),
                }
                self.p.text(&self.short(name, 12.0, 400, c.w - 14.0), rect(c.x + 6.0, c.y + 92.0, c.w - 12.0, 20.0), 12.0, 400, Center, self.t.text);
            }
        });
        if r.all > r.seen {
            let long = (see.h * r.seen / r.all).max(26.0);
            let at = (down / (r.all - r.seen)).clamp(0.0, 1.0) * (see.h - long);
            self.p.fill(rect(w - 8.0, see.y + at, 4.0, long), 2.0, self.t.text.a(0.28));
        }
    }

    /// Too long a name loses its middle: the end often tells two files apart.
    fn short(&self, name: &str, size: f32, weight: i32, room: f32) -> String {
        let wide = self.p.width(name, size, weight);
        if wide <= room { name.into() } else { middle(name, room / wide) }
    }
    fn shelf_picture(&self, f: &crate::stack::Item, room: Rect, round: f32) {
        match &f.pic {
            Some(p) => {
                let k = (room.w / p.w as f32).min(room.h / p.h as f32);
                let (iw, ih) = (p.w as f32 * k, p.h as f32 * k);
                self.p.image(p, rect(room.mid().0 - iw / 2.0, room.mid().1 - ih / 2.0, iw, ih), round, 1.0);
            }
            None => self.p.symbol(if f.folder { 0xE8B7 } else { 0xE8A5 }, room, room.h * 0.47, self.t.soft()),
        }
    }

    /// The first one next to the dock, the others above it in a bow, each turned the way the bow
    /// goes, names beside them. They fly out of the icon, one behind the other.
    fn fan(&mut self) {
        let s = self.s;
        let (shown, out) = (fan_shown(s), s.stack_out.pos.max(0.0));
        let h = shelf_size(s).1;
        let left = s.stack.items.len() - shown;
        // There is no glass behind it, so it has to be readable on anything.
        let named = ((out - 0.45) * 2.2).clamp(0.0, 1.0);
        let solid = Rgba(self.t.tint.0, self.t.tint.1, self.t.tint.2, 0.9 * named);
        // The next ones lie on top of those that fly further.
        for i in (0..=shown).rev() {
            let (dx, up, turn) = bow(i as f32 * out);
            let mid = (FAN_AT + dx, h - STACK_STEP / 2.0 - up + (1.0 - out).max(0.0) * STACK_STEP);
            let icon = rect(mid.0 - 26.0, mid.1 - 26.0, 52.0, 52.0);
            let more = i == shown;
            let name = match s.stack.items.get(i) {
                Some(f) if !more => f.name().to_string(),
                _ if left > 0 => format!("{left} More in Files"),
                _ => "Open in Files".into(),
            };
            let name = self.short(&name, 12.5, 500, FAN_AT - 66.0);
            let wide = self.p.width(&name, 12.5, 500) + 24.0;
            let label = rect(icon.x - 8.0 - wide, mid.1 - 13.0, wide, 26.0);
            let act = stack_act(s, i);
            let hot = self.hot(&act) || s.stack_pick == Some(i);
            // What can be clicked is always straight, so the turned name is covered in pieces.
            self.hits.push((rect(icon.x - 4.0, icon.y - 5.0, icon.w + 8.0, STACK_STEP), act.clone()));
            let pieces = (wide / 36.0).ceil();
            for k in 0..pieces as usize {
                let x = label.x + wide * k as f32 / pieces;
                let y = mid.1 - (mid.0 - x - wide / pieces / 2.0) * turn.sin();
                self.hits.push((rect(x, y - 18.0, wide / pieces + 8.0, 36.0), act.clone()));
            }
            let (paper, ink) = if hot { (self.t.accent.a(named), self.t.on_accent) } else { (solid, self.t.text) };
            let p = self.p;
            p.turned(turn, mid, || {
                p.fill(label, 13.0, paper);
                p.text(&name, rect(label.x + 11.0, label.y, label.w - 20.0, label.h), 12.5, 500, Left, ink.a(named));
                match s.stack.items.get(i) {
                    Some(f) if !more => self.shelf_picture(f, icon, 4.0),
                    _ => self.onward(icon, solid),
                }
            });
        }
    }
    /// The way to the rest of them.
    fn onward(&self, r: Rect, paper: Rgba) {
        let c = r.inset(r.w * 0.1);
        self.p.fill(c, c.w / 2.0, paper);
        self.p.symbol(0xE72A, c, r.w * 0.34, self.t.text);
    }

    /// The windows of a program above its icon. Windows itself paints the living pictures.
    pub fn preview(&mut self) {
        for c in &self.s.preview {
            let all = rect(c.at.x - 6.0, c.at.y - 28.0, c.at.w + 12.0, c.at.h + 34.0);
            if self.hit(all, Act::Focus(c.hwnd)) {
                self.p.fill(all, 10.0, self.t.text.a(0.12));
            }
            self.p.text(&c.title, rect(c.at.x + 2.0, c.at.y - 26.0, c.at.w - 4.0, 24.0), 12.0, 500, Center, self.t.text);
            if !c.alive {
                self.p.fill(c.at, 7.0, self.t.card());
                self.icon(&c.key, rect(c.at.mid().0 - 22.0, c.at.mid().1 - 30.0, 44.0, 44.0));
                self.p.text("Minimised", rect(c.at.x, c.at.mid().1 + 18.0, c.at.w, 20.0), 11.5, 400, Center, self.t.soft());
            }
        }
    }

    pub fn dock(&mut self, w: f32, h: f32) {
        let s = self.s;
        let now = s.dock_row(true);
        let left = (w - now.width) / 2.0;
        let shelf = h - self.s.shelf();
        for b in s.dock_breaks() {
            let x = left + (now.at[b - 1].0 + now.at[b - 1].1 + now.at[b].0) / 2.0;
            self.p.fill(rect(x - 0.5, shelf + 11.0, 1.0, self.s.shelf() - 22.0), 0.0, self.t.text.a(0.22));
        }
        let mut label = None;
        for (i, (x, side)) in now.at.iter().enumerate() {
            let group = if i > 0 { s.groups.get(i - 1) } else { None };
            let top = h - dock::FOOT - side;
            let stack = i == s.groups.len() + 2;
            let hop = if stack { s.stack_hop.pos } else { group.map_or(0.0, |g| g.hop.pos) };
            let r = rect(left + x, top + hop.min(0.0), *side, *side);
            let act = match group {
                _ if i == 0 => Act::Start,
                Some(g) => Act::App(g.key.clone()),
                None if i == s.groups.len() + 1 => Act::Desktop,
                None if stack => Act::Stack,
                None => Act::Go(TRASH),
            };
            let going = group.is_some_and(|g| g.going);
            if !going && self.hit(rect(r.x - 4.0, top.min(shelf), side + 8.0, h - top.min(shelf)), act.clone()) && s.panel.is_none() {
                label = Some((r, match group {
                    _ if i == 0 => "Apps".to_string(),
                    Some(g) => s.name(&g.key),
                    None if i == s.groups.len() + 1 => "Show Desktop".into(),
                    None if stack => "Downloads".into(),
                    None => "Bin".into(),
                }));
            }
            match group {
                _ if i == 0 => self.launchpad(r),
                Some(g) => {
                    self.icon(&g.key, r);
                    if !g.wins.is_empty() {
                        let c = if g.calls { BAD } else { self.t.text.a(0.85) };
                        self.p.fill(rect(r.mid().0 - 2.0, h - 7.0, 4.0, 4.0), 2.0, c);
                    }
                }
                None if i == s.groups.len() + 1 => self.small_desktop(r),
                None if stack => self.stack_icon(r),
                None => match s.icons.get(TRASH) {
                    Some(Some(pic)) => self.p.image(pic, r.inset(side * 0.05), 0.0, 1.0),
                    _ => s.want(TRASH),
                },
            }
        }
        // The preview has the names already.
        if let Some((r, name)) = label.filter(|_| s.preview.is_empty()) {
            let tw = self.p.width(&name, 13.0, 500).min(200.0) + 1.0;
            let b = rect((r.mid().0 - tw / 2.0 - 11.0).clamp(1.0, w - tw - 23.0), r.y - 35.0, tw + 22.0, 26.0);
            self.p.fill(b, 8.0, Rgba(self.t.tint.0, self.t.tint.1, self.t.tint.2, 0.94));
            self.p.stroke(b, 8.0, self.t.text.a(0.16), 1.0);
            self.p.text(&name, rect(b.x + 11.0, b.y, tw, b.h), 13.0, 500, Center, self.t.text);
        }
    }
    /// A wallpaper with a menu bar and a dock.
    fn small_desktop(&self, r: Rect) {
        let u = r.w / 44.0;
        self.p.fill(r, r.w * 0.23, Rgba::hex(0xd9dce4));
        let s = rect(r.x + 6.0 * u, r.y + 9.0 * u, 32.0 * u, 26.0 * u);
        self.p.fill(s, 4.0 * u, Rgba::hex(0x2f7bf6));
        self.p.fill(rect(s.x + 3.5 * u, s.y + 3.5 * u, s.w - 7.0 * u, 2.5 * u), 1.2 * u, Rgba(1.0, 1.0, 1.0, 0.9));
        self.p.fill(rect(s.x + 8.0 * u, s.bottom() - 7.0 * u, s.w - 16.0 * u, 4.0 * u), 1.6 * u, Rgba(1.0, 1.0, 1.0, 0.9));
    }
    fn launchpad(&self, r: Rect) {
        self.p.fill(r, r.w * 0.23, Rgba::hex(0xd9dce4));
        let (dot, step) = (r.w * 0.19, r.w * 0.255);
        for (i, c) in [0xff5f57, 0xff9f0a, 0xffd60a, 0x32d74b, 0x40c8e0, 0x0a84ff, 0xbf5af2, 0xff375f, 0x8e8e93].into_iter().enumerate() {
            let (dx, dy) = ((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0);
            self.p.fill(rect(r.mid().0 + dx * step - dot / 2.0, r.mid().1 + dy * step - dot / 2.0, dot, dot), dot * 0.3, Rgba::hex(c));
        }
    }

    // ───── the menu bar ─────

    fn lit(&mut self, r: Rect, a: Act, open: bool) {
        if self.hit(r, a) || open {
            self.p.fill(rect(r.x, 3.0, r.w, BAR - 6.0), 5.0, self.t.text.a(if open { 0.20 } else { 0.11 }));
        }
    }

    pub fn bar(&mut self, w: f32) {
        let s = self.s;
        let ink = self.t.text;
        // From the left: the mark, the program in front, its window.
        let r = rect(8.0, 0.0, 34.0, BAR);
        self.lit(r, Act::System, s.panel == Some(Panel::System));
        for (dx, dy) in [(-6.5, -6.5), (0.5, -6.5), (-6.5, 0.5), (0.5, 0.5)] {
            self.p.fill(rect(r.mid().0 + dx, r.mid().1 + dy, 6.0, 6.0), 1.6, ink);
        }
        let front = s.wins.iter().find(|x| x.hwnd == s.front);
        let name = front.map_or("Desktop".into(), |f| s.name(&f.key));
        let tw = self.p.width(&name, 13.5, 700).min(260.0) + 1.0;
        let r = rect(46.0, 0.0, tw + 20.0, BAR);
        if let Some(f) = front {
            self.lit(r, Act::Front, matches!(&s.panel, Some(Panel::Menu(k)) if *k == f.key) && s.menu_from_bar);
        }
        self.p.text(&name, rect(r.x + 10.0, 0.0, tw, BAR), 13.5, 700, Left, ink);
        let mut from = r.right();
        for (i, m) in s.menus.iter().enumerate() {
            let tw = self.p.width(&m.name, 13.5, 400) + 1.0;
            let r = rect(from, 0.0, tw + 20.0, BAR);
            // Not into what is on the right.
            if r.right() > w * 0.6 {
                break;
            }
            self.lit(r, Act::BarMenu(i), matches!(&s.panel, Some(Panel::Bar(k, _)) if *k == i));
            self.p.text(&m.name, rect(r.x + 10.0, 0.0, tw, BAR), 13.5, 400, Left, ink);
            from = r.right();
        }

        // From the right: clock, search, state.
        let clock = format!("{}  {}", s.date, s.time);
        let tw = self.p.width(&clock, 13.5, 500) + 1.0;
        let mut x = w - 10.0 - tw - 18.0;
        self.lit(rect(x, 0.0, tw + 18.0, BAR), Act::Home, s.panel == Some(Panel::Home));
        self.p.text(&clock, rect(x + 9.0, 0.0, tw, BAR), 13.5, 500, Left, ink);

        let full = if s.battery.present { format!("{}%", s.battery.percent) } else { String::new() };
        let fw = if s.battery.present { self.p.width(&full, 12.5, 500) + 1.0 + 40.0 } else { 0.0 };
        let group = 10.0 + fw + 28.0 + 28.0 + 26.0 + 6.0;
        x -= group + 2.0;
        self.lit(rect(x, 0.0, group, BAR), Act::Quick, s.panel == Some(Panel::Quick));
        let mut at = x + 10.0;
        if s.battery.present {
            self.p.text(&full, rect(at, 0.0, fw - 40.0, BAR), 12.5, 500, Left, ink);
            self.battery(rect(at + fw - 34.0, 0.0, 28.0, BAR));
            at += fw + 2.0;
        }
        self.p.symbol(self.net_symbol(), rect(at, 0.0, 24.0, BAR), 14.5, ink);
        self.p.symbol(volume_symbol(s.volume, s.mute), rect(at + 28.0, 0.0, 24.0, BAR), 14.5, ink);
        // Two small switches.
        let sw = at + 59.0;
        for (y, knob) in [(8.5, 0.0), (16.0, 7.5)] {
            self.p.stroke(rect(sw, y, 14.0, 6.0), 3.0, ink, 1.2);
            self.p.fill(rect(sw + knob, y, 6.5, 6.0), 3.0, ink);
        }
        x -= 34.0;
        self.lit(rect(x, 0.0, 32.0, BAR), Act::Spotlight, false);
        self.p.symbol(sym::SEARCH, rect(x, 0.0, 32.0, BAR), 13.5, ink);

        if s.cfg.show_load {
            x -= 64.0;
            self.lit(rect(x, 0.0, 60.0, BAR), Act::Memory, s.panel == Some(Panel::Memory));
            for (i, (label, v)) in [("C", s.load.cpu), ("M", s.load.mem)].into_iter().enumerate() {
                let c = (x + 15.0 + 28.0 * i as f32, BAR / 2.0);
                self.p.arc(c, 9.0, 1.0, 2.0, ink.a(0.2));
                self.p.arc(c, 9.0, v, 2.0, if v > 0.9 { WARN } else { ink });
                self.p.text(label, rect(c.0 - 12.0, 0.0, 24.0, BAR), 9.0, 700, Center, ink);
            }
        }
        if s.cfg.show_network {
            x -= 64.0;
            self.lit(rect(x, 0.0, 60.0, BAR), Act::Network, s.panel == Some(Panel::Network));
            self.small_net(rect(x + 6.0, 7.0, 48.0, 16.0));
        }
        // What is in the island is not said twice.
        if let Some((left, part)) = s.timer_left().filter(|_| !s.cfg.island || s.media.as_ref().is_some_and(|m| m.playing)) {
            let text = query::clock(left);
            let tw = self.p.width(&text, 13.0, 600) + 1.0;
            x -= tw + 42.0;
            self.lit(rect(x, 0.0, tw + 38.0, BAR), Act::Home, false);
            self.p.arc((x + 17.0, BAR / 2.0), 7.0, 1.0, 2.2, ink.a(0.2));
            self.p.arc((x + 17.0, BAR / 2.0), 7.0, part, 2.2, WARN);
            self.p.text(&text, rect(x + 30.0, 0.0, tw, BAR), 13.0, 600, Left, ink);
        }
        if let Some(m) = s.media.as_ref().filter(|m| m.playing && !s.cfg.island) {
            let tw = self.p.width(&m.title, 13.0, 500).min(200.0) + 1.0;
            x -= tw + 44.0;
            self.lit(rect(x, 0.0, tw + 40.0, BAR), Act::Home, false);
            self.cover(rect(x + 8.0, 6.0, 18.0, 18.0), 4.0);
            self.p.text(&m.title, rect(x + 32.0, 0.0, tw, BAR), 13.0, 500, Left, ink);
        }
    }

    /// A short message, or the volume, below the menu bar.
    pub fn note(&mut self, w: f32) {
        let Some(t) = &self.s.toast else { return };
        self.p.symbol(t.symbol, rect(12.0, 0.0, 24.0, NOTE), 17.0, t.color.unwrap_or(self.t.text));
        if let Some(v) = t.value {
            let line = rect(46.0, NOTE / 2.0 - 3.0, w - 46.0 - 54.0, 6.0);
            self.p.fill(line, 3.0, self.t.text.a(0.18));
            self.p.fill(rect(line.x, line.y, line.w * v, 6.0), 3.0, Rgba::hex(0xffffff));
            self.p.text(&t.text, rect(w - 50.0, 0.0, 34.0, NOTE), 14.0, 600, Right, self.t.text);
        } else {
            self.p.text(&t.text, rect(44.0, 0.0, w - 60.0, NOTE), 14.0, 600, Left, self.t.text);
        }
    }
    /// The island in the middle of the menu bar.
    pub fn isle(&mut self, what: Isle, (w, h): (f32, f32)) {
        let s = self.s;
        let ink = self.t.text;
        let all = rect(0.0, 0.0, w, h);
        self.hit(all, Act::Isle);
        match what {
            Isle::Say => self.note(w),
            Isle::Music => {
                let Some(m) = &s.media else { return };
                self.cover(rect(4.0, 3.0, 18.0, 18.0), 5.0);
                self.p.text(&m.title, rect(29.0, 0.0, w - 68.0, h), 12.5, 600, Left, ink);
            }
            Isle::Timer => {
                let Some((left, part)) = s.timer_left() else { return };
                self.p.arc((14.0, h / 2.0), 6.5, 1.0, 2.2, ink.a(0.22));
                self.p.arc((14.0, h / 2.0), 6.5, part, 2.2, WARN);
                self.p.text(&query::clock(left), rect(28.0, 0.0, w - 38.0, h), 12.5, 600, Right, WARN);
            }
            Isle::Open => {
                let Some(m) = &s.media else { return };
                self.cover(rect(16.0, 16.0, 60.0, 60.0), 13.0);
                self.p.text(&m.title, rect(90.0, 22.0, w - 150.0, 22.0), 15.0, 600, Left, ink);
                self.p.text(&m.artist, rect(90.0, 44.0, w - 150.0, 20.0), 13.0, 400, Left, self.t.soft());
                let mut y = 84.0;
                if !m.length.is_zero() {
                    let at = m.position();
                    let line = rect(62.0, y + 6.0, w - 124.0, 5.0);
                    self.hits.push((rect(line.x, line.y - 8.0, line.w, 21.0), Act::Seek));
                    let v = s.dragged(&Act::Seek).unwrap_or(at.as_secs_f32() / m.length.as_secs_f32());
                    self.p.fill(line, 2.5, ink.a(0.2));
                    self.p.fill(rect(line.x, line.y, (line.w * v).max(5.0), 5.0), 2.5, ink);
                    self.p.text(&query::clock((v * m.length.as_secs_f32()) as u64), rect(8.0, y, 46.0, 17.0), 11.0, 500, Right, self.t.soft());
                    self.p.text(&query::clock(m.length.as_secs()), rect(line.right() + 8.0, y, 46.0, 17.0), 11.0, 500, Left, self.t.soft());
                    y += 22.0;
                }
                self.player_buttons(w / 2.0 - 59.0, y, m.playing, m.can);
            }
            Isle::Notice => {
                let Some(n) = s.notices.first() else { return };
                let r = rect(16.0, 16.0, 40.0, 40.0);
                if n.app.is_empty() || matches!(s.icons.get(&n.app), Some(None)) {
                    self.p.fill(r, 10.0, ink.a(0.14));
                    self.p.symbol(BELL, r, 18.0, ink);
                } else {
                    self.icon(&n.app, r);
                }
                self.p.text(&n.name, rect(70.0, 11.0, w - 120.0, 17.0), 11.5, 500, Left, self.t.soft());
                self.p.text(&n.title, rect(70.0, 28.0, w - 90.0, 20.0), 14.0, 600, Left, ink);
                for (i, l) in n.body.iter().enumerate() {
                    self.p.text(l, rect(70.0, 48.0 + 18.0 * i as f32, w - 90.0, 18.0), 13.0, 400, Left, ink.a(0.8));
                }
                if let Some(t) = &n.hint {
                    let mut y = notice_height(n) - 40.0;
                    if let Some((day, time)) = t.remind {
                        let mut when = crate::todo::day_name(day, s.today);
                        if let Some(t) = time {
                            when += &format!(", {}", crate::app::time_text(t));
                        }
                        let (what, wide) = if n.named { (t.name.as_str(), w - 90.0) } else { ("", 0.0) };
                        self.p.symbol(BELL, rect(68.0, y - 26.0, 18.0, 18.0), 12.0, WARN);
                        let line = if what.is_empty() { when } else { format!("{when}:  {what}") };
                        self.p.text(&line, rect(90.0, y - 27.0, wide.max(w - 110.0), 20.0), 13.0, 600, Left, ink);
                    }
                    let mut x = 70.0;
                    let all = [(t.remind.is_some(), "Remind me", 104.0, Act::IsleRemind), (t.reply, "Reply", 76.0, Act::IsleReply)];
                    for (_, name, wide, a) in all.into_iter().filter(|a| a.0) {
                        // The first is what the message is most likely about.
                        self.chip(name, rect(x, y, wide, 28.0), x == 70.0, a);
                        x += wide + 8.0;
                    }
                    y += 28.0;
                    debug_assert!(y < h);
                }
                self.round(0xE711, rect(w - 38.0, 10.0, 24.0, 24.0), 9.0, Act::IsleAway);
            }
        }
    }

    fn cover(&self, r: Rect, radius: f32) {
        match self.s.media.as_ref().and_then(|m| m.cover.as_ref()) {
            Some(i) => self.p.image(i, r, radius, 1.0),
            None => {
                self.p.fill(r, radius, self.t.accent.a(0.25));
                self.p.symbol(sym::MUSIC, r, r.h * 0.45, self.t.accent);
            }
        }
    }

    fn net_symbol(&self) -> u32 {
        let n = &self.s.net;
        match () {
            _ if n.name.is_empty() => sym::NO_NET,
            _ if n.wired => sym::WIRED,
            _ => sym::WIFI[(n.bars.clamp(1, 4) - 1) as usize],
        }
    }

    // ───── panels ─────

    fn card(&self, r: Rect) {
        self.p.fill(r, 16.0, self.t.card());
    }

    pub fn home(&mut self) {
        let s = self.s;
        // Music
        let m = rect(PAD, PAD, 336.0, 124.0);
        self.card(m);
        if let Some(media) = &s.media {
            self.cover(rect(m.x + 12.0, m.y + 12.0, 76.0, 76.0), 12.0);
            let (x, w) = (m.x + 100.0, m.w - 112.0);
            self.p.text(&media.title, rect(x, m.y + 12.0, w, 20.0), 14.5, 600, Left, self.t.text);
            self.p.text(&media.artist, rect(x, m.y + 32.0, w, 18.0), 12.5, 400, Left, self.t.soft());
            let y = m.y + 54.0;
            self.player_buttons(x - 6.0, y, media.playing, media.can);
            if !media.length.is_zero() {
                let at = media.position();
                let line = rect(m.x + 54.0, m.y + 104.0, m.w - 108.0, 5.0);
                self.hits.push((rect(line.x, line.y - 8.0, line.w, 21.0), Act::Seek));
                let v = s.dragged(&Act::Seek).unwrap_or(at.as_secs_f32() / media.length.as_secs_f32());
                self.p.fill(line, 2.5, self.t.text.a(0.14));
                self.p.fill(rect(line.x, line.y, (line.w * v).max(5.0), 5.0), 2.5, self.t.accent);
                let y = line.y - 6.0;
                self.p.text(&query::clock((v * media.length.as_secs_f32()) as u64), rect(m.x + 4.0, y, 44.0, 17.0), 11.0, 400, Right, self.t.soft());
                self.p.text(&query::clock(media.length.as_secs()), rect(line.right() + 6.0, y, 44.0, 17.0), 11.0, 400, Left, self.t.soft());
            }
        } else {
            // A window of the program that did not start it; best the one that shows it.
            let away = s.no_media.as_ref().map(|(what, id)| {
                let of = || s.wins.iter().filter(|w| w.key.eq_ignore_ascii_case(id));
                (what, of().find(|w| w.title.contains(what.as_str())).or_else(|| of().next()))
            });
            let up = if matches!(away, Some((_, Some(_)))) { 16.0 } else { 0.0 };
            self.p.symbol(sym::MUSIC, rect(m.x, m.y + 24.0 - up, m.w, 36.0), 24.0, self.t.soft());
            let line = away.as_ref().map_or("Nothing is playing".into(), |(what, _)| format!("{what} did not start"));
            self.p.text(&line, rect(m.x + 12.0, m.y + 64.0 - up, m.w - 24.0, 22.0), 13.0, 500, Center, self.t.soft());
            match away {
                Some((_, Some(w))) => {
                    let label = format!("Open {}", s.name(&w.key));
                    self.chip(&label, rect(m.x + (m.w - 160.0) / 2.0, m.y + 80.0, 160.0, 32.0), false, Act::Focus(w.hwnd));
                }
                Some(_) => self.p.text("Start it in the program itself.", rect(m.x, m.y + 85.0, m.w, 20.0), 12.0, 400, Center, self.t.text.a(0.45)),
                None => {}
            }
        }
        // Timer
        let c = rect(PAD, m.bottom() + 8.0, m.w, 88.0);
        self.card(c);
        let top = rect(c.x + 14.0, c.y + 8.0, c.w - 28.0, 26.0);
        self.p.text("Timer", top, 13.0, 600, Left, self.t.text);
        if let Some((left, part)) = s.timer_left() {
            self.p.text(&query::clock(left), rect(c.x + 14.0, c.y + 34.0, 150.0, 40.0), 26.0, 600, Left, self.t.text);
            let line = rect(c.x + 14.0, c.bottom() - 10.0, c.w - 28.0, 4.0);
            self.p.fill(line, 2.0, self.t.text.a(0.14));
            self.p.fill(rect(line.x, line.y, line.w * part, 4.0), 2.0, self.t.accent);
            self.chip("+5 min", rect(c.right() - 158.0, c.y + 38.0, 70.0, 32.0), false, Act::Timer(0));
            self.chip("Stop", rect(c.right() - 82.0, c.y + 38.0, 68.0, 32.0), false, Act::TimerStop);
        } else {
            self.p.text("minutes", top, 12.0, 400, Right, self.t.soft());
            for (i, min) in [5u64, 10, 25, 45, 60].into_iter().enumerate() {
                self.chip(&min.to_string(), rect(c.x + 14.0 + i as f32 * 62.5, c.y + 40.0, 58.0, 34.0), false, Act::Timer(min * 60));
            }
        }
        // Battery
        let b = rect(PAD, c.bottom() + 8.0, m.w, 84.0);
        self.card(b);
        self.battery_card(b);
        self.month(rect(m.right() + 16.0, PAD, 252.0, 312.0));
        let (n, _) = home_rows(s);
        let r = rect(PAD, b.bottom() + 8.0, 604.0, todo_height(n) - 8.0);
        self.todo(r, n);
        self.players(rect(PAD, r.bottom() + 8.0, 604.0, players_height(s) - 8.0));
    }

    /// The things of the chosen day, and a field to write another one.
    fn todo(&mut self, r: Rect, rows: usize) {
        let s = self.s;
        self.card(r);
        let all = s.todo.on(s.day, s.today);
        let top = rect(r.x + 14.0, r.y + 8.0, r.w - 28.0, 26.0);
        self.p.text(&format!("To do: {}", crate::todo::day_name(s.day, s.today)), top, 13.0, 600, Left, self.t.text);
        let open = all.iter().filter(|i| !i.done).count();
        let note = match (all.len(), open) {
            (0, _) => String::new(),
            (n, _) if n > rows => format!("{open} open, scroll for all {n}"),
            (_, 0) => "all done".into(),
            _ => format!("{open} open"),
        };
        self.p.text(&note, top, 12.0, 400, Right, self.t.soft());
        // The field
        let f = rect(r.x + 10.0, r.y + 38.0, r.w - 20.0, 32.0);
        let hot = self.hit(f, Act::Write);
        self.p.fill(f, 8.0, self.t.text.a(if hot { 0.10 } else { 0.07 }));
        let t = rect(f.x + 12.0, f.y, f.w - 56.0, f.h);
        let len = s.draft_width.min(t.w);
        if s.draft.is_empty() {
            self.p.text("Type something to do, with a time to be reminded: call mum 17:30", rect(t.x + 5.0, t.y, t.w, t.h), 13.0, 400, Left, self.t.text.a(0.38));
        } else {
            let fits = s.draft_width <= t.w;
            self.picked(rect(t.x, t.y + 6.0, len, t.h - 12.0));
            self.p.text(&s.draft, if fits { rect(t.x, t.y, t.w + 8.0, t.h) } else { t }, 13.5, 400, if fits { Left } else { Right }, self.t.text);
            self.p.symbol(sym::PLUS, rect(f.right() - 34.0, f.y, 32.0, f.h), 12.0, self.t.accent);
        }
        self.p.fill(rect(t.x + len + 1.0, f.y + 8.0, 1.6, f.h - 16.0), 0.8, self.t.accent);
        for (i, item) in all.iter().skip(s.todo_from).take(rows).enumerate() {
            let line = rect(r.x + 10.0, r.y + 76.0 + 32.0 * i as f32, r.w - 20.0, 32.0);
            let (done, gone) = (Act::Done(item.id), Act::Forget(item.id));
            let over = self.hot(&done) || self.hot(&gone);
            self.hit(line, done);
            if over {
                self.p.fill(line, 8.0, self.t.text.a(0.06));
            }
            self.check(rect(line.x + 8.0, line.y + 7.0, 18.0, 18.0), item.done);
            let late = !item.done && item.day < s.today;
            let mut when = item.time.map(crate::app::time_text).unwrap_or_default();
            if item.day != s.day {
                when = format!("{} {when}", crate::todo::day_name(item.day, s.today));
            }
            let ink = if item.done { self.t.text.a(0.4) } else { self.t.text };
            self.p.text(&item.text, rect(line.x + 38.0, line.y, line.w - 220.0, line.h), 13.5, 400, Left, ink);
            self.p.text(&when, rect(line.right() - 180.0, line.y, 142.0, line.h), 12.0, if late { 600 } else { 400 }, Right, if late { WARN } else { self.t.soft() });
            if over {
                let b = rect(line.right() - 32.0, line.y + 2.0, 28.0, 28.0);
                self.round(sym::CLOSE, b, 9.0, gone);
            }
        }
    }

    fn check(&self, r: Rect, on: bool) {
        if on {
            self.p.fill(r, r.h / 2.0, self.t.accent);
            self.p.symbol(sym::CHECK, r, r.h * 0.55, self.t.on_accent);
        } else {
            self.p.stroke(r, r.h / 2.0, self.t.text.a(0.45), 1.4);
        }
    }

    /// The widget: what is open, from today on.
    pub fn things(&mut self) {
        let (w, s) = (crate::widgets::WIDE, self.s);
        let all = s.todo.next();
        self.hits.push((rect(0.0, 0.0, w, crate::widgets::todo_height(all.len())), Act::Home));
        self.p.text("To do", rect(16.0, 10.0, 120.0, 20.0), 11.5, 600, Left, self.t.accent);
        if all.is_empty() {
            self.p.text("Nothing open. Click to add something.", rect(16.0, 34.0, w - 32.0, 26.0), 13.0, 400, Left, self.t.soft());
        } else {
            self.p.text(&all.len().to_string(), rect(16.0, 10.0, w - 32.0, 20.0), 11.5, 600, Right, self.t.soft());
        }
        for (i, item) in all.into_iter().take(crate::widgets::LINES).enumerate() {
            let y = 36.0 + 26.0 * i as f32;
            self.hits.push((rect(8.0, y, 32.0, 26.0), Act::Done(item.id)));
            self.check(rect(16.0, y + 5.0, 16.0, 16.0), false);
            let late = item.day < s.today;
            let when = match item.time {
                Some(t) if item.day == s.today => crate::app::time_text(t),
                _ => crate::todo::day_name(item.day, s.today),
            };
            self.p.text(&item.text, rect(42.0, y, w - 150.0, 26.0), 13.0, 500, Left, self.t.text);
            self.p.text(&when, rect(w - 116.0, y, 100.0, 26.0), 11.5, if late { 600 } else { 400 }, Right, if late { WARN } else { self.t.soft() });
        }
    }

    /// Everything that can play; one alone is in the big card already.
    fn players(&mut self, r: Rect) {
        let s = self.s;
        if players_height(s) == 0.0 {
            return;
        }
        self.card(r);
        let top = rect(r.x + 14.0, r.y + 8.0, r.w - 28.0, 26.0);
        self.p.text("Players", top, 13.0, 600, Left, self.t.text);
        if let Some((what, _)) = &s.no_media {
            self.p.text(&format!("{what} did not start"), top, 12.0, 400, Right, self.t.soft());
        }
        for (i, m) in s.players.iter().take(home_rows(s).1).enumerate() {
            let line = rect(r.x + 6.0, r.y + 36.0 + 44.0 * i as f32, r.w - 12.0, 44.0);
            let entry = s.entries.iter().find(|e| e.id.eq_ignore_ascii_case(&m.app));
            let mut of = s.wins.iter().filter(|w| w.key.eq_ignore_ascii_case(&m.app));
            let first = of.next();
            let win = first.filter(|w| w.title.contains(m.title.as_str())).or_else(|| of.find(|w| w.title.contains(m.title.as_str()))).or(first);
            if let Some(w) = win {
                if self.hit(line, Act::Focus(w.hwnd)) {
                    self.p.fill(line, 10.0, self.t.text.a(0.07));
                }
            }
            self.icon(entry.map_or(m.app.as_str(), |e| &e.id), rect(line.x + 8.0, line.y + 7.0, 30.0, 30.0));
            let (x, w) = (line.x + 50.0, line.w - 104.0);
            self.p.text(&m.title, rect(x, line.y + 3.0, w, 20.0), 13.5, if m.playing { 600 } else { 400 }, Left, self.t.text);
            let program = entry.map_or_else(|| m.app.trim_end_matches(".exe").to_string(), |e| e.name.clone());
            let more = if m.artist.is_empty() { program } else { format!("{program} · {}", m.artist) };
            self.p.text(&more, rect(x, line.y + 22.0, w, 17.0), 12.0, 400, Left, self.t.soft());
            let b = rect(line.right() - 42.0, line.y + 5.0, 34.0, 34.0);
            let code = if m.playing { sym::PAUSE } else { sym::PLAY };
            if m.can[1] {
                self.round(code, b, 15.0, Act::Play(m.nr));
            } else {
                self.p.symbol(code, b, 15.0, self.t.text.a(0.25));
            }
        }
    }

    fn battery_card(&mut self, r: Rect) {
        let b = self.s.battery;
        let (cx, cy) = (r.x + 42.0, r.mid().1);
        let c = if b.plugged { GOOD } else if b.percent <= 20 { WARN } else { self.t.accent };
        self.p.arc((cx, cy), 27.0, 1.0, 5.0, self.t.text.a(0.12));
        self.p.arc((cx, cy), 27.0, b.percent as f32 / 100.0, 5.0, c);
        self.p.text(&b.percent.to_string(), rect(cx - 27.0, cy - 14.0, 54.0, 28.0), 17.0, 600, Center, self.t.text);
        let (x, w) = (r.x + 84.0, r.w - 96.0);
        if !b.present {
            self.p.text("No battery", rect(x, r.y, w, r.h), 14.0, 600, Left, self.t.text);
            return;
        }
        let (head, more) = battery_words(&b, self.s.design);
        self.p.text(&head, rect(x, cy - 22.0, w, 22.0), 14.0, 600, Left, self.t.text);
        self.p.text(&more, rect(x, cy, w, 20.0), 12.5, 400, Left, self.t.soft());
    }

    fn month(&mut self, r: Rect) {
        let (y, m) = self.s.month;
        self.p.text(&format!("{} {y}", MONTHS[(m - 1) as usize]), rect(r.x + 8.0, r.y, 170.0, 34.0), 15.0, 600, Left, self.t.text);
        self.round(sym::LEFT, rect(r.right() - 66.0, r.y + 1.0, 32.0, 32.0), 12.0, Act::Month(-1));
        self.round(sym::RIGHT, rect(r.right() - 32.0, r.y + 1.0, 32.0, 32.0), 12.0, Act::Month(1));
        let cell = r.w / 7.0;
        for (i, d) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
            self.p.text(d, rect(r.x + cell * i as f32, r.y + 42.0, cell, 24.0), 11.5, 600, Center, self.t.soft());
        }
        let first = query::weekday(y, m, 1);
        for d in 1..=query::days_in_month(y, m) {
            let at = first + d - 1;
            let c = rect(r.x + cell * (at % 7) as f32, r.y + 72.0 + 40.0 * (at / 7) as f32, cell, 36.0);
            let today = self.s.today == (y, m, d);
            let (cx, cy) = c.mid();
            let round = rect(cx - 16.0, cy - 16.0, 32.0, 32.0);
            let hot = self.hit(c, Act::Day((y, m, d)));
            if today {
                self.p.fill(round, 16.0, self.t.accent);
            } else if hot {
                self.p.fill(round, 16.0, self.t.text.a(0.10));
            }
            if self.s.day == (y, m, d) {
                self.p.stroke(round.inset(if today { -2.5 } else { 0.0 }), 18.0, self.t.accent, 1.5);
            }
            if self.s.todo.open_on((y, m, d)) {
                self.p.fill(rect(cx - 2.0, cy + 9.0, 4.0, 4.0), 2.0, if today { self.t.on_accent } else { self.t.accent });
            }
            let ink = if today { self.t.on_accent } else if at % 7 > 4 { self.t.soft() } else { self.t.text };
            self.p.text(&d.to_string(), c, 13.0, if today { 700 } else { 400 }, Center, ink);
        }
    }

    fn tile(&mut self, code: u32, name: &str, note: &str, r: Rect, on: bool, a: Act) {
        let hot = self.hit(r, a);
        self.p.fill(r, 16.0, self.t.text.a(if hot { 0.13 } else { 0.075 }));
        let c = rect(r.x + 10.0, r.mid().1 - 16.0, 32.0, 32.0);
        let k = self.s.knob(name, on).clamp(0.0, 1.0);
        self.p.fill(c, 16.0, self.t.text.a(0.14));
        self.p.fill(rect(c.mid().0 - 16.0 * k, c.mid().1 - 16.0 * k, 32.0 * k, 32.0 * k), 16.0, self.t.accent.a(k));
        self.p.symbol(code, c, 15.0, if on { self.t.on_accent } else { self.t.text });
        let (x, w) = (r.x + 51.0, r.w - 58.0);
        self.p.text(name, rect(x, r.y + 9.0, w, 20.0), 13.0, 600, Left, self.t.text);
        self.p.text(note, rect(x, r.y + 27.0, w, 18.0), 11.5, 400, Left, self.t.soft());
    }

    pub fn quick(&mut self, w: f32) {
        let s = self.s;
        let half = (w - 2.0 * PAD - 8.0) / 2.0;
        let at = |i: usize| rect(PAD + (half + 8.0) * (i % 2) as f32, PAD + 62.0 * (i / 2) as f32, half, 54.0);
        let on_off = |v: Option<bool>| match v {
            None => "Not available",
            Some(true) => "On",
            Some(false) => "Off",
        };
        let wifi = if s.net.wifi == Some(true) && !s.net.wired && !s.net.name.is_empty() { s.net.name.as_str() } else { on_off(s.net.wifi) };
        self.tile(sym::WIFI[3], "Wi-Fi", wifi, at(0), s.net.wifi == Some(true), Act::Wifi);
        self.tile(sym::BLUETOOTH, "Bluetooth", on_off(s.net.bluetooth), at(1), s.net.bluetooth == Some(true), Act::Bluetooth);
        let (now, _, hi) = s.refresh.unwrap_or((0, 0, 0));
        self.tile(sym::SCREEN, &format!("{now} Hz"), if s.cfg.auto_refresh_rate { "Follows the charger" } else { "Refresh rate" }, at(2), now == hi && hi > 60, Act::Refresh);
        self.tile(sym::DARK, "Dark mode", on_off(Some(s.dark)), at(3), s.dark, Act::Dark);
        self.tile(sym::NIGHT, "Night light", "Open settings", at(4), false, Act::NightLight);
        self.tile(sym::TASKBAR, "Windows taskbar", if s.replaced && !s.peek { "Hidden" } else { "Shown" }, at(5), s.replaced && s.peek, Act::Taskbar);
        let mut y = PAD + 62.0 * 3.0 + 6.0;
        if let Some(b) = s.brightness {
            self.slider(sym::SUN, rect(PAD, y + 5.0, w - 2.0 * PAD, 30.0), b as f32 / 100.0, None, Act::Brightness);
        } else {
            self.p.text("This screen has no brightness control", rect(PAD, y, w - 2.0 * PAD, ROW), 12.5, 400, Center, self.t.soft());
        }
        y += ROW;
        self.slider(volume_symbol(s.volume, s.mute), rect(PAD, y + 5.0, w - 2.0 * PAD, 30.0), s.volume, Some(Act::Mute), Act::Volume);
        y += ROW + 8.0;
        let third = (w - 2.0 * PAD - 16.0) / 3.0;
        for (i, name) in ["Efficiency", "Balanced", "Performance"].into_iter().enumerate() {
            self.chip(name, rect(PAD + (third + 8.0) * i as f32, y, third, 36.0), s.mode == Some(i), Act::Power(i));
        }
        y += 48.0;
        self.battery(rect(PAD + 4.0, y, 28.0, 32.0));
        let (head, more) = battery_words(&s.battery, None);
        let line = if s.battery.present { format!("{}%  ·  {head}{}{more}", s.battery.percent, if more.is_empty() { "" } else { "  ·  " }) } else { "No battery".into() };
        self.p.text(&line, rect(PAD + 40.0, y, w - 2.0 * PAD - 120.0, 32.0), 12.5, 500, Left, self.t.soft());
        self.round(sym::GEAR, rect(w - PAD - 32.0, y, 32.0, 32.0), 15.0, Act::Settings);
    }

    pub fn start(&mut self, w: f32) {
        let s = self.s;
        self.p.symbol(sym::SEARCH, rect(14.0, 0.0, 36.0, FIELD), 20.0, self.t.soft());
        let text = rect(58.0, 0.0, w - 58.0 - 24.0, FIELD);
        let len = s.query_width.min(text.w);
        if s.query.is_empty() {
            self.p.text("Search files, apps, settings, 12*7", rect(text.x + 5.0, 0.0, text.w - 5.0, FIELD), QUERY, 400, Left, self.t.text.a(0.38));
        } else {
            // A long text shows its end, where the typing happens.
            let fits = s.query_width <= text.w;
            self.picked(rect(text.x, 14.0, len, FIELD - 28.0));
            self.p.text(&s.query, if fits { rect(text.x, 0.0, text.w + 8.0, FIELD) } else { text }, QUERY, 400, if fits { Left } else { Right }, self.t.text);
        }
        self.p.fill(rect(text.x + len + 1.0, 17.0, 2.0, FIELD - 34.0), 1.0, self.t.accent);
        self.p.fill(rect(0.0, FIELD - 1.0, w, 1.0), 0.0, self.t.text.a(0.10));
        if s.query.trim().is_empty() {
            let cell = (w - 2.0 * PAD) / COLUMNS as f32;
            for (i, f) in s.found.iter().enumerate().take(SHOWN) {
                let Found::App(a) = f else { continue };
                let Some(e) = s.entries.get(*a) else { continue };
                let c = rect(PAD + cell * (i % COLUMNS) as f32, FIELD + 6.0 + CELL * (i / COLUMNS) as f32, cell, CELL - 4.0);
                let hot = self.hit(c, Act::Pick(i));
                if hot || i == s.chosen {
                    self.p.fill(c.inset(3.0), 14.0, self.t.text.a(if hot { 0.11 } else { 0.07 }));
                }
                self.icon(&e.id, rect(c.mid().0 - 24.0, c.y + 12.0, 48.0, 48.0));
                self.p.text(&e.name, rect(c.x + 6.0, c.y + 67.0, c.w - 12.0, 24.0), 12.0, 400, Center, self.t.text);
            }
        }
        for (i, f) in s.found.iter().enumerate().take(if s.query.trim().is_empty() { 0 } else { ROWS }) {
            let r = rect(PAD - 8.0, FIELD + 6.0 + ROW * i as f32, w - 2.0 * PAD + 16.0, ROW);
            let hot = self.hit(r, Act::Pick(i));
            let on = i == s.chosen;
            if hot || on {
                self.p.fill(r.inset(1.0), 9.0, if on { self.t.accent } else { self.t.text.a(0.07) });
            }
            let (ink, soft) = if on { (self.t.on_accent, self.t.on_accent.a(0.8)) } else { (self.t.text, self.t.soft()) };
            let ic = rect(r.x + 9.0, r.y + 7.0, 26.0, 26.0);
            let line = |code: Option<u32>, text: &str, note: &str| {
                if let Some(c) = code {
                    self.p.symbol(c, ic, 18.0, if on { ink } else { self.t.accent });
                }
                self.p.text(text, rect(r.x + 48.0, r.y, r.w - 190.0, r.h), 14.0, 500, Left, ink);
                self.p.text(note, rect(r.right() - 142.0, r.y, 130.0, r.h), 12.0, 400, Right, soft);
            };
            match f {
                Found::App(a) => {
                    let Some(e) = s.entries.get(*a) else { continue };
                    line(None, &e.name, if i == s.chosen { "Enter" } else { "" });
                    self.icon(&e.id, ic);
                }
                Found::Sum(v) => line(Some(sym::CALC), &format!("= {v}"), "Enter copies it"),
                Found::Timer(t) => line(Some(sym::TIMER), &format!("Start a timer of {}", query::clock(*t)), ""),
                Found::Remind(name, day, time) => {
                    let when = crate::todo::day_name(*day, s.today) + &time.map_or(String::new(), |t| format!(", {}", crate::app::time_text(t)));
                    line(Some(BELL), &format!("Remind me: {name}"), &when)
                }
                Found::Page(name, _) => line(Some(sym::GEAR), name, "Windows settings"),
                Found::Own(name, _) => line(Some(sym::GEAR), name, "Glide"),
                Found::File(f) => {
                    self.p.symbol(if f.folder { 0xE8B7 } else { 0xE8A5 }, ic, 18.0, if on { ink } else { self.t.accent });
                    let half = (r.w - 60.0) * 0.6;
                    self.p.text(f.name(), rect(r.x + 48.0, r.y, half, r.h), 14.0, 500, Left, ink);
                    self.p.text(&f.place(), rect(r.x + 56.0 + half, r.y, r.w - half - 68.0, r.h), 12.0, 400, Right, soft);
                }
                Found::Ask(Who::Small) => line(Some(BUBBLE), &format!("Ask the small AI: {}", s.query.trim()), "on this computer"),
                Found::Ask(Who::Claude) => line(Some(BUBBLE), &format!("Ask Claude: {}", s.query.trim()), "online"),
                Found::Web => line(Some(sym::WEB), &format!("Search the web for “{}”", s.query.trim()), ""),
            }
        }
    }

    /// Behind a text that is selected.
    fn picked(&self, r: Rect) {
        if self.s.picked {
            self.p.fill(r.inset(-2.0), 4.0, self.t.accent.a(0.45));
        }
    }

    /// Talking with an AI.
    pub fn chat(&mut self) {
        let (s, c, (w, h)) = (self.s, &self.s.chat, CHAT);
        self.chip("Small AI", rect(PAD, PAD, 92.0, 30.0), c.who == Who::Small, Act::ChatTo(Who::Small));
        self.chip("Claude, online", rect(PAD + 100.0, PAD, 124.0, 30.0), c.who == Who::Claude, Act::ChatTo(Who::Claude));
        self.chip(if s.cfg.speak { "Mute voice" } else { "Voice muted" }, rect(w - PAD - 164.0, PAD, 100.0, 30.0), !s.cfg.speak, Act::Set(Opt::Speak));
        self.chip("New", rect(w - PAD - 56.0, PAD, 56.0, 30.0), false, Act::ChatNew);
        let room = rect(PAD, PAD + 42.0, w - 2.0 * PAD, h - 2.0 * PAD - 42.0 - 50.0);
        if c.all.is_empty() {
            let (a, b) = match c.who {
                Who::Small => ("Everything stays on this computer.", "Quick and small: good for a sentence or an idea, often wrong about facts."),
                Who::Claude => ("What you type here is sent to Anthropic, with your Claude Code account.", "It can look things up on the web. It sees no files and no messages."),
            };
            let y = room.mid().1;
            self.p.symbol(BUBBLE, rect(room.x, y - 70.0, room.w, 40.0), 30.0, self.t.text.a(0.35));
            self.p.text(a, rect(room.x, y - 18.0, room.w, 22.0), 14.0, 600, Center, self.t.text);
            self.p.text(b, rect(room.x, y + 6.0, room.w, 20.0), 13.0, 400, Center, self.t.soft());
        }
        // From the end upwards.
        let mut y = room.bottom() + SAY * c.up as f32;
        if c.busy && c.all.last().is_none_or(|l| l.me) {
            y -= SAY + 14.0;
            self.p.clipped(room, || self.p.text("Thinking…", rect(room.x + 12.0, y + 7.0, 200.0, SAY), 14.0, 400, Left, self.t.soft()));
            y -= 10.0;
        }
        for (i, l) in c.all.iter().enumerate().rev() {
            let high = SAY * l.lines.len().max(1) as f32 + 14.0;
            y -= high;
            if y < room.bottom() && y + high > room.y {
                let wide = l.lines.iter().map(|t| self.p.width(t, 14.0, 400)).fold(20.0, f32::max) + 26.0;
                let r = rect(if l.me { room.right() - wide } else { room.x }, y, wide, high);
                let top = r.y.max(room.y);
                let seen = rect(r.x, top, r.w, r.bottom().min(room.bottom()) - top);
                let hot = !l.me && !l.failed && self.hit(seen, Act::ChatCopy(i));
                let (bg, ink) = if l.me { (self.t.accent, self.t.on_accent) } else { (self.t.text.a(if hot { 0.13 } else { 0.08 }), if l.failed { WARN } else { self.t.text }) };
                self.p.clipped(room, || {
                    self.p.fill(r, 13.0, bg);
                    for (k, t) in l.lines.iter().enumerate() {
                        let ly = r.y + 7.0 + SAY * k as f32;
                        if ly > room.y - SAY && ly < room.bottom() {
                            self.p.text(t, rect(r.x + 13.0, ly, r.w, SAY), 14.0, 400, Left, ink);
                        }
                    }
                });
            }
            y -= 10.0;
        }
        let f = rect(PAD, h - PAD - 40.0, w - 2.0 * PAD, 40.0);
        self.p.fill(f, 12.0, self.t.text.a(0.08));
        let t = rect(f.x + 14.0, f.y, f.w - 100.0, f.h);
        let note = match s.ear {
            _ if s.armed == Some(Act::Mic) => "Click it again: this gets 199 MB once, then it works offline".into(),
            Now::Getting(p) => format!("Getting what is needed to understand speech: {p}%"),
            Now::Listening(_) => "Listening… it is sent when you stop speaking".into(),
            Now::Writing => "Writing down what you said…".into(),
            Now::Idle => s.ear_note.clone(),
        };
        let len = if note.is_empty() { s.chat_width.min(t.w) } else { 0.0 };
        if !note.is_empty() {
            self.p.text(&note, rect(t.x + 5.0, t.y, t.w, t.h), 14.0, 400, Left, self.t.soft());
        } else if c.draft.is_empty() {
            self.p.text("Ask something", rect(t.x + 5.0, t.y, t.w, t.h), 14.0, 400, Left, self.t.text.a(0.38));
        } else {
            let fits = s.chat_width <= t.w;
            self.picked(rect(t.x, t.y + 9.0, len, t.h - 18.0));
            self.p.text(&c.draft, if fits { rect(t.x, t.y, t.w + 8.0, t.h) } else { t }, 14.0, 400, if fits { Left } else { Right }, self.t.text);
        }
        self.p.fill(rect(t.x + len + 1.0, f.y + 11.0, 1.6, f.h - 22.0), 0.8, self.t.accent);
        let m = rect(f.right() - 70.0, f.y + 6.0, 28.0, 28.0);
        if let Now::Listening(loud) = s.ear {
            let r = m.inset(-4.0 * loud);
            self.p.fill(r, r.h / 2.0, WARN.a(0.35));
            self.p.fill(m, 14.0, WARN);
            self.hit(m, Act::Mic);
            self.p.symbol(MIC, m, 13.0, Rgba::hex(0xffffff));
        } else {
            self.round(MIC, m, 13.0, Act::Mic);
        }
        // Send, or stop.
        self.round(if c.busy { 0xE71A } else { 0xE724 }, rect(f.right() - 36.0, f.y + 6.0, 28.0, 28.0), 12.0, Act::ChatSend);
    }

    /// One line of a menu, lit up in the accent colour like on a Mac.
    fn line(&mut self, y: f32, w: f32, name: &str, a: Act) {
        let r = rect(6.0, y, w - 12.0, LINE);
        let hot = self.hit(r, a);
        if hot {
            self.p.fill(r, 6.0, self.t.accent);
        }
        self.p.text(name, rect(r.x + 12.0, y, r.w - 20.0, LINE), 13.5, 400, Left, if hot { self.t.on_accent } else { self.t.text });
    }
    fn rule(&self, y: f32, w: f32) {
        self.p.fill(rect(18.0, y + 4.0, w - 36.0, 1.0), 0.0, self.t.text.a(0.12));
    }

    pub fn bar_menu(&mut self, w: f32) {
        let s = self.s;
        let sure = s.bar_lines().iter().any(|l| l.as_ref().is_some_and(|l| l.checked));
        let left = if sure { 28.0 } else { 18.0 };
        let mut y = 6.0;
        for (i, l) in s.bar_lines().iter().enumerate() {
            let Some(l) = l else {
                self.rule(y, w);
                y += 9.0;
                continue;
            };
            let r = rect(6.0, y, w - 12.0, LINE);
            let can = l.run.is_some() || !l.sub.is_empty();
            let hot = can && self.hit(r, Act::BarLine(i));
            if hot {
                self.p.fill(r, 6.0, self.t.accent);
            }
            let ink = if hot { self.t.on_accent } else { self.t.text.a(if can { 1.0 } else { 0.35 }) };
            if l.checked {
                self.p.symbol(0xE73E, rect(8.0, y, 18.0, LINE), 10.0, ink);
            }
            self.p.text(&l.name, rect(left, y, w - left - 18.0, LINE), 13.5, 400, Left, ink);
            if l.sub.is_empty() {
                self.p.text(&l.keys, rect(left, y, w - left - 18.0, LINE), 12.5, 400, Right, if hot { ink } else { self.t.text.a(0.45) });
            } else {
                self.p.symbol(sym::RIGHT, rect(w - 30.0, y, 16.0, LINE), 9.0, ink);
            }
            y += LINE;
        }
    }

    pub fn system(&mut self, w: f32) {
        let mut y = 6.0;
        for item in SYSTEM {
            let Some((name, a)) = item else {
                self.rule(y, w);
                y += 9.0;
                continue;
            };
            let sure = self.s.armed.as_ref() == Some(a);
            if sure {
                self.p.fill(rect(6.0, y, w - 12.0, LINE), 6.0, BAD);
            }
            let again = match a {
                Act::Restart => "Click again to restart",
                Act::ShutDown => "Click again to shut down",
                _ => "Click again to quit Glide",
            };
            if sure {
                self.hits.push((rect(6.0, y, w - 12.0, LINE), a.clone()));
                self.p.text(again, rect(18.0, y, w - 32.0, LINE), 13.5, 600, Left, Rgba::hex(0xffffff));
            } else {
                self.line(y, w, name, a.clone());
            }
            y += LINE;
        }
    }

    // ───── memory ─────

    pub fn memory(&mut self) {
        let s = self.s;
        let m = &s.memory;
        let gb = |b: u64| b as f32 / (1u64 << 30) as f32;
        let high = 62.0 + LINE * crate::memory::SHOWN as f32 + 10.0;
        // Above everything, over the whole width: the answer.
        let r = rect(PAD, 12.0, 2.0 * COLUMN + PAD, WHY - 8.0);
        self.p.fill(r, 12.0, self.t.card());
        let (color, lines) = match &m.why {
            None => (self.t.soft(), vec!["Looking for a moment…".to_string()]),
            Some(w) if w.is_empty() => (GOOD, vec!["Nothing slows this computer down right now.".to_string()]),
            Some(w) => (WARN, w.clone()),
        };
        let first = r.y + (r.h - 20.0 * lines.len() as f32) / 2.0;
        for (i, l) in lines.iter().enumerate() {
            let y = first + 20.0 * i as f32;
            self.p.fill(rect(r.x + 14.0, y + 6.0, 8.0, 8.0), 4.0, color);
            self.p.text(l, rect(r.x + 32.0, y, r.w - 46.0, 20.0), 13.0, 500, Left, self.t.text);
        }
        let g = self.group(PAD, 12.0 + WHY, high, "Memory");
        let part = m.used as f32 / m.total.max(1) as f32;
        self.p.text(&format!("{:.1} of {:.0} GB in use", gb(m.used), gb(m.total)), rect(g.x + 14.0, g.y + 8.0, 200.0, 22.0), 14.0, 600, Left, self.t.text);
        self.p.text(if part < 0.8 { "Plenty free" } else { "Nearly full" }, rect(g.right() - 114.0, g.y + 8.0, 100.0, 22.0), 12.5, 500, Right, if part < 0.8 { GOOD } else { WARN });
        let r = rect(g.x + 14.0, g.y + 36.0, g.w - 28.0, 8.0);
        self.p.fill(r, 4.0, self.t.text.a(0.14));
        self.p.fill(rect(r.x, r.y, r.w * part, r.h), 4.0, if part < 0.8 { self.t.accent } else { WARN });
        let mut y = g.y + 58.0;
        for u in &m.users {
            let row = rect(g.x + 14.0, y, g.w - 28.0, LINE);
            // Only what has windows can be asked to end, and may ask back.
            let key = s.owners.iter().find(|o| o.0 == u.exe).map(|o| o.1.clone());
            let act = if u.exe == crate::memory::LINUX { Some(("Stop", Act::StopLinux)) } else { key.map(|k| ("Quit", Act::CloseAll(k))) };
            let mut right = row.right();
            if let Some((word, a)) = act {
                let sure = s.armed.as_ref() == Some(&a);
                let b = rect(right - 46.0, y + 3.0, 46.0, LINE - 6.0);
                let hot = self.hit(b, a);
                self.p.fill(b, 7.0, if sure { BAD } else { self.t.text.a(if hot { 0.18 } else { 0.09 }) });
                self.p.text(if sure { "Sure?" } else { word }, b, 12.0, 500, Center, if sure { Rgba::hex(0xffffff) } else { self.t.text });
                right = b.x - 10.0;
            } else {
                right -= 56.0;
            }
            let size = if u.bytes >= 1 << 30 { format!("{:.1} GB", gb(u.bytes)) } else { format!("{} MB", u.bytes >> 20) };
            self.p.text(&size, rect(right - 70.0, y, 70.0, LINE), 12.5, 500, Right, self.t.soft());
            let busy = u.cpu >= 0.01;
            if busy {
                self.p.text(&format!("{:.0} %", u.cpu * 100.0), rect(right - 108.0, y, 38.0, LINE), 12.0, 500, Right, if u.cpu >= 0.2 { WARN } else { self.t.text.a(0.5) });
            }
            self.p.text(&u.name, rect(row.x, y, right - if busy { 110.0 } else { 74.0 } - row.x, LINE), 13.0, 400, Left, self.t.text);
            y += LINE;
        }
        let g = self.group(2.0 * PAD + COLUMN, 12.0 + WHY, high, "Starts with Windows");
        let mut y = g.y + 6.0;
        for (i, x) in m.starters.iter().enumerate().take(((high - 40.0) / OPTION) as usize) {
            self.toggle(y, g, &x.name, x.on, Act::Starter(i));
            y += OPTION;
        }
        self.p.text("Off: it waits until you open it.", rect(g.x + 14.0, g.bottom() - 28.0, g.w - 28.0, 20.0), 12.0, 400, Left, self.t.text.a(0.5));
        // Below: what can be had without ending anything, and what nobody misses.
        let (top, high) = (g.bottom() + 10.0, 8.0 + LINE * IDLE as f32);
        let g = self.group(PAD, top, high, "Idle programs");
        self.toggle(g.y + 4.0, g, "Let them sleep", s.cfg.nap, Act::Set(Opt::Nap));
        let (n, less) = crate::nap::state();
        let size = if less >= 1 << 30 { format!("{:.1} GB", gb(less)) } else { format!("{} MB", less >> 20) };
        let first = match (s.cfg.nap, n) {
            (false, _) => "They keep all their memory.".to_string(),
            (_, 0) => "None asleep at the moment.".to_string(),
            _ => format!("{n} asleep, using {size} less."),
        };
        let r = rect(g.x + 14.0, g.y + 4.0 + OPTION, g.w - 28.0, 20.0);
        self.p.text(&first, r, 13.0, 500, Left, if n > 0 && s.cfg.nap { GOOD } else { self.t.soft() });
        for (i, l) in ["After 5 minutes without work.", "They wake when you use them."].into_iter().enumerate() {
            self.p.text(l, rect(r.x, r.y + 23.0 + 17.0 * i as f32, r.w, 18.0), 12.0, 400, Left, self.t.text.a(0.5));
        }
        let g = self.group(2.0 * PAD + COLUMN, top, high, "Windows not used for a while");
        let mut y = g.y + 4.0;
        for (h, title, minutes) in &s.idle {
            let a = Act::CloseIdle(*h);
            let sure = s.armed.as_ref() == Some(&a);
            let b = rect(g.right() - 14.0 - 46.0, y + 3.0, 46.0, LINE - 6.0);
            let hot = self.hit(b, a);
            self.p.fill(b, 7.0, if sure { BAD } else { self.t.text.a(if hot { 0.18 } else { 0.09 }) });
            self.p.text(if sure { "Sure?" } else { "Close" }, b, 12.0, 500, Center, if sure { Rgba::hex(0xffffff) } else { self.t.text });
            let ago = if *minutes < 120 { format!("{minutes} min") } else { format!("{} h", minutes / 60) };
            self.p.text(&ago, rect(b.x - 68.0, y, 60.0, LINE), 12.5, 500, Right, self.t.soft());
            self.p.text(title, rect(g.x + 14.0, y, b.x - 72.0 - g.x - 14.0, LINE), 13.0, 400, Left, self.t.text);
            y += LINE;
        }
        if s.idle.is_empty() {
            self.p.text("None for half an hour.", rect(g.x + 14.0, y, g.w - 28.0, LINE), 13.0, 400, Left, self.t.soft());
        }
    }

    // ───── what Windows shows by itself ─────

    pub fn calm(&mut self) {
        let s = self.s;
        let g = self.group(PAD, 12.0, 8.0 + OPTION * crate::calm::KINDS.len() as f32, "Windows may show");
        for (i, k) in crate::calm::KINDS.iter().enumerate() {
            self.toggle(g.y + 4.0 + OPTION * i as f32, g, k.0, s.calm.get(i).copied().unwrap_or(true), Act::Kind(i));
        }
        let x = 2.0 * PAD + COLUMN;
        let g = self.group(x, 12.0, 150.0, "All at once");
        let n = s.calm.iter().filter(|on| **on).count();
        let (words, color) = if n == 0 { ("All quiet".to_string(), GOOD) } else { (format!("{n} of {} are on", s.calm.len()), self.t.text) };
        let r = rect(g.x + 14.0, g.y + 10.0, g.w - 28.0, 22.0);
        self.p.text(&words, r, 14.0, 600, Left, color);
        if n > 0 {
            self.chip("Turn all off", rect(r.x, r.y + 30.0, r.w, 28.0), false, Act::CalmAll);
        }
        if s.calmed {
            self.chip("Put back what was before", rect(r.x, r.y + 64.0, r.w, 28.0), false, Act::CalmBack);
        }
        self.p.text("Some of it shows after you sign in again.", rect(r.x, g.bottom() - 28.0, r.w, 20.0), 12.0, 400, Left, self.t.text.a(0.5));
        let g = self.group(x, g.bottom() + 10.0, 8.0 + OPTION * crate::calm::KINDS.len() as f32 - 150.0 - 34.0, "In the settings of Windows");
        let all = [("When updates may not restart…", "ms-settings:windowsupdate-activehours"), ("Remove apps, also Copilot…", "ms-settings:appsfeatures"), ("What may send messages…", "ms-settings:notifications")];
        for (i, (name, page)) in all.into_iter().enumerate() {
            self.chip(name, rect(g.x + 14.0, g.y + 12.0 + 38.0 * i as f32, g.w - 28.0, 30.0), false, Act::Go(page));
        }
    }

    // ───── settings ─────

    fn toggle(&mut self, y: f32, c: Rect, name: &str, on: bool, a: Act) {
        let r = rect(c.x, y, c.w, OPTION);
        let hot = self.hit(r, a);
        self.p.text(name, rect(r.x + 14.0, y, r.w - 70.0, OPTION), 13.0, 400, Left, self.t.text);
        let s = rect(r.right() - 50.0, y + OPTION / 2.0 - 10.0, 36.0, 20.0);
        let k = self.s.knob(name, on);
        self.p.fill(s, 10.0, self.t.text.a(if hot { 0.26 } else { 0.18 }));
        self.p.fill(s, 10.0, self.t.accent.a(k.clamp(0.0, 1.0)));
        // It gets longer while it slides, like a drop.
        let long = 16.0 + 7.0 * (1.0 - (2.0 * k - 1.0).abs()).clamp(0.0, 1.0);
        self.p.fill(rect(s.x + 2.0 + (s.w - 4.0 - long) * k.clamp(-0.05, 1.05), s.y + 2.0, long, 16.0), 8.0, Rgba::hex(0xffffff));
    }
    /// A titled group; gives back where its first line starts.
    fn group(&mut self, x: f32, y: f32, h: f32, name: &str) -> Rect {
        self.p.text(name, rect(x + 4.0, y, COLUMN, 22.0), 12.0, 600, Left, self.t.soft());
        let r = rect(x, y + 24.0, COLUMN, h);
        self.p.fill(r, 12.0, self.t.card());
        r
    }

    pub fn settings(&mut self) {
        let s = self.s;
        let c = &s.cfg;
        let set = Act::Set;
        let top = 12.0;
        // Left: what is on the screen all the time.
        let g = self.group(PAD, top, OPTION * 7.0 + 8.0, "Dock, menu bar, windows");
        let y = g.y + 4.0;
        self.p.text("Size", rect(g.x + 14.0, y, 80.0, OPTION), 13.0, 400, Left, self.t.text);
        for (i, name) in ["Small", "Medium", "Large"].into_iter().enumerate() {
            let r = rect(g.right() - 12.0 - 66.0 * (3 - i) as f32 + 4.0, y + 4.0, 62.0, OPTION - 8.0);
            self.chip(name, r, c.dock_size == SIZES[i], set(Opt::Size(i as u8)));
        }
        self.toggle(y + OPTION, g, "Magnify under the pointer", c.magnify, set(Opt::Magnify));
        self.toggle(y + OPTION * 2.0, g, "Hide the dock automatically", c.autohide, set(Opt::AutoHide));
        self.toggle(y + OPTION * 3.0, g, "Processor and memory in the menu bar", c.show_load, set(Opt::Load));
        self.toggle(y + OPTION * 4.0, g, "Maximised apps fill the screen", c.fullscreen, set(Opt::FullScreen));
        self.toggle(y + OPTION * 5.0, g, "Round top corners of the screen", c.corners, set(Opt::Corners));
        self.toggle(y + OPTION * 6.0, g, "Coloured window buttons on the left", c.lights, set(Opt::Lights));
        let g = self.group(PAD, g.bottom() + 10.0, OPTION * 9.0 + 8.0, "On the desktop");
        let y = g.y + 4.0;
        let all = [("Clock", c.widget_clock, Opt::Clock), ("Calendar", c.widget_calendar, Opt::Calendar), ("Battery, processor, memory, disk", c.widget_system, Opt::System), ("Music, while there is some", c.widget_music, Opt::Music), ("AI tokens", c.widget_ai, Opt::Ai), ("To do", c.widget_todo, Opt::Todo), ("Weather", c.widget_weather, Opt::Weather), ("On the left side", c.widgets_left, Opt::Side)];
        for (i, (name, on, o)) in all.iter().copied().enumerate() {
            self.toggle(y + OPTION * i as f32, g, name, on, set(o));
        }
        let y = y + OPTION * all.len() as f32;
        self.p.text("Live wallpaper", rect(g.x + 14.0, y, 150.0, OPTION), 13.0, 400, Left, self.t.text);
        self.chip(crate::live::NAMES[(c.live as usize).min(crate::live::NAMES.len() - 1)], rect(g.right() - 104.0, y + 4.0, 90.0, OPTION - 8.0), false, Act::Weather);
        let g = self.group(PAD, g.bottom() + 10.0, 4.0 * 44.0 + 14.0, "Themes");
        for (i, (name, glass, accent_of)) in THEMES.into_iter().enumerate() {
            let (w, h) = ((g.w - 28.0 - 8.0) / 2.0, 38.0);
            let r = rect(g.x + 14.0 + (w + 8.0) * (i % 2) as f32, g.y + 10.0 + (h + 6.0) * (i / 2) as f32, w, h);
            let hot = self.hit(r, set(Opt::Theme(i)));
            let (d, l, _) = style(glass, c.tone);
            self.p.fill(r, 9.0, Rgba::hex(if s.dark { d } else { l }));
            let on = (c.glass, c.accent) == (glass, accent_of);
            self.p.stroke(r, 9.0, if on { self.t.text.a(0.85) } else { self.t.text.a(if hot { 0.4 } else { 0.15 }) }, if on { 1.8 } else { 1.0 });
            self.p.fill(rect(r.x + 12.0, r.mid().1 - 7.0, 14.0, 14.0), 7.0, Rgba::hex(accent(accent_of, c.tone)));
            self.p.text(name, rect(r.x + 35.0, r.y, r.w - 40.0, r.h), 13.0, 600, Left, self.t.text);
        }
        // Right: colours, terminal, the rest.
        let x = 2.0 * PAD + COLUMN;
        let g = self.group(x, top, OPTION * 3.0 + 8.0, "Look");
        for (i, a) in ACCENTS.into_iter().take(OFFERED).enumerate() {
            let r = rect(g.x + 14.0 + 34.0 * i as f32, g.y + 11.0, 20.0, 20.0);
            let hot = self.hit(r.inset(-6.0), set(Opt::Accent(i)));
            self.p.fill(r, 10.0, Rgba::hex(a));
            if c.accent == i {
                self.p.stroke(r.inset(-3.0), 13.0, self.t.text.a(0.85), 1.6);
            } else if hot {
                self.p.stroke(r.inset(-3.0), 13.0, self.t.text.a(0.35), 1.2);
            }
        }
        // The glass: squares, so nobody takes them for the colours above.
        for (i, (d, l, _)) in STYLES.into_iter().take(OFFERED).enumerate() {
            let r = rect(g.x + 14.0 + 34.0 * i as f32, g.y + 11.0 + OPTION, 20.0, 20.0);
            let hot = self.hit(r.inset(-6.0), set(Opt::Glass(i)));
            self.p.fill(r, 6.0, Rgba::hex(if s.dark { d } else { l }).a(if i == 1 { 0.15 } else { 1.0 }));
            self.p.stroke(r, 6.0, self.t.text.a(0.3), 1.0);
            if c.glass == i || hot {
                self.p.stroke(r.inset(-3.0), 9.0, self.t.text.a(if c.glass == i { 0.85 } else { 0.35 }), 1.6);
            }
        }
        self.toggle(g.y + 4.0 + OPTION * 2.0, g, "Dark mode", s.dark, Act::Dark);
        let g = self.group(x, g.bottom() + 10.0, 126.0 + OPTION * if s.light { 3.0 } else { 2.0 }, "Terminal");
        for (i, p) in crate::term::PROFILES.iter().enumerate() {
            let (w, h) = ((g.w - 28.0 - 16.0) / 3.0, 36.0);
            let r = rect(g.x + 14.0 + (w + 8.0) * (i % 3) as f32, g.y + 10.0 + (h + 6.0) * (i / 3) as f32, w, h);
            let hot = self.hit(r, set(Opt::Profile(i)));
            self.p.fill(r, 7.0, Rgba::hex(p.bg));
            let on = c.terminal_theme.eq_ignore_ascii_case(p.name);
            self.p.stroke(r, 7.0, if on { self.t.accent } else { self.t.text.a(if hot { 0.4 } else { 0.15 }) }, if on { 2.0 } else { 1.0 });
            self.p.text(p.name, r, 11.5, 600, Center, Rgba::hex(p.fg));
        }
        let y = g.y + 92.0;
        self.p.text("Size of the letters", rect(g.x + 14.0, y, 150.0, 28.0), 13.0, 400, Left, self.t.text);
        self.p.text(&format!("{:.0}", c.terminal_font), rect(g.right() - 78.0, y, 30.0, 28.0), 13.0, 600, Center, self.t.text);
        self.round(0xE738, rect(g.right() - 106.0, y, 28.0, 28.0), 10.0, set(Opt::Font(-1)));
        self.round(0xE710, rect(g.right() - 48.0, y, 28.0, 28.0), 10.0, set(Opt::Font(1)));
        self.toggle(y + 30.0, g, "Keep one ready, to open at once", c.terminal_ready, set(Opt::Ready));
        self.toggle(y + 30.0 + OPTION, g, "Reopen windows after a restart", c.terminal_again, set(Opt::Again));
        if s.light {
            self.toggle(y + 30.0 + OPTION * 2.0, g, "Light Linux, without a virtual machine", c.terminal_shell == crate::term::LIGHT_LINUX, set(Opt::Light));
        }
        let g = self.group(x, g.bottom() + 10.0, OPTION * 11.0 + 8.0, "General");
        let y = g.y + 4.0;
        self.toggle(y, g, "Genie: windows pour into the dock", c.genie, set(Opt::Genie));
        let y = y + OPTION;
        self.toggle(y, g, "Island: music, timer, notifications", c.island, set(Opt::Island));
        let y = y + OPTION;
        self.toggle(y, g, "Offer reminders for messages", c.suggest, set(Opt::Suggest));
        let y = y + OPTION;
        let ai = match crate::brain::state() {
            _ if !c.small_ai => "Small AI, offline (724 MB)".into(),
            crate::brain::State::Loading(p) => format!("Small AI: getting it, {p}%"),
            crate::brain::State::Failed(_) => "Small AI: did not work, try again".into(),
            _ => "Small AI, offline".to_string(),
        };
        self.toggle(y, g, &ai, c.small_ai, set(Opt::Brain));
        let y = y + OPTION;
        self.toggle(y, g, "Read notifications and to-dos aloud", c.speak, set(Opt::Speak));
        let y = y + OPTION;
        self.toggle(y, g, if c.hear { "Speak to the AI, offline" } else { "Speak to the AI, offline (199 MB)" }, c.hear, set(Opt::Hear));
        let y = y + OPTION;
        self.toggle(y, g, "Start with Windows", s.login, set(Opt::Login));
        self.toggle(y + OPTION, g, "Use the Windows key and volume keys", c.take_keys, set(Opt::Keys));
        self.toggle(y + OPTION * 2.0, g, "Trackpad gestures", c.gestures, set(Opt::Gestures));
        self.toggle(y + OPTION * 3.0, g, "Remember for 30 days what was busy", c.remember, set(Opt::Remember));
        let r = rect(g.x + 14.0, y + OPTION * 4.0 + 3.0, g.w - 28.0, OPTION - 6.0);
        self.chip("Open the settings file…", r, false, Act::File);
    }

    // ───── widgets ─────

    pub fn clock(&mut self) {
        let all = crate::widgets::SMALL;
        self.hits.push((rect(0.0, 0.0, all, all), Act::Home));
        let (cx, cy, r) = (all / 2.0, all / 2.0, all / 2.0 - 12.0);
        let ink = self.t.text;
        self.p.fill(rect(cx - r, cy - r, 2.0 * r, 2.0 * r), r, ink.a(0.08));
        let at = |part: f32, d: f32| {
            let (s, c) = (part * std::f32::consts::TAU).sin_cos();
            (cx + s * d, cy - c * d)
        };
        for i in 0..60 {
            let (part, hour) = (i as f32 / 60.0, i % 5 == 0);
            self.p.line(at(part, r - 3.0), at(part, r - if hour { 6.5 } else { 4.5 }), if hour { 1.6 } else { 0.9 }, ink.a(if hour { 0.75 } else { 0.3 }));
        }
        for i in 1..=12 {
            let (x, y) = at(i as f32 / 12.0, r - 16.0);
            self.p.text(&i.to_string(), rect(x - 12.0, y - 10.0, 24.0, 20.0), 12.5, 600, Center, ink);
        }
        let (h, m) = self.s.clock;
        let m = m as f32 / 60.0;
        for (part, long) in [((h % 12) as f32 / 12.0 + m / 12.0, r * 0.46), (m, r * 0.72)] {
            self.p.line((cx, cy), at(part, 12.0), 2.0, ink);
            self.p.line(at(part, 12.0), at(part, long), 5.0, ink);
        }
        self.p.fill(rect(cx - 3.5, cy - 3.5, 7.0, 7.0), 3.5, self.t.accent);
    }

    pub fn small_month(&mut self) {
        let all = crate::widgets::SMALL;
        self.hits.push((rect(0.0, 0.0, all, all), Act::Home));
        let (y, m, today) = self.s.today;
        self.p.text(&MONTHS[(m - 1) as usize].to_uppercase(), rect(14.0, 9.0, all - 28.0, 18.0), 11.0, 700, Left, self.t.accent);
        let cell = (all - 20.0) / 7.0;
        for (i, d) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
            self.p.text(d, rect(10.0 + cell * i as f32, 28.0, cell, 16.0), 9.5, 600, Center, self.t.soft());
        }
        let first = query::weekday(y, m, 1);
        for d in 1..=query::days_in_month(y, m) {
            let at = first + d - 1;
            let c = rect(10.0 + cell * (at % 7) as f32, 45.0 + 18.6 * (at / 7) as f32, cell, 18.0);
            if d == today {
                let (cx, cy) = c.mid();
                self.p.fill(rect(cx - 9.0, cy - 9.0, 18.0, 18.0), 9.0, self.t.accent);
            }
            let ink = if d == today { self.t.on_accent } else if at % 7 > 4 { self.t.soft() } else { self.t.text };
            self.p.text(&d.to_string(), c, 10.5, if d == today { 700 } else { 500 }, Center, ink);
        }
    }

    pub fn rings(&mut self) {
        let (w, s) = (crate::widgets::WIDE, self.s);
        self.hits.push((rect(0.0, 0.0, w, 104.0), Act::Go("taskmgr.exe")));
        let b = &s.battery;
        let power = if b.plugged { GOOD } else if b.percent <= 20 { BAD } else { GOOD };
        let mut all = vec![("Processor", s.load.cpu, self.t.accent), ("Memory", s.load.mem, Rgba::hex(0xbf5af2)), ("Disk", s.disk, WARN)];
        if b.present {
            all.insert(0, (if b.plugged { "Charger" } else { "Battery" }, b.percent as f32 / 100.0, power));
        }
        let each = w / all.len() as f32;
        for (i, (name, v, c)) in all.into_iter().enumerate() {
            let mid = (each * (i as f32 + 0.5), 42.0);
            self.p.arc(mid, 25.0, 1.0, 6.0, self.t.text.a(0.12));
            self.p.arc(mid, 25.0, v, 6.0, c);
            self.p.text(&format!("{:.0}", v * 100.0), rect(mid.0 - 25.0, 32.0, 50.0, 20.0), 14.0, 600, Center, self.t.text);
            self.p.text(name, rect(mid.0 - each / 2.0, 76.0, each, 18.0), 11.0, 500, Center, self.t.soft());
        }
    }

    // ───── the weather ─────

    fn tip(&self, t: &crate::weather::Tip, r: Rect, size: f32) {
        self.p.text(t.picture, rect(r.x, r.y, r.h, r.h), size + 4.0, 400, Center, self.t.text);
        let x = r.x + r.h + 6.0;
        let w = self.p.width(&t.what, size, 600);
        self.p.text(&t.what, rect(x, r.y, w + 2.0, r.h), size, 600, Left, self.t.text);
        self.p.text(&t.why, rect(x + w + 8.0, r.y, r.right() - x - w - 8.0, r.h), size - 0.5, 400, Left, self.t.soft());
    }

    /// The widget: how it is, and the two things to think of.
    pub fn sky(&mut self) {
        let (w, h, s) = (crate::widgets::WIDE, crate::widgets::SKY, self.s);
        self.hits.push((rect(0.0, 0.0, w, h), Act::Weather));
        let now = crate::ai::now();
        let Some(k) = s.weather.as_ref().filter(|k| !k.stale(now)) else {
            self.p.text("⛅", rect(16.0, 0.0, 60.0, h), 38.0, 400, Center, self.t.text);
            let (a, b) = match s.cfg.weather_at {
                None => ("Weather", "Click here and type your town"),
                Some(_) if s.weather_note.is_empty() => (s.cfg.weather_town.as_str(), "Asking for the weather…"),
                Some(_) => (s.cfg.weather_town.as_str(), "No weather now. It is tried again"),
            };
            self.p.text(a, rect(92.0, h / 2.0 - 23.0, w - 104.0, 22.0), 15.0, 600, Left, self.t.text);
            self.p.text(b, rect(92.0, h / 2.0, w - 104.0, 20.0), 13.0, 400, Left, self.t.soft());
            return;
        };
        let sky = crate::weather::sky(k.code);
        self.p.text(sky.picture(k.day), rect(12.0, 8.0, 54.0, 48.0), 34.0, 400, Center, self.t.text);
        let deg = crate::weather::degrees(k.temp, s.cfg.fahrenheit);
        self.p.text(&deg, rect(72.0, 8.0, 86.0, 48.0), 33.0, 600, Left, self.t.text);
        let x = 72.0 + self.p.width(&deg, 33.0, 600) + 12.0;
        self.p.text(&s.cfg.weather_town, rect(x, 12.0, w - x - 14.0, 20.0), 13.5, 600, Left, self.t.text);
        self.p.text(sky.name(), rect(x, 31.0, w - x - 14.0, 18.0), 12.0, 400, Left, self.t.soft());
        for (i, t) in k.tips(now, s.cfg.fahrenheit, crate::app::time_text).iter().take(2).enumerate() {
            self.tip(t, rect(14.0, 61.0 + 27.0 * i as f32, w - 26.0, 26.0), 12.5);
        }
    }

    pub fn weather(&mut self) {
        let s = self.s;
        let (now, f) = (crate::ai::now(), s.cfg.fahrenheit);
        let wide = 2.0 * COLUMN + PAD;
        let deg = |c| crate::weather::degrees(c, f);
        let time = crate::app::time_text;
        let mut y = PAD;
        if let Some(k) = s.weather.as_ref().filter(|k| !k.stale(now)) {
            let sky = crate::weather::sky(k.code);
            self.p.text(sky.picture(k.day), rect(PAD, y, 84.0, 76.0), 56.0, 400, Center, self.t.text);
            self.p.text(&deg(k.temp), rect(PAD + 96.0, y, 150.0, 76.0), 52.0, 600, Left, self.t.text);
            let x = PAD + 96.0 + self.p.width(&deg(k.temp), 52.0, 600) + 18.0;
            self.p.text(sky.name(), rect(x, y + 15.0, 200.0, 24.0), 17.0, 600, Left, self.t.text);
            self.p.text(&format!("Feels like {}  ·  wind {:.0} km/h", deg(k.feels), k.wind), rect(x, y + 39.0, 260.0, 20.0), 13.0, 400, Left, self.t.soft());
            self.p.text(&s.cfg.weather_town, rect(PAD + 380.0, y + 15.0, wide - 380.0, 24.0), 17.0, 600, Right, self.t.text);
            self.p.text(&format!("at {}", time(k.clock(k.read))), rect(PAD + 380.0, y + 39.0, wide - 380.0, 20.0), 13.0, 400, Right, self.t.soft());
            y += 84.0;
            let tips = k.tips(now, f, time);
            self.p.text("What to wear and take along", rect(PAD + 4.0, y, wide, 22.0), 12.0, 600, Left, self.t.soft());
            let c = rect(PAD, y + 24.0, wide, TIP * tips.len() as f32 + 10.0);
            self.card(c);
            for (i, t) in tips.iter().enumerate() {
                self.tip(t, rect(c.x + 10.0, c.y + 5.0 + TIP * i as f32, c.w - 20.0, TIP), 14.0);
            }
            y = c.bottom() + 8.0;
            let column = |i: usize, n: usize, y: f32| rect(PAD + 6.0 + (wide - 12.0) / n as f32 * i as f32, y, (wide - 12.0) / n as f32, COLUMN_HIGH);
            let chance = |v: u8| if v >= 20 { format!("{v}%") } else { String::new() };
            self.card(rect(PAD, y, wide, COLUMN_HIGH));
            for (i, h) in k.ahead(now, 10).enumerate() {
                let r = column(i, 10, y);
                let name = if i == 0 { "Now".into() } else { time(k.clock(h.at)).replace(":00", "") };
                self.p.text(&name, rect(r.x, r.y + 8.0, r.w, 18.0), 11.5, 500, Center, self.t.soft());
                self.p.text(crate::weather::sky(h.code).picture(h.day), rect(r.x, r.y + 27.0, r.w, 28.0), 19.0, 400, Center, self.t.text);
                self.p.text(&chance(h.chance), rect(r.x, r.y + 54.0, r.w, 15.0), 10.5, 600, Center, self.t.accent);
                self.p.text(&deg(h.temp), rect(r.x, r.y + 70.0, r.w, 20.0), 14.0, 600, Center, self.t.text);
            }
            y += COLUMN_HIGH + 8.0;
            self.card(rect(PAD, y, wide, COLUMN_HIGH));
            for (i, d) in k.days.iter().take(6).enumerate() {
                let r = column(i, 6, y);
                let name = if i == 0 { "Today" } else { ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][k.weekday(d.at)] };
                self.p.text(name, rect(r.x, r.y + 8.0, r.w, 18.0), 11.5, 500, Center, self.t.soft());
                self.p.text(crate::weather::sky(d.code).picture(true), rect(r.x, r.y + 27.0, r.w, 28.0), 19.0, 400, Center, self.t.text);
                self.p.text(&chance(d.chance), rect(r.x, r.y + 54.0, r.w, 15.0), 10.5, 600, Center, self.t.accent);
                self.p.text(&deg(d.high), rect(r.x, r.y + 70.0, r.w / 2.0 - 3.0, 20.0), 14.0, 600, Right, self.t.text);
                self.p.text(&deg(d.low), rect(r.mid().0 + 3.0, r.y + 70.0, r.w / 2.0, 20.0), 14.0, 400, Left, self.t.soft());
            }
            y += COLUMN_HIGH + 8.0;
        }
        self.p.text("Your town", rect(PAD + 4.0, y, wide, 22.0), 12.0, 600, Left, self.t.soft());
        let r = rect(PAD, y + 24.0, wide, 38.0);
        self.p.fill(r, 11.0, self.t.text.a(0.08));
        let t = rect(r.x + 14.0, r.y, r.w - 28.0, r.h);
        let len = s.town_width.min(t.w);
        if s.town_draft.is_empty() {
            let hint = if s.cfg.weather_at.is_some() { "Another town: type its name and press Enter" } else { "Type its name and press Enter" };
            self.p.text(hint, rect(t.x + 5.0, t.y, t.w, t.h), 14.0, 400, Left, self.t.text.a(0.38));
        } else {
            let fits = s.town_width <= t.w;
            self.picked(rect(t.x, t.y + 9.0, len, t.h - 18.0));
            self.p.text(&s.town_draft, if fits { rect(t.x, t.y, t.w + 8.0, t.h) } else { t }, 14.0, 400, if fits { Left } else { Right }, self.t.text);
        }
        self.p.fill(rect(t.x + len + 1.0, r.y + 10.0, 1.6, r.h - 20.0), 0.8, self.t.accent);
        y = r.bottom() + 4.0;
        for (i, town) in s.towns.iter().enumerate() {
            let r = rect(PAD, y + TIP * i as f32, wide, TIP);
            if self.hit(r, Act::Town(i)) || i == 0 {
                self.p.fill(r, 9.0, self.t.text.a(0.07));
            }
            self.p.text(&town.name, rect(r.x + 14.0, r.y, 220.0, r.h), 13.5, 600, Left, self.t.text);
            self.p.text(&town.more, rect(r.x + 240.0, r.y, r.w - 254.0, r.h), 13.0, 400, Right, self.t.soft());
        }
        y += TIP * s.towns.len() as f32;
        let note = if s.weather_note.is_empty() { "The weather is from Open-Meteo.com. Only the town is sent there, nothing else." } else { &s.weather_note };
        self.p.text(note, rect(PAD + 4.0, y + 1.0, wide - 90.0, 22.0), 12.0, 400, Left, if s.weather_note.is_empty() { self.t.soft() } else { WARN });
        for (i, name) in ["°C", "°F"].into_iter().enumerate() {
            let r = rect(PAD + wide - 76.0 + 40.0 * i as f32, y + 1.0, 36.0, 22.0);
            let on = (i == 1) == f;
            // The one that is on already does nothing.
            self.chip(name, r, on, if on { Act::Weather } else { Act::Set(Opt::Degrees) });
        }
        y += 30.0;
        self.p.text("Live wallpaper: moves over your own wallpaper, and rests on battery", rect(PAD + 4.0, y, wide, 22.0), 12.0, 600, Left, self.t.soft());
        let names = crate::live::NAMES;
        let each = (wide + 5.0) / names.len() as f32;
        for (i, name) in names.into_iter().enumerate() {
            self.chip(name, rect(PAD + each * i as f32, y + 24.0, each - 5.0, 30.0), s.cfg.live as usize == i, Act::Set(Opt::Live(i as u8)));
        }
    }

    /// A hill over a line, from values between 0 and 1.
    fn hills(&self, r: Rect, v: &[f32], c: Rgba) {
        let step = r.w / v.len().max(1) as f32;
        for (i, v) in v.iter().enumerate() {
            let h = v.clamp(0.0, 1.0) * r.h;
            let x = r.x + step * i as f32;
            self.p.fill(rect(x, r.bottom() - h, step + 0.5, h), 0.0, c.a(0.28));
            if h > 0.5 {
                self.p.fill(rect(x, r.bottom() - h, step + 0.5, 1.6), 0.0, c);
            }
        }
        self.p.fill(rect(r.x, r.bottom(), r.w, 1.0), 0.0, self.t.text.a(0.15));
    }

    /// How much of the plan is used, as a bar.
    fn limit(&self, r: Rect, name: &str, l: &crate::ai::Limit, asked: i64) {
        let now = crate::ai::now();
        let (part, mut text) = l.left(now, asked);
        if l.resets > now {
            text += &format!("  ·  new in {}", crate::ai::span(l.resets - now));
        }
        self.p.text(name, rect(r.x, r.y, 90.0, 18.0), 12.5, 500, Left, self.t.text);
        self.p.text(&text, rect(r.x + 60.0, r.y, r.w - 60.0, 18.0), 12.0, 400, Right, self.t.soft());
        self.p.fill(rect(r.x, r.y + 21.0, r.w, 6.0), 3.0, self.t.text.a(0.14));
        self.p.fill(rect(r.x, r.y + 21.0, r.w * part.min(1.0), 6.0), 3.0, if part > 0.9 { BAD } else if part > 0.7 { WARN } else { GOOD });
    }

    /// The widget on the desktop.
    pub fn tokens(&mut self) {
        let Some(a) = &self.s.ai else { return };
        let w = crate::widgets::WIDE;
        self.hits.push((rect(0.0, 0.0, w, 104.0), Act::Activity));
        self.p.text("Claude today", rect(16.0, 12.0, 120.0, 16.0), 11.5, 600, Left, self.t.soft());
        self.p.text(&crate::ai::money(a.today.cost), rect(16.0, 27.0, 130.0, 30.0), 22.0, 600, Left, self.t.text);
        self.p.text(&format!("{} tokens", crate::ai::count(a.today.fresh + a.today.cached)), rect(16.0, 57.0, 130.0, 16.0), 11.5, 400, Left, self.t.soft());
        let most = a.graph.iter().copied().fold(0.01, f32::max);
        let v: Vec<f32> = a.graph.iter().map(|x| x / most).collect();
        self.hills(rect(150.0, 16.0, w - 166.0, 54.0), &v, self.t.accent);
        let now = crate::ai::now();
        let mut x = 16.0;
        for (name, l) in [("5 hours", &a.session), ("Week", &a.weekly)] {
            let Some(l) = l else { continue };
            let (part, text) = l.left(now, a.asked);
            let half = (w - 48.0) / 2.0;
            self.p.text(&format!("{name}: {text}"), rect(x, 74.0, half, 14.0), 11.0, 500, Left, self.t.text.a(0.85));
            self.p.fill(rect(x, 90.0, half, 4.0), 2.0, self.t.text.a(0.14));
            self.p.fill(rect(x, 90.0, half * part.min(1.0), 4.0), 2.0, if part > 0.9 { BAD } else if part > 0.7 { WARN } else { GOOD });
            x += half + 16.0;
        }
    }

    pub fn activity(&mut self) {
        use crate::{ai, traffic};
        let s = self.s;
        let soft = self.t.soft();
        let g = self.group(PAD, 12.0, ACTIVITY, "AI tokens, Claude Code");
        let (x, w) = (g.x + 14.0, g.w - 28.0);
        if let Some(a) = &s.ai {
            self.p.text(&ai::money(a.today.cost), rect(x, g.y + 8.0, 150.0, 30.0), 22.0, 600, Left, self.t.text);
            self.p.text("today, at API prices", rect(x + 110.0, g.y + 14.0, w - 110.0, 20.0), 12.0, 400, Right, soft);
            let most = a.graph.iter().copied().fold(0.01, f32::max);
            let v: Vec<f32> = a.graph.iter().map(|x| x / most).collect();
            self.hills(rect(x, g.y + 44.0, w, 70.0), &v, self.t.accent);
            self.p.text("24 hours ago", rect(x, g.y + 116.0, 100.0, 16.0), 11.0, 400, Left, soft);
            self.p.text("now", rect(x, g.y + 116.0, w, 16.0), 11.0, 400, Right, soft);
            let mut y = g.y + 138.0;
            for (name, l) in [("5 hours", &a.session), ("Week", &a.weekly)] {
                if let Some(l) = l {
                    self.limit(rect(x, y, w, 30.0), name, l, a.asked);
                    y += 35.0;
                }
            }
            if a.asked > 0 {
                self.p.text(&format!("Limits as Claude Code saw them {} ago", ai::span(ai::now() - a.asked)), rect(x, y - 2.0, w, 16.0), 11.0, 400, Left, self.t.text.a(0.45));
                y += 22.0;
            }
            let row = |y: f32, name: &str, v: &ai::Sum, strong: bool| {
                self.p.text(name, rect(x, y, w - 130.0, 21.0), 12.5, if strong { 600 } else { 400 }, Left, self.t.text);
                self.p.text(&ai::count(v.fresh + v.cached), rect(x, y, w - 62.0, 21.0), 12.0, 400, Right, soft);
                self.p.text(&ai::money(v.cost), rect(x, y, w, 21.0), 12.5, 500, Right, self.t.text);
            };
            for (name, v) in [("Today", &a.today), ("7 days", &a.week), ("30 days", &a.month)] {
                row(y, name, v, true);
                y += 21.0;
            }
            y += 6.0;
            self.p.text("Last 7 days", rect(x, y, w, 18.0), 11.5, 600, Left, soft);
            y += 19.0;
            for (name, v) in a.models.iter().take(3).map(|m| (ai::spoken(&m.0), m.1)).chain(a.projects.iter().take(10).cloned()) {
                if y + 21.0 > g.bottom() - 4.0 {
                    break;
                }
                row(y, &name, &v, false);
                y += 21.0;
            }
        } else {
            self.p.text("Nothing read yet.", rect(x, g.y + 10.0, w, 24.0), 13.0, 400, Left, soft);
        }
        let g = self.group(2.0 * PAD + COLUMN, 12.0, ACTIVITY, "Network");
        let (x, up) = (g.x + 14.0, Rgba::hex(UP));
        let t = &s.traffic;
        let now = t.points.back().copied().unwrap_or_default();
        for (i, (name, v, c)) in [("Down", now.0, self.t.accent), ("Up", now.1, up)].into_iter().enumerate() {
            let x = x + w / 2.0 * i as f32;
            self.p.fill(rect(x, g.y + 14.0, 8.0, 8.0), 4.0, c);
            self.p.text(name, rect(x + 13.0, g.y + 9.0, 60.0, 18.0), 11.5, 500, Left, soft);
            self.p.text(&traffic::speed(v), rect(x, g.y + 25.0, w / 2.0, 24.0), 17.0, 600, Left, self.t.text);
        }
        let r = rect(x, g.y + 60.0, w, 80.0);
        let most = self.flow(r, &self.live(traffic::POINTS), 50_000.0);
        self.p.text(&format!("top {}", traffic::speed(most)), rect(x, r.bottom() + 3.0, w, 16.0), 11.0, 400, Left, soft);
        self.p.text("last 5 minutes", rect(x, r.bottom() + 3.0, w, 16.0), 11.0, 400, Right, soft);
        let mut y = r.bottom() + 28.0;
        self.p.text(&format!("Programs, {}", ["today", "24 hours", "7 days", "30 days"][s.watch.range]), rect(x, y, w, 18.0), 11.5, 600, Left, soft);
        self.p.text("down and up", rect(x, y, w, 18.0), 11.0, 400, Right, soft);
        y += 20.0;
        for u in &s.watch.programs {
            if y + 22.0 > g.bottom() - 44.0 {
                break;
            }
            self.p.text(&u.name, rect(x, y, w - 70.0, 22.0), 12.5, 400, Left, if u.blocked { BAD } else { self.t.text });
            self.p.text(&traffic::size(u.down + u.up), rect(x, y, w, 22.0), 12.5, 500, Right, self.t.text);
            y += 22.0;
        }
        self.chip("Network Monitor…", rect(x, g.bottom() - 38.0, w, 28.0), false, Act::Network);
    }

    // ───── network ─────

    /// A titled button in a line; red if it wants care.
    fn button(&mut self, r: Rect, word: &str, strong: bool, a: Act) {
        let hot = self.hit(r, a);
        self.p.fill(r, 7.0, if strong { BAD } else { self.t.text.a(if hot { 0.18 } else { 0.09 }) });
        self.p.text(word, r, 12.0, 500, Center, if strong { Rgba::hex(0xffffff) } else { self.t.text });
    }
    /// Down and up over each other; the newest is at the right edge.
    fn flow(&self, r: Rect, v: &[(f32, f32)], least: f32) -> f32 {
        let most = v.iter().map(|p| p.0.max(p.1)).fold(least, f32::max);
        for (f, c) in [((|p| p.0) as fn(&(f32, f32)) -> f32, self.t.accent), (|p| p.1, Rgba::hex(UP))] {
            self.hills(r, &v.iter().map(|p| f(p) / most).collect::<Vec<_>>(), c);
        }
        most
    }
    fn live(&self, n: usize) -> Vec<(f32, f32)> {
        let p = &self.s.traffic.points;
        std::iter::repeat_n((0.0, 0.0), n.saturating_sub(p.len())).chain(p.iter().skip(p.len().saturating_sub(n)).copied()).collect()
    }
    fn small_net(&self, r: Rect) {
        self.flow(r, &self.live(24), 50_000.0);
        if self.s.unseen {
            self.p.fill(rect(r.right() - 3.0, r.y - 3.0, 7.0, 7.0), 3.5, WARN);
        }
    }

    pub fn network(&mut self) {
        let s = self.s;
        let w = 2.0 * COLUMN + PAD;
        for (i, name) in ["Traffic", "Map", "Devices", "Alerts"].into_iter().enumerate() {
            self.chip(name, rect(PAD + 92.0 * i as f32, 14.0, 86.0, 28.0), s.tab == i, Act::Tab(i));
        }
        let now = s.traffic.points.back().copied().unwrap_or_default();
        let mut x = PAD + w;
        for (v, c) in [(now.1, Rgba::hex(UP)), (now.0, self.t.accent)] {
            let text = crate::traffic::speed(v);
            x -= 84.0;
            self.p.fill(rect(x, 24.0, 8.0, 8.0), 4.0, c);
            self.p.text(&text, rect(x + 13.0, 14.0, 74.0, 28.0), 13.0, 600, Left, self.t.text);
        }
        let body = rect(PAD, 54.0, w, NETWORK - 54.0 - PAD);
        match s.tab {
            1 => self.net_map(body),
            2 => self.net_devices(body),
            3 => self.net_alerts(body),
            _ => self.net_traffic(body),
        }
    }

    fn net_traffic(&mut self, b: Rect) {
        use crate::{traffic::size, watch::RANGES};
        let s = self.s;
        let (n, soft) = (&s.watch, self.t.soft());
        let g = rect(b.x, b.y, b.w, 178.0);
        self.p.fill(g, 12.0, self.t.card());
        for (i, name) in RANGES.into_iter().enumerate() {
            self.chip(name, rect(g.right() - 12.0 - 78.0 * (4 - i) as f32 + 4.0, g.y + 10.0, 74.0, 24.0), n.range == i, Act::Range(i));
        }
        let (x, w) = (g.x + 14.0, g.w - 28.0);
        let r = rect(x, g.y + 48.0, w, 100.0);
        let edge = |l: &str, m: &str, rt: &str| {
            for (t, a) in [(l, Left), (m, Center), (rt, Right)] {
                self.p.text(t, rect(x, r.bottom() + 5.0, w, 16.0), 11.0, 400, a, soft);
            }
        };
        let label = if n.range == 0 {
            let most = self.flow(r, &self.live(crate::traffic::POINTS), 50_000.0);
            edge("5 minutes ago", &format!("top {}", crate::traffic::speed(most)), "now");
            format!("Since Glide started: {} down, {} up", size(s.traffic.total.0), size(s.traffic.total.1))
        } else {
            let v: Vec<_> = n.bars.iter().map(|b| (b.0 as f32, b.1 as f32)).collect();
            let most = self.flow(r, &v, 1e6);
            let step = w / v.len().max(1) as f32;
            let mut seen = n.picked;
            for i in 0..v.len() {
                let c = rect(r.x + step * i as f32, r.y, step, r.h + 20.0);
                if self.hit(c, Act::Column(i)) {
                    seen = Some(i);
                }
                if n.picked == Some(i) || seen == Some(i) {
                    self.p.fill(rect(c.x, r.y, step, r.h), 0.0, self.t.text.a(if n.picked == Some(i) { 0.16 } else { 0.08 }));
                }
            }
            let unit = if n.range == 3 { "a day" } else { "an hour" };
            edge(&when(n.from, n.range == 3), &format!("top {} {unit}", size(most as u64)), "now");
            match seen.and_then(|i| Some((i, n.bars.get(i)?))) {
                Some((i, v)) => format!("{}: {} down, {} up", when(n.from + n.step * i as i64, n.range == 3), size(v.0), size(v.1)),
                None => {
                    let sum = n.bars.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
                    format!("{} down, {} up", size(sum.0), size(sum.1))
                }
            }
        };
        self.p.text(&label, rect(x, g.y + 10.0, w - 318.0, 24.0), 13.5, 600, Left, self.t.text);

        let g = rect(b.x, g.bottom() + 10.0, b.w, b.bottom() - g.bottom() - 10.0);
        self.p.fill(g, 12.0, self.t.card());
        let title = match (n.range, n.picked) {
            (0, _) => "Programs, today".to_string(),
            (3, Some(i)) => format!("Programs, {}", when(n.from + n.step * i as i64, true)),
            (_, Some(i)) => format!("Programs, {}, one hour", when(n.from + n.step * i as i64, false)),
            (i, None) => format!("Programs, {}", ["", "last 24 hours", "last 7 days", "last 30 days"][i]),
        };
        let y = g.y + 8.0;
        self.p.text(&title, rect(x, y, 300.0, 20.0), 12.0, 600, Left, soft);
        for (t, at) in [("online", 330.0), ("down", 414.0), ("up", 498.0)] {
            self.p.text(t, rect(x, y, at, 20.0), 11.0, 400, Right, soft);
        }
        let most = n.programs.iter().map(|p| p.down + p.up).max().unwrap_or(0).max(1) as f32;
        let mut y = y + 22.0;
        for p in &n.programs {
            if y + LINE > g.bottom() - 4.0 {
                break;
            }
            let part = (p.down + p.up) as f32 / most;
            self.p.fill(rect(x - 6.0, y + 3.0, (508.0 * part).max(6.0), LINE - 6.0), 6.0, if p.blocked { BAD.a(0.22) } else { self.t.accent.a(0.20) });
            self.p.text(&p.name, rect(x, y, 290.0, LINE), 13.0, 400, Left, self.t.text);
            if p.open > 0 {
                self.p.text(&p.open.to_string(), rect(x, y, 330.0, LINE), 12.5, 500, Right, GOOD);
            }
            self.p.text(&size(p.down), rect(x, y, 414.0, LINE), 12.5, 500, Right, self.t.text);
            self.p.text(&size(p.up), rect(x, y, 498.0, LINE), 12.5, 500, Right, soft);
            // Without its own services Windows has no network at all.
            let system = p.files.iter().any(|f| f.to_lowercase().contains(":\\windows\\"));
            if p.blocked || (!p.files.is_empty() && !system) {
                self.button(rect(g.right() - 14.0 - 60.0, y + 3.0, 60.0, LINE - 6.0), if p.blocked { "Allow" } else { "Block" }, p.blocked, Act::Block(p.key.clone()));
            }
            y += LINE;
        }
        if n.programs.is_empty() {
            self.p.text("Asking Windows…", rect(x, y, 300.0, LINE), 13.0, 400, Left, soft);
        }
    }

    fn net_map(&mut self, b: Rect) {
        use crate::geo;
        let soft = self.t.soft();
        let (x, w) = (b.x + 14.0, b.w - 28.0);
        let step = w / geo::DOTS.0 as f32;
        let g = rect(b.x, b.y, b.w, step * geo::DOTS.1 as f32 + 20.0);
        self.p.fill(g, 12.0, self.t.card());
        for i in 0..geo::DOTS.0 * geo::DOTS.1 {
            let (c, l) = (i % geo::DOTS.0, i / geo::DOTS.0);
            if geo::land(c, l) {
                self.p.fill(rect(x + step * c as f32, g.y + 10.0 + step * l as f32, step * 0.62, step * 0.62), step * 0.31, self.t.text.a(0.26));
            }
        }
        let all = &self.s.watch.places;
        for p in all.iter().rev() {
            let Some(c) = geo::country(p.country) else { continue };
            let at = (x + (c.at.0 + 180.0) / 2.5 * step, g.y + 10.0 + (80.0 - c.at.1) / 2.5 * step);
            let r = 5.0 + (p.count as f32).sqrt().min(9.0);
            self.p.fill(rect(at.0 - r, at.1 - r, 2.0 * r, 2.0 * r), r, self.t.accent.a(0.35));
            self.p.fill(rect(at.0 - 3.5, at.1 - 3.5, 7.0, 7.0), 3.5, self.t.accent);
        }
        let g = rect(b.x, g.bottom() + 10.0, b.w, b.bottom() - g.bottom() - 10.0);
        self.p.fill(g, 12.0, self.t.card());
        self.p.text("Connected now", rect(x, g.y + 8.0, 200.0, 20.0), 12.0, 600, Left, soft);
        self.p.text("connections", rect(x, g.y + 8.0, 250.0, 20.0), 11.0, 400, Right, soft);
        let mut y = g.y + 30.0;
        let room = ((g.bottom() - 26.0 - y) / LINE) as usize;
        // If they do not all fit, the last line names the rest.
        let shown = if all.len() > room { room.saturating_sub(1) } else { room };
        for p in all.iter().take(shown) {
            self.p.text(geo::country(p.country).map_or("Not known", |c| c.name), rect(x, y, 190.0, LINE), 13.0, 500, Left, self.t.text);
            self.p.text(&p.count.to_string(), rect(x, y, 250.0, LINE), 12.5, 500, Right, self.t.text);
            self.p.text(&p.programs.iter().cloned().collect::<Vec<_>>().join(", "), rect(x + 268.0, y, w - 268.0, LINE), 12.5, 400, Left, soft);
            y += LINE;
        }
        if all.len() > shown {
            let rest: Vec<_> = all[shown..].iter().map(|p| geo::country(p.country).map_or("not known", |c| c.name)).collect();
            self.p.text(&format!("Also: {}", rest.join(", ")), rect(x, y, w, LINE), 12.5, 400, Left, soft);
        }
        if all.is_empty() {
            self.p.text("Nothing at the moment.", rect(x, y, 300.0, LINE), 13.0, 400, Left, soft);
        }
        self.p.text("Where an address is registered. The computer behind it can be somewhere else.", rect(x, g.bottom() - 24.0, w, 18.0), 11.5, 400, Left, self.t.text.a(0.5));
    }

    fn net_devices(&mut self, b: Rect) {
        let n = &self.s.watch;
        let soft = self.t.soft();
        let (x, w) = (b.x + 14.0, b.w - 28.0);
        let g = rect(b.x, b.y, b.w, 62.0);
        self.p.fill(g, 12.0, self.t.card());
        self.p.text(if n.network.is_empty() { "No network" } else { &n.network }, rect(x, g.y + 9.0, w - 130.0, 24.0), 15.0, 600, Left, self.t.text);
        let (words, c) = match n.protected {
            _ if n.network.is_empty() => ("", soft),
            Some(true) => ("Wi-Fi with a password", GOOD),
            Some(false) => ("Wi-Fi without a password: others can listen", WARN),
            None => ("Cable", soft),
        };
        self.p.text(words, rect(x, g.y + 32.0, w - 130.0, 20.0), 12.5, 500, Left, c);
        let r = rect(g.right() - 14.0 - 116.0, g.y + 17.0, 116.0, 28.0);
        if n.scanning {
            self.p.text("Looking…", r, 13.0, 500, Center, soft);
        } else if !n.network.is_empty() {
            self.chip("Who is here?", r, false, Act::Scan);
        }
        let g = rect(b.x, g.bottom() + 10.0, b.w, b.bottom() - g.bottom() - 10.0);
        self.p.fill(g, 12.0, self.t.card());
        self.p.text(&format!("{} devices", n.devices.len()), rect(x, g.y + 8.0, 200.0, 20.0), 12.0, 600, Left, soft);
        self.p.text("last seen", rect(x, g.y + 8.0, w, 20.0), 11.0, 400, Right, soft);
        let mut y = g.y + 30.0;
        let now = crate::ai::now();
        for d in &n.devices {
            if y + LINE > g.bottom() - 26.0 {
                break;
            }
            let ago = now - d.last;
            self.p.fill(rect(x, y + 10.0, 8.0, 8.0), 4.0, if ago < 600 { GOOD } else { self.t.text.a(0.25) });
            self.p.text(&d.name, rect(x + 16.0, y, 230.0, LINE), 13.0, 500, Left, self.t.text);
            self.p.text(&d.ip, rect(x + 254.0, y, 110.0, LINE), 12.5, 400, Left, self.t.text);
            self.p.text(&d.mac, rect(x + 368.0, y, 130.0, LINE), 12.0, 400, Left, soft);
            let text = if ago < 60 { "now".into() } else { format!("{} ago", crate::ai::span(ago)) };
            self.p.text(&text, rect(x, y, w, LINE), 12.0, 400, Right, soft);
            y += LINE;
        }
        let words = if n.scanned { "You are told when a new one is seen. This laptop is not in the list." } else { "Seen by chance. “Who is here?” asks every address of this network." };
        self.p.text(words, rect(x, g.bottom() - 24.0, w, 18.0), 11.5, 400, Left, self.t.text.a(0.5));
    }

    fn net_alerts(&mut self, b: Rect) {
        let s = self.s;
        let soft = self.t.soft();
        let (x, w) = (b.x + 14.0, b.w - 28.0);
        let g = rect(b.x, b.y, b.w, OPTION * 3.0 + 8.0);
        self.p.fill(g, 12.0, self.t.card());
        self.toggle(g.y + 4.0, g, "Show a short message when something is new", s.cfg.tell_network, Act::Set(Opt::Tell));
        self.toggle(g.y + 4.0 + OPTION, g, "Small graph in the menu bar", s.cfg.show_network, Act::Set(Opt::Net));
        self.toggle(g.y + 4.0 + OPTION * 2.0, g, if s.watch.closed { "Everything is blocked: no internet" } else { "Block everything" }, s.watch.closed, Act::BlockAll);
        let g = rect(b.x, g.bottom() + 10.0, b.w, b.bottom() - g.bottom() - 10.0);
        self.p.fill(g, 12.0, self.t.card());
        let mut y = g.y + 8.0;
        for e in &s.watch.events {
            if y + LINE > g.bottom() - 4.0 {
                break;
            }
            self.p.fill(rect(x, y + 10.0, 8.0, 8.0), 4.0, if e.bad { WARN } else { self.t.accent });
            self.p.text(&e.text, rect(x + 16.0, y, w - 130.0, LINE), 12.5, if e.bad { 600 } else { 400 }, Left, self.t.text);
            self.p.text(&when(e.at, false), rect(x, y, w, LINE), 12.0, 400, Right, soft);
            y += LINE;
        }
        if s.watch.events.is_empty() {
            self.p.text("Nothing new so far.", rect(x, y, w, LINE), 13.0, 400, Left, soft);
        }
    }

    pub fn player(&mut self) {
        let Some(m) = &self.s.media else { return };
        let w = crate::widgets::WIDE;
        self.hits.push((rect(0.0, 0.0, w, 104.0), Act::Home));
        self.cover(rect(14.0, 14.0, 76.0, 76.0), 12.0);
        self.p.text(&m.title, rect(104.0, 14.0, w - 118.0, 20.0), 14.0, 600, Left, self.t.text);
        self.p.text(&m.artist, rect(104.0, 34.0, w - 118.0, 18.0), 12.0, 400, Left, self.t.soft());
        self.player_buttons(98.0, 57.0, m.playing, m.can);
    }

    pub fn menu(&mut self, key: &str, w: f32) {
        let wins: Vec<_> = self.s.wins.iter().filter(|x| x.key == key).take(8).collect();
        let mut y = 6.0;
        self.p.text(&self.s.name(key), rect(18.0, y, w - 36.0, LINE), 12.5, 600, Left, self.t.soft());
        y += LINE;
        for win in &wins {
            let r = rect(6.0, y, w - 12.0, LINE);
            let hot = self.hit(r, Act::Focus(win.hwnd));
            if hot {
                self.p.fill(r, 6.0, self.t.accent);
            }
            // The red button of a Mac window.
            let dot = rect(r.x + 12.0, r.mid().1 - 6.0, 12.0, 12.0);
            let over = self.hit(dot.inset(-6.0), Act::Close(win.hwnd));
            self.p.fill(dot, 6.0, Rgba::hex(0xff5f57));
            if over {
                self.p.symbol(sym::CLOSE, dot, 6.5, Rgba::hex(0x4d0000));
            }
            self.p.text(&win.title, rect(r.x + 34.0, r.y, r.w - 42.0, r.h), 13.5, 400, Left, if hot { self.t.on_accent } else { self.t.text });
            y += LINE;
        }
        for l in menu_lines(self.s, key) {
            match l {
                None => {
                    self.rule(y, w);
                    y += 9.0;
                }
                Some((name, Some(a))) => {
                    let hot = self.hot(&a);
                    self.line(y, w, name.trim_start_matches(CHOSEN), a);
                    if name.starts_with(CHOSEN) {
                        self.p.symbol(sym::CHECK, rect(w - 38.0, y, 20.0, LINE), 11.0, if hot { self.t.on_accent } else { self.t.text });
                    }
                    y += LINE;
                }
                Some((name, None)) => {
                    self.p.text(&name, rect(18.0, y, w - 36.0, LINE), 13.5, 400, Left, self.t.text.a(0.35));
                    y += LINE;
                }
            }
        }
    }
}

/// A line that begins with this has a tick.
const CHOSEN: char = '✓';

/// Menus that belong to no program.
pub const LAUNCHPAD: &str = "glide:launchpad";
pub const DOCK: &str = "glide:dock";
pub const DOWNLOADS: &str = "glide:downloads";

/// What can be done; `None` is a line, and something without an act cannot be done now.
fn menu_lines(s: &State, key: &str) -> Vec<Option<(String, Option<Act>)>> {
    let l = |name: &str, a: Act| Some((name.to_string(), Some(a)));
    let c = &s.cfg;
    match key {
        TRASH => vec![
            l("Open", Act::Go(TRASH)),
            None,
            match s.bin {
                0 => Some(("Bin Is Empty".into(), None)),
                1 => l("Empty Bin… (1 item)", Act::EmptyBin),
                n => l(&format!("Empty Bin… ({n} items)"), Act::EmptyBin),
            },
        ],
        LAUNCHPAD => vec![l("Show All Apps", Act::Start), l("Add or Remove Apps…", Act::Go("ms-settings:appsfeatures")), None, l("Glide Settings…", Act::Settings)],
        DOWNLOADS => {
            let mark = |name: &str, on: bool| if on { format!("{CHOSEN}{name}") } else { name.to_string() };
            let mut v = vec![l("Open in Files", Act::Downloads), None, Some(("Display As".into(), None))];
            v.extend(["Stack", "Folder"].iter().enumerate().map(|(i, n)| l(&mark(n, c.stack_look.min(1) == i as u8), Act::Set(Opt::StackLook(i as u8)))));
            v.extend([None, Some(("View Content As".into(), None))]);
            v.extend(["Automatic", "Fan", "Grid", "List"].iter().enumerate().map(|(i, n)| l(&mark(n, c.stack_view.min(3) == i as u8), Act::Set(Opt::StackView(i as u8)))));
            v.extend([None, Some(("Sort By".into(), None))]);
            v.extend(["Date Added", "Name", "Date Modified", "Kind"].iter().enumerate().map(|(i, n)| l(&mark(n, c.stack_sort.min(3) == i as u8), Act::Set(Opt::StackSort(i as u8)))));
            v
        }
        DOCK => {
            let turn = |what: &str, on: bool| format!("Turn {what} {}", if on { "Off" } else { "On" });
            let mut v = vec![l(&turn("Hiding", c.autohide), Act::Set(Opt::AutoHide)), l(&turn("Magnification", c.magnify), Act::Set(Opt::Magnify)), l(&turn("Full Screen", c.fullscreen), Act::Set(Opt::FullScreen)), None];
            for (i, name) in ["Small Icons", "Medium Icons", "Large Icons"].into_iter().enumerate() {
                v.push(if c.dock_size == SIZES[i] { Some((name.into(), None)) } else { l(name, Act::Set(Opt::Size(i as u8))) });
            }
            v.extend([None, l("Dock Settings…", Act::Settings)]);
            v
        }
        _ => {
            let k = || key.to_string();
            let wins: Vec<_> = s.wins.iter().filter(|x| x.key == key).collect();
            let mut v = vec![];
            if !wins.is_empty() {
                v.extend([None, l("Show All Windows", Act::Windows(k())), l("Hide", Act::Hide(k())), None]);
                if c.lights && ![crate::apps::TERMINAL, crate::apps::FILES, crate::apps::TASKS].contains(&key) {
                    v.push(l(if c.lights_off.contains(&k()) { "Use Coloured Buttons" } else { "Use Windows Buttons" }, Act::Buttons(k())));
                }
            }
            v.push(l(if wins.is_empty() { "Open" } else { "New Window" }, Act::OpenNew(k())));
            v.push(l("Open as Administrator", Act::Admin(k())));
            if s.file_of(key).is_some() {
                v.push(l("Show in Explorer", Act::Reveal(k())));
            }
            v.extend([None, l(if c.pins.contains(&k()) { "Remove from Dock" } else { "Keep in Dock" }, Act::Pin(k()))]);
            if !wins.is_empty() {
                v.extend([None, l("Quit", Act::CloseAll(k()))]);
            }
            v
        }
    }
}

const QUERY: f32 = 20.0;
pub const QUERY_SIZE: f32 = QUERY;
pub const TRASH: &str = "shell:RecycleBinFolder";

/// The menu under the mark; `None` is a line.
const SYSTEM: &[Option<(&str, Act)>] = &[
    Some(("About This PC", Act::Go("ms-settings:about"))),
    None,
    Some(("System Settings…", Act::Go("ms-settings:"))),
    Some(("Microsoft Store…", Act::Go("ms-windows-store:"))),
    None,
    Some(("Memory and Startup…", Act::Memory)),
    Some(("Clean Up Windows…", Act::Calm)),
    Some(("Remove Apps…", Act::Remove)),
    Some(("Ask the AI…", Act::Chat)),
    Some(("AI Tokens…", Act::Activity)),
    Some(("Network Monitor…", Act::Network)),
    Some(("Activity Monitor…", Act::Tasks)),
    None,
    Some(("Sleep", Act::Sleep)),
    Some(("Restart…", Act::Restart)),
    Some(("Shut Down and Keep Apps", Act::Keep)),
    Some(("Shut Down…", Act::ShutDown)),
    None,
    Some(("Lock Screen", Act::Lock)),
    None,
    Some(("Glide Settings…", Act::Settings)),
    Some(("Quit Glide", Act::Quit)),
];

/// "28 Dec, 14:00" on this laptop.
pub fn when(at: i64, only_day: bool) -> String {
    const DAY: i64 = 86_400;
    let zone = -crate::ai::midnight(crate::ai::now()).rem_euclid(DAY);
    let zone = if zone < -DAY / 2 { zone + DAY } else { zone };
    let here = at + zone;
    let (_, m, d) = civil(here.div_euclid(DAY));
    let day = format!("{d} {}", &MONTHS[m as usize - 1][..3]);
    let s = here.rem_euclid(DAY);
    if only_day { day } else { format!("{day}, {:02}:{:02}", s / 3600, s / 60 % 60) }
}

/// "28 Dec 2026".
pub fn dated(at: i64) -> String {
    format!("{} {}", when(at, true), civil(at.div_euclid(86_400)).0)
}

/// Year, month and day so many days after 1 January 1970.
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let e = z.rem_euclid(146_097);
    let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365;
    let n = e - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (y + era * 400 + (month <= 2) as i64, month, n - (153 * m + 2) / 5 + 1)
}

#[cfg(test)]
#[test]
fn days_have_dates() {
    assert_eq!((civil(0), civil(20_815), civil(19_782)), ((1970, 1, 1), (2026, 12, 28), (2024, 2, 29)));
}

fn battery_words(b: &crate::sys::Battery, design: Option<u32>) -> (String, String) {
    let time = b.minutes.map(|m| if m >= 60 { format!("{} h {:02} min", m / 60, m % 60) } else { format!("{m} min") });
    let head = match (b.plugged, b.charging) {
        (_, true) => time.map_or("Charging".into(), |t| format!("Full in {t}")),
        (true, _) => "Plugged in".into(),
        _ => time.map_or("On battery".into(), |t| format!("{t} left")),
    };
    let mut more = vec![];
    if b.watts.abs() >= 0.5 {
        more.push(format!("{:.1} W {}", b.watts.abs(), if b.watts > 0.0 { "in" } else { "out" }));
    }
    if let Some(d) = design.filter(|d| *d > 0 && b.full_mwh > 0) {
        more.push(format!("health {:.0}%", (b.full_mwh as f32 / d as f32 * 100.0).min(100.0)));
    }
    (head, more.join("  ·  "))
}

/// The canvas of the dock: the glass at rest, and room for icons to grow and for their names.
pub fn dock_size(s: &State) -> (f32, f32) {
    (s.dock_row(false).width + 240.0, s.shelf() + 92.0)
}

/// Lines of the list of players.
const PLAYERS: usize = 4;

fn players_height(s: &State) -> f32 {
    match home_rows(s).1 {
        0 => 0.0,
        n => 8.0 + 36.0 + 44.0 * n as f32 + 6.0,
    }
}

fn todo_height(rows: usize) -> f32 {
    8.0 + 76.0 + 32.0 * rows as f32 + 6.0
}

/// Lines of things to do and of players, as many as the screen has room for.
fn home_rows(s: &State) -> (usize, usize) {
    fit(s.todo.on(s.day, s.today).len(), if s.players.len() > 1 { s.players.len() } else { 0 }, s.room - 344.0)
}

fn fit(things: usize, players: usize, room: f32) -> (usize, usize) {
    let (mut n, mut k) = (things.min(5), players.min(PLAYERS));
    let height = |n: usize, k: usize| todo_height(n) + if k > 0 { 50.0 + 44.0 * k as f32 } else { 0.0 };
    while height(n, k) > room {
        match (n, k) {
            (_, 3..) => k -= 1,
            (2.., _) => n -= 1,
            (_, 1..) => k = 0,
            _ => break,
        }
    }
    (n, k)
}

/// The last line the list of things can start with.
pub fn todo_last(s: &State) -> usize {
    s.todo.on(s.day, s.today).len().saturating_sub(home_rows(s).0)
}

/// How large the panel wants to be; `None` if there is none.
/// What the island in the menu bar is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Isle {
    /// A few words of Glide itself, or the volume.
    Say,
    /// What another program tells.
    Notice,
    /// What plays: with buttons under the pointer, small otherwise.
    Open,
    Music,
    Timer,
}

pub fn isle(s: &State) -> Option<Isle> {
    let plays = s.media.as_ref().is_some_and(|m| m.playing);
    Some(match () {
        _ if s.toast.is_some() => Isle::Say,
        _ if !s.cfg.island => return None,
        _ if !s.notices.is_empty() => Isle::Notice,
        _ if s.isle_open && s.media.is_some() => Isle::Open,
        _ if plays => Isle::Music,
        _ if s.timer.is_some() => Isle::Timer,
        _ => return None,
    })
}

/// Its size, and which picture it is.
pub fn isle_size(s: &State, what: Isle) -> ((f32, f32), u32) {
    match what {
        Isle::Say => {
            let t = s.toast.as_ref();
            let w = t.map_or(160.0, |t| if t.value.is_some() { 240.0 } else { (t.width + 66.0).clamp(160.0, 460.0) });
            ((w, NOTE), 100 + t.map_or(0, |t| t.symbol))
        }
        Isle::Notice => {
            let n = s.notices.first();
            ((NOTICE, n.map_or(78.0, notice_height)), 0x8000_0000 | n.map_or(0, |n| n.id))
        }
        Isle::Open => ((380.0, if s.media.as_ref().is_some_and(|m| !m.length.is_zero()) { 148.0 } else { 126.0 }), 1),
        Isle::Music => ((s.isle_width + 70.0, BAR - 6.0), 2),
        Isle::Timer => ((92.0, BAR - 6.0), 3),
    }
}
pub const NOTICE: f32 = 400.0;
/// The chat: its size, how wide a line of it may be, how high one is.
pub const CHAT: (f32, f32) = (640.0, 520.0);
pub const SAID: f32 = 470.0;
pub const SAY: f32 = 20.0;
const BUBBLE: u32 = 0xE8BD;
const MIC: u32 = 0xE720;

/// With a line for the reminder and one for the buttons.
fn notice_height(n: &crate::notify::Notice) -> f32 {
    let more = n.hint.as_ref().map_or(0.0, |h| if h.remind.is_some() { 66.0 } else { 38.0 });
    60.0 + 18.0 * n.body.len().max(1) as f32 + more
}

/// About this part of a name, without its middle.
fn middle(name: &str, part: f32) -> String {
    let c: Vec<char> = name.chars().collect();
    // The dots need room, and letters are not all alike.
    let keep = ((c.len() as f32 * part * 0.95) as usize).saturating_sub(2).max(4).min(c.len());
    let end = keep / 2;
    format!("{}…{}", c[..keep - end].iter().collect::<String>().trim_end(), c[c.len() - end..].iter().collect::<String>())
}

/// The words in lines this wide, two at most.
pub fn wrap(text: &str, most: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        let last = lines.len() == 2;
        match lines.last_mut() {
            Some(l) if last || width(&format!("{l} {word}")) <= most => *l = format!("{l} {word}"),
            _ => lines.push(word.into()),
        }
    }
    lines
}

/// A line in the panel of the weather, and the height of its hours and days.
const TIP: f32 = 32.0;
const COLUMN_HIGH: f32 = 98.0;
fn sky_height(s: &State) -> f32 {
    let now = crate::ai::now();
    let known = s.weather.as_ref().filter(|k| !k.stale(now)).map_or(0.0, |k| {
        84.0 + 24.0 + TIP * k.tips(now, false, crate::app::time_text).len() as f32 + 10.0 + 8.0 + 2.0 * (COLUMN_HIGH + 8.0)
    });
    PAD + known + 24.0 + 38.0 + 4.0 + TIP * s.towns.len() as f32 + 30.0 + 24.0 + 30.0 + PAD
}

pub fn panel_size(s: &State) -> Option<(f32, f32)> {
    Some(match (&s.panel, &s.toast) {
        (Some(Panel::Home), _) => (PAD + 336.0 + 16.0 + 252.0 + PAD, PAD + 124.0 + 8.0 + 88.0 + 8.0 + 84.0 + todo_height(home_rows(s).0) + players_height(s) + PAD),
        (Some(Panel::Start), _) => {
            let n = s.found.len();
            let rows = if s.query.trim().is_empty() { CELL * n.min(SHOWN).div_ceil(COLUMNS) as f32 } else { ROW * n.min(ROWS) as f32 };
            (640.0, FIELD + if n > 0 { rows + 12.0 } else { 0.0 })
        }
        (Some(Panel::Menu(key)), _) => {
            let n = s.wins.iter().filter(|w| w.key == *key).count().min(8) as f32;
            (290.0, 12.0 + LINE * (1.0 + n) + menu_lines(s, key).iter().map(|l| if l.is_some() { LINE } else { 9.0 }).sum::<f32>())
        }
        (Some(Panel::Bar(..)), _) => {
            let all = s.bar_lines();
            let most = |f: fn(&crate::menus::Line) -> usize| all.iter().flatten().map(f).max().unwrap_or(0) as f32;
            let w = most(|l| l.name.chars().count()) * 7.4 + most(|l| l.keys.chars().count()) * 7.4 + 66.0;
            (w.clamp(190.0, 460.0), 12.0 + all.iter().map(|l| if l.is_some() { LINE } else { 9.0 }).sum::<f32>())
        }
        (Some(Panel::Downloads), _) => shelf_size(s),
        (Some(Panel::Quick), _) => (372.0, PAD + 62.0 * 3.0 + 6.0 + ROW * 2.0 + 8.0 + 48.0 + 32.0 + 12.0),
        (Some(Panel::Settings), _) => (2.0 * COLUMN + 3.0 * PAD, 842.0),
        (Some(Panel::Activity), _) => (2.0 * COLUMN + 3.0 * PAD, 12.0 + 24.0 + ACTIVITY + PAD),
        (Some(Panel::Network), _) => (2.0 * COLUMN + 3.0 * PAD, NETWORK),
        (Some(Panel::Calm), _) => (2.0 * COLUMN + 3.0 * PAD, 12.0 + 24.0 + 8.0 + OPTION * crate::calm::KINDS.len() as f32 + PAD),
        (Some(Panel::Chat), _) => CHAT,
        (Some(Panel::Weather), _) => (2.0 * COLUMN + 3.0 * PAD, sky_height(s)),
        (Some(Panel::Memory), _) => (2.0 * COLUMN + 3.0 * PAD, WHY + 12.0 + 24.0 + 62.0 + LINE * (crate::memory::SHOWN + IDLE) as f32 + 10.0 + 10.0 + 24.0 + 8.0 + PAD),
        (Some(Panel::System), _) => (240.0, 12.0 + SYSTEM.iter().map(|i| if i.is_some() { LINE } else { 9.0 }).sum::<f32>()),
        (None, _) => return None,
    })
}

/// Which picture the panel shows; another one fades in.
pub fn panel_kind(s: &State) -> u32 {
    match (&s.panel, &s.toast) {
        (Some(Panel::Home), _) => 1,
        (Some(Panel::Start), _) => 2,
        (Some(Panel::Menu(_)), _) => 3,
        (Some(Panel::Quick), _) => 4,
        (Some(Panel::System), _) => 5,
        (Some(Panel::Settings), _) => 6,
        (Some(Panel::Memory), _) => 7,
        (Some(Panel::Calm), _) => 10,
        (Some(Panel::Chat), _) => 12,
        (Some(Panel::Weather), _) => 13,
        (Some(Panel::Downloads), _) => 11 + 1000 * shelf_view(s) as u32 + 10_000 * s.stack_dirs.len() as u32,
        (Some(Panel::Activity), _) => 8,
        (Some(Panel::Network), _) => 9,
        (Some(Panel::Bar(i, sub)), _) => 20 + *i as u32 + sub.map_or(0, |s| 40 * (s as u32 + 1)),
        (_, t) => 100 + t.as_ref().map_or(0, |t| t.symbol),
    }
}

/// The preview above the dock: how many windows, how large each may be, the air around them.
pub const SHOTS: usize = 4;
pub const SHOT: (f32, f32) = (230.0, 140.0);
pub const SHOT_PAD: f32 = 16.0;

/// A window of this size, small.
pub fn shot(w: f32, h: f32) -> (f32, f32) {
    let k = (SHOT.0 / w).min(SHOT.1 / h);
    ((w * k).max(90.0), h * k)
}

pub fn preview_size(s: &State) -> Option<(f32, f32)> {
    s.preview.last().map(|l| (l.at.right() + SHOT_PAD, 34.0 + SHOT.1 + 14.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn with(files: usize, view: u8) -> State {
        let mut s = State::empty(crate::config::Config { stack_view: view, ..Default::default() });
        let names: Vec<String> = (0..files).map(|i| format!("{i}.txt")).collect();
        s.stack = crate::stack::invented(&names.iter().map(String::as_str).collect::<Vec<_>>());
        s
    }
    /// 2026-12: many downloads came as a box of icons, which is not what a Mac does.
    #[test]
    fn downloads_are_a_fan_unless_somebody_chose() {
        for n in [1, 9, 10, 11, 500] {
            assert_eq!(shelf_view(&with(n, 0)), Shelf::Fan);
            assert_eq!(shelf_view(&with(n, 1)), Shelf::Fan);
            assert_eq!(shelf_view(&with(n, 2)), Shelf::Grid);
            assert_eq!(shelf_view(&with(n, 3)), Shelf::List);
            for view in 0..4 {
                let mut s = with(n, view);
                s.stack_dirs = vec!["C:\\Demo\\A".into()];
                assert_ne!(shelf_view(&s), Shelf::Fan);
            }
        }
        assert_eq!(shelf_view(&with(0, 1)), Shelf::Grid);
    }
    /// Whatever the view, the last one leads to the folder and all before it are files.
    #[test]
    fn the_last_one_opens_the_folder() {
        for (n, view) in [(3, 1), (40, 1), (40, 2), (40, 3)] {
            let s = with(n, view);
            let files = if view == 1 { fan_shown(&s) } else { n };
            assert!((0..files).all(|i| stack_act(&s, i) == Act::Download(i)));
            assert_eq!(stack_act(&s, files), Act::Downloads);
        }
    }
    #[test]
    fn a_fan_fits_every_screen() {
        for room in [500.0, 700.0, 1034.0, 1400.0] {
            let mut s = with(40, 1);
            s.room = room;
            let (w, h) = shelf_size(&s);
            assert!(h + s.shelf() < room, "{room}");
            let (dx, _, turn) = bow((fan_shown(&s) + 1) as f32);
            assert!(FAN_AT + dx + 34.0 < w && turn < 0.35);
        }
    }
    #[test]
    fn a_long_name_keeps_its_end() {
        assert_eq!(middle("Report number 41.txt", 0.8), "Report…41.txt");
        assert_eq!(middle("ab", 0.1), "a…b");
    }
    #[test]
    fn words_go_into_two_lines() {
        let w = |t: &str| t.chars().count() as f32;
        assert!(wrap(" \n ", 10.0, w).is_empty());
        assert_eq!(wrap("one two", 10.0, w), ["one two"]);
        // What does not fit stays in the second line, where it is cut off with dots.
        assert_eq!(wrap("one two three four five six", 10.0, w), ["one two", "three four five six"]);
    }
}
