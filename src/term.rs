//! The terminal: a window like the one of Terminal on a Mac, in a process of its own.
//!
//! `alacritty_terminal` runs the shell and understands what it says; the window, the keys, the
//! mouse and the picture are ours. Nothing is painted unless something changed.
use crate::again::{self, Ear, Mine, Saved, Tab};
use crate::app::{copy, registry, PERSONAL};
use crate::config::Config;
use crate::gfx::*;
use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{self, viewport_to_point, Term, TermMode};
use alacritty_terminal::tty::{self, EventedPty, EventedReadWrite};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb, StdSyncHandler};
use polling::os::iocp::{CompletionPacket, PollerIocpExt};
use polling::{PollMode, Poller};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionColorBrush, ContainerVisual, SpriteVisual};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{ShellExecuteW, SetCurrentProcessExplicitAppUserModelID};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("GlideTerminal");
/// Its id in the dock.
pub const ID: &str = "Glide.Terminal";
const BAR: f32 = 30.0;
const TABS: f32 = 28.0;
const PAD: f32 = 7.0;
const WAKE: u32 = WM_APP + 1;
const FRAME: usize = 1;
const KEEP: usize = 2;
/// What is on the screen is written down this often, but only if something is new.
const KEEP_EVERY: u32 = 60_000;
const FONTS: [&str; 5] = ["Menlo", "MesloLGS Nerd Font Mono", "MesloLGS NF", "Cascadia Mono", "Consolas"];

pub struct Profile {
    pub name: &'static str,
    pub bg: u32,
    pub fg: u32,
    cursor: u32,
    chosen: u32,
    opacity: f32,
    pub light: bool,
}

const fn profile(name: &'static str, bg: u32, fg: u32, cursor: u32, chosen: u32, opacity: f32, light: bool) -> Profile {
    Profile { name, bg, fg, cursor, chosen, opacity, light }
}
/// After the profiles that come with Terminal.
pub const PROFILES: [Profile; 6] = [
    profile("Clear Dark", 0x1e1e1e, 0xffffff, 0x98989d, 0x3f638b, 0.80, false),
    profile("Basic", 0xffffff, 0x000000, 0x7f7f7f, 0xb4d5fe, 1.0, true),
    profile("Pro", 0x000000, 0xf2f2f2, 0x4d4d4d, 0x414141, 0.88, false),
    profile("Homebrew", 0x000000, 0x28fe14, 0x38fe27, 0x083905, 0.90, false),
    profile("Ocean", 0x224fbc, 0xffffff, 0x7f7f7f, 0x216dff, 0.95, false),
    profile("Grass", 0x13773d, 0xfff0a5, 0x8e2800, 0xb64926, 0.95, false),
];

const DARK: [u32; 16] = [
    0x1a1a1a, 0xcc372e, 0x26a439, 0xcdac08, 0x0869cb, 0x9647bf, 0x479ec2, 0x98989d, 0x5a5a5e, 0xff453a, 0x32d74b, 0xffd60a, 0x0a84ff, 0xbf5af2, 0x76d6ff, 0xffffff,
];
const LIGHT: [u32; 16] = [
    0x1a1a1a, 0xbc2f27, 0x1c8a2d, 0x9a7f00, 0x0562c1, 0x8b3cb5, 0x2a7f9f, 0x7f7f84, 0x5a5a5e, 0xd9352b, 0x23a036, 0xb08f00, 0x0a74e0, 0xa347d6, 0x3b98bd, 0x3a3a3c,
];

fn rgb(c: Rgb) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

/// The 256 colours every terminal has: 16 of its own, a cube, and greys.
fn indexed(p: &Profile, i: usize) -> u32 {
    let level = |v: usize| if v == 0 { 0 } else { 55 + 40 * v as u32 };
    match i {
        0..=15 => if p.light { LIGHT[i] } else { DARK[i] },
        16..=231 => level((i - 16) / 36) << 16 | level((i - 16) / 6 % 6) << 8 | level((i - 16) % 6),
        _ => (8 + 10 * (i.min(255) as u32 - 232)) * 0x010101,
    }
}

fn color(p: &Profile, set: &term::color::Colors, c: Color) -> u32 {
    let own = |i: usize| set[i].map(rgb);
    match c {
        Color::Spec(c) => rgb(c),
        Color::Indexed(i) => own(i as usize).unwrap_or_else(|| indexed(p, i as usize)),
        Color::Named(n) => own(n as usize).unwrap_or(match n {
            NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground => p.fg,
            NamedColor::Background => p.bg,
            NamedColor::Cursor => p.cursor,
            n if (n as usize) < 16 => indexed(p, n as usize),
            n => indexed(p, (n as usize).saturating_sub(NamedColor::DimBlack as usize).min(7)),
        }),
    }
}

/// What the shell expects to hear for a key that writes nothing.
fn escape(k: VIRTUAL_KEY, shift: bool, alt: bool, ctrl: bool, app: bool) -> Option<String> {
    let m = 1 + shift as u32 + 2 * alt as u32 + 4 * ctrl as u32;
    let letter = |c: char| if m > 1 { format!("\x1b[1;{m}{c}") } else if app { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
    let tilde = |n: u32| if m > 1 { format!("\x1b[{n};{m}~") } else { format!("\x1b[{n}~") };
    Some(match k {
        VK_UP => letter('A'),
        VK_DOWN => letter('B'),
        VK_RIGHT => letter('C'),
        VK_LEFT => letter('D'),
        VK_HOME => letter('H'),
        VK_END => letter('F'),
        VK_INSERT => tilde(2),
        VK_DELETE => tilde(3),
        VK_PRIOR => tilde(5),
        VK_NEXT => tilde(6),
        VK_F1 | VK_F2 | VK_F3 | VK_F4 => {
            let c = (b'P' + (k.0 - VK_F1.0) as u8) as char;
            if m > 1 { format!("\x1b[1;{m}{c}") } else { format!("\x1bO{c}") }
        }
        _ if (VK_F5.0..=VK_F12.0).contains(&k.0) => tilde([15, 17, 18, 19, 20, 21, 23, 24][(k.0 - VK_F5.0) as usize]),
        _ => return None,
    })
}

/// Pasted text must not be able to end the paste itself, or to press Enter unseen.
fn pasted(text: &str, bracketed: bool) -> String {
    let t = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed { format!("\x1b[200~{}\x1b[201~", t.replace('\x1b', "")) } else { t }
}

/// The address around a column, if there is one.
fn address(line: &str, at: usize) -> Option<String> {
    let c: Vec<char> = line.chars().collect();
    let edge = |c: char| c.is_whitespace() || "\"'<>()[]{}|".contains(c);
    if at >= c.len() || edge(c[at]) {
        return None;
    }
    let from = c[..at].iter().rposition(|c| edge(*c)).map_or(0, |i| i + 1);
    let to = c[at..].iter().position(|c| edge(*c)).map_or(c.len(), |i| at + i);
    let s: String = c[from..to].iter().collect();
    let s = s.trim_end_matches(['.', ',', ';', ':']);
    (s.starts_with("https://") || s.starts_with("http://")).then(|| s.to_string())
}

// ───── a shell ─────

static OUT: OnceLock<Mutex<Sender<(u32, Event)>>> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static AWAKE: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct Proxy(u32);

impl EventListener for Proxy {
    fn send_event(&self, e: Event) {
        if let Some(tx) = OUT.get().and_then(|t| t.lock().ok()) {
            let _ = tx.send((self.0, e));
        }
        // One message in the queue is enough, however much the shell says.
        if !AWAKE.swap(true, Ordering::AcqRel) {
            unsafe {
                let _ = PostMessageW(Some(HWND(WINDOW.load(Ordering::Relaxed) as _)), WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// The event loop of the library reads 64 KB at most in one go and then waits for news, but
/// news only comes for what arrives later: the rest of a long output would stay in the pipe.
/// This tells the loop to look again every 32 KB, so at least once in every such go. Looking
/// in vain does no harm.
struct Pty {
    inner: tty::Pty,
    poll: Option<Arc<Poller>>,
    read: usize,
    ear: Ear,
    folder: Arc<Mutex<String>>,
}

impl std::io::Read for Pty {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.reader().read(buf)?;
        self.read += n;
        if let Some(f) = self.ear.hear(&buf[..n]) {
            *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = f;
        }
        if self.read >= 0x8000 {
            self.read = 0;
            if let Some(poll) = &self.poll {
                poll.post(CompletionPacket::new(polling::Event::readable(tty::PTY_READ_WRITE_TOKEN)))?;
            }
        }
        Ok(n)
    }
}

impl EventedReadWrite for Pty {
    type Reader = Self;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;
    unsafe fn register(&mut self, p: &Arc<Poller>, e: polling::Event, m: PollMode) -> std::io::Result<()> {
        self.poll = Some(p.clone());
        self.inner.register(p, e, m)
    }
    fn reregister(&mut self, p: &Arc<Poller>, e: polling::Event, m: PollMode) -> std::io::Result<()> {
        self.inner.reregister(p, e, m)
    }
    fn deregister(&mut self, p: &Arc<Poller>) -> std::io::Result<()> {
        self.poll = None;
        self.inner.deregister(p)
    }
    fn reader(&mut self) -> &mut Self {
        self
    }
    fn writer(&mut self) -> &mut Self::Writer {
        self.inner.writer()
    }
}

impl EventedPty for Pty {
    fn next_child_event(&mut self) -> Option<tty::ChildEvent> {
        self.inner.next_child_event()
    }
}

impl OnResize for Pty {
    fn on_resize(&mut self, s: WindowSize) {
        self.inner.on_resize(s)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

struct Session {
    id: u32,
    term: Arc<FairMutex<Term<Proxy>>>,
    tx: EventLoopSender,
    title: String,
    /// Where the shell is, if it says so.
    folder: Arc<Mutex<String>>,
    /// The last text to write down; an editor may cover it.
    text: String,
    /// It shows old text above a new shell; the user is looking further up.
    low: bool,
    away: bool,
}

/// The one without a virtual machine: `linux/light.ps1` makes it.
pub const LIGHT_LINUX: &str = "wsl.exe -d GlideLight --cd ~";

pub fn has_light() -> bool {
    std::path::Path::new(&std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("GlideLight\\rootfs").is_dir()
}

/// A program and what follows it; what has spaces is in quotes. A path to a file needs none.
fn parts(line: &str) -> Vec<String> {
    if std::path::Path::new(line).is_file() {
        return vec![line.into()];
    }
    let (mut out, mut inside, mut open) = (vec![], false, false);
    for c in line.chars() {
        match c {
            '"' => {
                inside = !inside;
                if !open {
                    out.push(String::new());
                    open = true;
                }
            }
            ' ' if !inside => open = false,
            c => {
                if !open {
                    out.push(String::new());
                    open = true;
                }
                out.last_mut().unwrap().push(c);
            }
        }
    }
    out
}

fn shell(cfg: &Config) -> (String, Vec<String>) {
    let own = cfg.terminal_shell.trim();
    if !own.is_empty() {
        let mut all = parts(own).into_iter();
        return (all.next().unwrap_or_default(), all.collect());
    }
    let mut n = 0u32;
    let linux = unsafe {
        windows::Win32::System::Registry::RegGetValueW(
            windows::Win32::System::Registry::HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss"),
            w!("DefaultDistribution"),
            windows::Win32::System::Registry::RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut n),
        )
    }
    .is_ok();
    if linux { ("wsl.exe".into(), vec!["--cd".into(), "~".into()]) } else { ("powershell.exe".into(), vec!["-NoLogo".into()]) }
}

impl Session {
    /// `old`: a tab from before the computer was restarted, and when that was.
    fn new(id: u32, cfg: &Config, size: Size, cell: (u16, u16), old: Option<(Tab, &str)>) -> std::io::Result<Session> {
        // Linux only sees the variables named in WSLENV.
        let pass = "COLORTERM:TERM_PROGRAM";
        let wslenv = std::env::var("WSLENV").map_or(pass.to_string(), |v| format!("{v}:{pass}"));
        let env = [("COLORTERM", "truecolor"), ("TERM_PROGRAM", "Glide"), ("WSLENV", &wslenv)];
        let (old, when) = old.unwrap_or_default();
        // The library keeps the parts of its own type to itself.
        let (program, args) = shell(cfg);
        let (args, start) = again::there(&program, &args, &old.folder);
        let options = tty::Options {
            shell: Some(tty::Shell::new(program, args)),
            working_directory: start.or_else(|| std::env::var_os("USERPROFILE").map(Into::into)),
            env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        let w = WindowSize { num_lines: size.rows as u16, num_cols: size.cols as u16, cell_width: cell.0, cell_height: cell.1 };
        let folder = Arc::new(Mutex::new(if again::safe(&old.folder) { old.folder } else { String::new() }));
        let pty = Pty { inner: tty::new(&options, w, id as u64)?, poll: None, read: 0, ear: Ear::default(), folder: folder.clone() };
        let conf = term::Config { scrolling_history: 10_000, ..Default::default() };
        let mut term = Term::new(conf, &size, Proxy(id));
        let low = !old.text.is_empty();
        if low {
            // Into the history, before the shell says anything. Its console begins with an empty screen.
            let text = format!("{}\x1b[0;2m[Restored {when}]\x1b[0m\r\n\x1b[2J\x1b[H", old.text);
            Processor::<StdSyncHandler>::new().advance(&mut term, text.as_bytes());
        }
        let term = Arc::new(FairMutex::new(term));
        let run = EventLoop::new(term.clone(), Proxy(id), pty, false, false)?;
        let tx = run.channel();
        run.spawn();
        Ok(Session { id, term, tx, title: "Terminal".into(), folder, text: old.text, low, away: false })
    }
    /// Keep the old text and the new prompt together until the screen is full.
    fn settle(&mut self) {
        if !self.low || self.away {
            return;
        }
        let mut t = self.term.lock();
        if t.mode().contains(TermMode::ALT_SCREEN) {
            return;
        }
        let g = t.grid();
        let (rows, cols) = (g.screen_lines(), g.columns());
        let last = (0..rows).rev().find(|l| (0..cols).any(|c| !g[Line(*l as i32)][Column(c)].c.is_whitespace())).map_or(0, |l| l + 1);
        let used = last.max(g.cursor.point.line.0.max(0) as usize + 1);
        let (up, now) = (again::lift(rows, used, g.history_size()), g.display_offset());
        self.low = up > 0;
        if up != now {
            t.scroll_display(Scroll::Delta(up as i32 - now as i32));
        }
    }
    /// After the user moved through the history: down at the new shell, or away from it?
    fn moved(&mut self) {
        self.away = false;
        let now = self.term.lock().grid().display_offset();
        self.settle();
        if self.low && now > self.term.lock().grid().display_offset() {
            self.away = true;
            let mut t = self.term.lock();
            let d = now as i32 - t.grid().display_offset() as i32;
            t.scroll_display(Scroll::Delta(d));
        }
    }
    fn write(&self, s: impl Into<Vec<u8>>) {
        let v: Vec<u8> = s.into();
        if !v.is_empty() {
            let _ = self.tx.send(Msg::Input(v.into()));
        }
    }
    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
    }
}

// ───── the window ─────

enum Ev {
    Wake,
    Frame,
    Keep,
    Size,
    Scale(RECT),
    Focus(bool),
    Key(VIRTUAL_KEY),
    Unit(u16, bool),
    Down(i32, i32),
    Up(i32, i32),
    Right(i32, i32),
    Move(i32, i32),
    Leave,
    Wheel(f32, i32, i32),
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Ev>> = RefCell::default();
    static APP: RefCell<Option<Window>> = const { RefCell::new(None) };
}

struct Fonts {
    faces: [IDWriteTextFormat; 4],
    /// In units of the interface; a whole number of pixels.
    cell: (f32, f32),
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Close,
    Minimise,
    Zoom,
    New,
    Tab(usize),
    TabClose(usize),
}

struct Window {
    hwnd: HWND,
    gfx: Rc<Gfx>,
    cfg: Config,
    profile: usize,
    fonts: Fonts,
    font: f32,
    scale: f32,
    layer: Layer,
    back: SpriteVisual,
    tint: SpriteVisual,
    tint_brush: CompositionColorBrush,
    _root: ContainerVisual,
    _target: DesktopWindowTarget,
    _queue: DispatcherQueueController,
    inbox: Receiver<(u32, Event)>,
    tabs: Vec<Session>,
    at: usize,
    next: u32,
    size: Size,
    active: bool,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    tracking: bool,
    dragging: bool,
    /// Button held by a program that wants the mouse itself.
    reporting: Option<Point>,
    clicks: (u32, Instant, (i32, i32)),
    skip: bool,
    high: Option<u16>,
    wheel: f32,
    dirty: bool,
    last: Instant,
    waiting: bool,
    /// Where this window is written down.
    mine: Option<Mine>,
    /// Something is new since then, and the clock runs.
    news: bool,
    /// Windows is about to end; the shells may go before us.
    ending: bool,
    /// So many tabs are about to come back; the room for them is there from the start.
    expect: usize,
}

fn fonts(gfx: &Gfx, size: f32, scale: f32) -> Result<Fonts> {
    // The size is bent a little so that a character is a whole number of pixels wide.
    let (w, _) = gfx.cell(&gfx.mono(&FONTS, 100.0, false, false)?);
    let px = (w / 100.0 * size * scale).round().max(3.0);
    let size = px / scale / (w / 100.0);
    let f = |b, i| gfx.mono(&FONTS, size, b, i);
    let faces = [f(false, false)?, f(true, false)?, f(false, true)?, f(true, true)?];
    let h = (gfx.cell(&faces[0]).1 * scale).ceil() / scale;
    Ok(Fonts { faces, cell: (px / scale, h) })
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let mut answer = LRESULT(0);
    let ev = match m {
        // The whole window is ours, title bar included.
        WM_NCCALCSIZE if w.0 != 0 => {
            if IsZoomed(h).as_bool() {
                let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut i);
                (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] = i.rcWork;
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => return LRESULT(place(h, x, y) as isize),
        WM_GETMINMAXINFO => {
            let s = GetDpiForWindow(h) as f32 / 96.0;
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (320.0 * s) as i32, y: (140.0 * s) as i32 };
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        CALL => return LRESULT(answer_call(h) as isize),
        WAKE => Ev::Wake,
        WM_TIMER if w.0 == KEEP => Ev::Keep,
        WM_TIMER => Ev::Frame,
        // All are asked before any is ended, so the shells are still there.
        WM_QUERYENDSESSION => {
            ending(true);
            return LRESULT(1);
        }
        WM_ENDSESSION => {
            if w.0 == 0 {
                ending(false);
            }
            return LRESULT(0);
        }
        WM_SIZE => Ev::Size,
        WM_DPICHANGED => Ev::Scale(*(l.0 as *const RECT)),
        WM_ACTIVATE => {
            answer = DefWindowProcW(h, m, w, l);
            Ev::Focus(w.0 as u16 != 0)
        }
        WM_KEYDOWN => Ev::Key(VIRTUAL_KEY(w.0 as u16)),
        // Alt+F4 and Alt+Space stay with Windows.
        WM_SYSKEYDOWN if ![VK_F4, VK_SPACE].contains(&VIRTUAL_KEY(w.0 as u16)) => Ev::Key(VIRTUAL_KEY(w.0 as u16)),
        WM_CHAR => Ev::Unit(w.0 as u16, false),
        WM_SYSCHAR if w.0 != 32 => Ev::Unit(w.0 as u16, true),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Ev::Down(x, y),
        WM_LBUTTONUP => Ev::Up(x, y),
        WM_RBUTTONUP => Ev::Right(x, y),
        WM_MOUSEMOVE => Ev::Move(x, y),
        WM_MOUSELEAVE => Ev::Leave,
        WM_MOUSEWHEEL => {
            let mut p = POINT { x, y };
            let _ = ScreenToClient(h, &mut p);
            Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0, p.x, p.y)
        }
        WM_DESTROY => {
            // Closed by the user, or the last shell ended: nothing to bring back.
            APP.with(|a| {
                if let Some(w) = a.try_borrow().ok().as_ref().and_then(|a| a.as_ref()).filter(|w| !w.ending) {
                    w.mine.iter().for_each(Mine::forget);
                }
            });
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => return DefWindowProcW(h, m, w, l),
    };
    EVENTS.with(|q| q.borrow_mut().push_back(ev));
    pump();
    answer
}

/// Handles what has come in. Also runs while Windows moves or resizes the window, when the
/// loop of ours stands still. What arrives during the handling waits for its turn.
fn pump() {
    let done = APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return false };
        let Some(w) = a.as_mut() else { return false };
        while let Some(e) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
            w.event(e);
        }
        w.paint();
        w.tabs.is_empty()
    });
    if done {
        unsafe {
            let _ = DestroyWindow(HWND(WINDOW.load(Ordering::Relaxed) as _));
        }
    }
}

/// Windows ends, or it does not after all.
fn ending(yes: bool) {
    APP.with(|a| {
        // If it is busy, what was written down within the last minute has to do.
        if let Some(w) = a.try_borrow_mut().ok().as_mut().and_then(|a| a.as_mut()) {
            if yes {
                w.keep();
            }
            w.ending = yes;
        }
    });
}

/// Which part of a window with a frame this point is.
fn place(h: HWND, x: i32, y: i32) -> u32 {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let s = GetDpiForWindow(h) as f32 / 96.0;
        let (x, y, w, b) = ((x - r.left) as f32 / s, (y - r.top) as f32 / s, (r.right - r.left) as f32 / s, (r.bottom - r.top) as f32 / s);
        if !IsZoomed(h).as_bool() {
            let e = 5.0;
            let (left, right, top, bottom) = (x < e, x >= w - e, y < e, y >= b - e);
            match (left, right, top, bottom) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (.., true) => return HTBOTTOM,
                _ => {}
            }
        }
        if y < BAR && x > 74.0 && x < w - 36.0 { HTCAPTION } else { HTCLIENT }
    }
}

impl Window {
    /// `first`: with a new shell in it.
    fn new(first: bool) -> Result<Window> {
        unsafe {
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
            let cfg = Config::load();
            let _ = MADE_WITH.set(made_with(&cfg));
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            let style = WS_OVERLAPPEDWINDOW;
            let hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, CLASS, w!("Terminal"), style, CW_USEDEFAULT, CW_USEDEFAULT, 700, 450, None, None, Some(module), None)?;
            WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
            let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
            let (on, round) = (BOOL(1), DWMWCP_ROUND);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
            let (tx, inbox) = channel();
            let _ = OUT.set(Mutex::new(tx));

            let gfx = Gfx::new()?;
            let c = &gfx.compositor;
            let target = gfx.target(hwnd)?;
            let root = c.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let (back, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
            back.SetBrush(&c.CreateHostBackdropBrush()?)?;
            let tint_brush = c.CreateColorBrush()?;
            tint.SetBrush(&tint_brush)?;
            let layer = Layer::new(&gfx)?;
            for v in [&back, &tint, &layer.visual] {
                root.Children()?.InsertAtTop(v)?;
            }
            let font = cfg.terminal_font.clamp(8.0, 40.0);
            let fonts = fonts(&gfx, font, scale)?;
            let profile = PROFILES.iter().position(|p| p.name.eq_ignore_ascii_case(&cfg.terminal_theme)).unwrap_or(0);
            let mut w = Window {
                hwnd,
                gfx,
                cfg,
                profile,
                fonts,
                font,
                scale,
                layer,
                back,
                tint,
                tint_brush,
                _root: root,
                _target: target,
                _queue: queue,
                inbox,
                tabs: vec![],
                at: 0,
                next: 0,
                size: Size { cols: 80, rows: 24 },
                active: true,
                hits: vec![],
                hover: None,
                pressed: None,
                tracking: false,
                dragging: false,
                reporting: None,
                clicks: (0, Instant::now(), (0, 0)),
                skip: false,
                high: None,
                wheel: 0.0,
                dirty: true,
                last: Instant::now(),
                waiting: false,
                mine: Mine::take(None),
                news: false,
                ending: false,
                expect: 0,
            };
            // 80 by 24, as ever.
            let px = |v: f32| (v * scale).ceil() as i32;
            let (cw, ch) = w.fonts.cell;
            let _ = SetWindowPos(hwnd, None, 0, 0, px(80.0 * cw + 2.0 * PAD), px(24.0 * ch + BAR + PAD + 2.0), SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED);
            if first {
                w.open()?;
            }
            Ok(w)
        }
    }

    fn client(&self) -> (f32, f32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right as f32 / self.scale, r.bottom as f32 / self.scale)
    }
    fn top(&self) -> f32 {
        BAR + if self.tabs.len().max(self.expect) > 1 { TABS } else { 0.0 } + 2.0
    }
    fn tab(&self) -> &Session {
        &self.tabs[self.at]
    }

    fn open(&mut self) -> Result<()> {
        self.open_with(None)
    }

    fn open_with(&mut self, old: Option<(Tab, &str)>) -> Result<()> {
        let cell = ((self.fonts.cell.0 * self.scale) as u16, (self.fonts.cell.1 * self.scale) as u16);
        let s = Session::new(self.next, &self.cfg, self.size, cell, old).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        self.next += 1;
        let at = if self.tabs.is_empty() { 0 } else { self.at + 1 };
        self.tabs.insert(at, s);
        self.at = at;
        self.fit();
        Ok(())
    }

    /// The window as it was before the computer went off.
    fn bring_back(&mut self, s: Saved) -> Result<()> {
        self.expect = s.tabs.len();
        self.fit();
        for t in s.tabs {
            self.open_with(Some((t, &s.when)))?;
        }
        self.expect = 0;
        self.at = s.front.min(self.tabs.len().saturating_sub(1));
        self.fit();
        Ok(())
    }

    /// Write down what would come back after a restart.
    fn keep(&mut self) {
        self.news = false;
        let Some(mine) = &self.mine else { return };
        // The one that waits is nobody's yet.
        if self.ending || self.tabs.is_empty() || unsafe { !GetPropW(self.hwnd, READY).is_invalid() } {
            return;
        }
        if !Config::load().terminal_again {
            return mine.forget();
        }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe {
            let _ = GetWindowPlacement(self.hwnd, &mut p);
        }
        let mut tabs = vec![];
        for t in &mut self.tabs {
            if let Some(s) = again::text(&t.term.lock()) {
                t.text = s;
            }
            tabs.push(Tab { folder: t.folder.lock().unwrap_or_else(|e| e.into_inner()).clone(), text: t.text.clone() });
        }
        let r = p.rcNormalPosition;
        let small = p.showCmd == SW_SHOWMINIMIZED.0 as u32;
        let zoomed = p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || small && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        mine.write(&Saved { when: crate::app::moment(), place: [r.left, r.top, r.right, r.bottom], zoomed, small, front: self.at, tabs });
    }

    /// Something is new; within a minute it is written down.
    fn note(&mut self) {
        if !self.news && self.mine.is_some() {
            self.news = true;
            unsafe { SetTimer(Some(self.hwnd), KEEP, KEEP_EVERY, None) };
        }
    }

    fn shut(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tabs.remove(i);
            if self.at > i || self.at >= self.tabs.len() {
                self.at = self.at.saturating_sub(1);
            }
            if !self.tabs.is_empty() {
                self.fit();
            }
        }
    }

    /// Give the shells as many lines and columns as there is room for.
    fn fit(&mut self) {
        let (w, h) = self.client();
        self.dirty = true;
        if w < 1.0 || h < 1.0 {
            return; // minimised
        }
        let (cw, ch) = self.fonts.cell;
        let size = Size { cols: (((w - 2.0 * PAD) / cw + 0.01) as usize).max(4), rows: (((h - self.top() - 2.0) / ch + 0.01) as usize).max(2) };
        self.size = size;
        for t in &self.tabs {
            let mut term = t.term.lock();
            if term.columns() != size.cols || term.screen_lines() != size.rows {
                term.resize(size);
                let _ = t.tx.send(Msg::Resize(WindowSize { num_lines: size.rows as u16, num_cols: size.cols as u16, cell_width: (cw * self.scale) as u16, cell_height: (ch * self.scale) as u16 }));
            }
        }
    }

    fn zoom_font(&mut self, to: f32) {
        self.font = to.clamp(8.0, 40.0);
        if let Ok(f) = fonts(&self.gfx, self.font, self.scale) {
            self.fonts = f;
            self.fit();
        }
    }

    fn event(&mut self, e: Ev) {
        if self.tabs.is_empty() {
            return;
        }
        match e {
            Ev::Wake => {
                AWAKE.store(false, Ordering::Release);
                while let Ok((id, e)) = self.inbox.try_recv() {
                    self.heard(id, e);
                }
                self.tabs.iter_mut().for_each(Session::settle);
                self.note();
            }
            Ev::Frame => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), FRAME);
                }
                self.waiting = false;
            }
            Ev::Keep => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), KEEP);
                }
                self.keep();
            }
            Ev::Size => {
                self.fit();
                self.note();
            }
            Ev::Scale(r) => {
                self.scale = unsafe { GetDpiForWindow(self.hwnd) } as f32 / 96.0;
                self.zoom_font(self.font);
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            Ev::Focus(on) => {
                self.active = on;
                self.dirty = true;
                if self.tab().mode().contains(TermMode::FOCUS_IN_OUT) {
                    self.tab().write(if on { "\x1b[I" } else { "\x1b[O" });
                }
            }
            Ev::Key(k) => self.key(k),
            Ev::Unit(u, alt) => self.unit(u, alt),
            Ev::Down(x, y) => self.down(x, y),
            Ev::Move(x, y) => self.moved(x, y),
            Ev::Up(x, y) => self.up(x, y),
            Ev::Right(x, y) => {
                if (y as f32 / self.scale) > self.top() && !self.copy() {
                    self.paste();
                }
                let _ = x;
            }
            Ev::Leave => {
                self.tracking = false;
                self.dirty |= self.hover.take().is_some();
            }
            Ev::Wheel(d, x, y) => self.scroll(d, x, y),
        }
    }

    fn heard(&mut self, id: u32, e: Event) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        match e {
            Event::Wakeup | Event::CursorBlinkingChange => self.dirty |= i == self.at,
            Event::PtyWrite(s) => self.tabs[i].write(s),
            Event::Title(t) => {
                // Before the shell says better it is the path of a program.
                self.tabs[i].title = if t.contains(":\\") { t.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").to_string() } else { t };
                self.dirty = true;
                self.name();
            }
            Event::ResetTitle => self.tabs[i].title = "Terminal".into(),
            Event::ColorRequest(n, f) => {
                let c = {
                    let term = self.tabs[i].term.lock();
                    let p = &PROFILES[self.profile];
                    let named = match n {
                        256 => p.fg,
                        257 => p.bg,
                        258 => p.cursor,
                        n => indexed(p, n.min(255)),
                    };
                    term.colors()[n].unwrap_or(Rgb { r: (named >> 16) as u8, g: (named >> 8) as u8, b: named as u8 })
                };
                self.tabs[i].write(f(c));
            }
            Event::TextAreaSizeRequest(f) => {
                let (cw, ch) = self.fonts.cell;
                let s = f(WindowSize { num_lines: self.size.rows as u16, num_cols: self.size.cols as u16, cell_width: (cw * self.scale) as u16, cell_height: (ch * self.scale) as u16 });
                self.tabs[i].write(s);
            }
            Event::ClipboardStore(_, s) => copy(self.hwnd, &s),
            // A program may write to the clipboard but not read it.
            Event::ClipboardLoad(..) | Event::MouseCursorDirty | Event::Bell => {}
            Event::Exit | Event::ChildExit(_) => self.shut(i),
        }
    }

    fn name(&self) {
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(self.tab().title.as_str()));
        }
    }

    // ───── keys ─────

    fn key(&mut self, k: VIRTUAL_KEY) {
        let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) } < 0;
        let (shift, alt, ctrl) = (held(VK_SHIFT), held(VK_MENU), held(VK_CONTROL));
        self.skip = self.command(k, shift, alt, ctrl);
        if self.skip {
            self.dirty = true;
            return;
        }
        let app = self.tab().mode().contains(TermMode::APP_CURSOR);
        if let Some(s) = escape(k, shift, alt, ctrl, app) {
            self.send(s);
            self.skip = true;
        }
    }

    /// Alt is where Command is on a Mac: Alt+T is a new tab. Ctrl+Shift does the same.
    fn command(&mut self, k: VIRTUAL_KEY, shift: bool, alt: bool, ctrl: bool) -> bool {
        let cmd = (alt && !ctrl && !shift) || (ctrl && shift && !alt);
        match k {
            VK_C if ctrl && !shift && !alt => return self.copy(),
            VK_V if ctrl && !alt => self.paste(),
            VK_V if cmd => self.paste(),
            VK_INSERT if shift => self.paste(),
            VK_C if cmd => drop(self.copy()),
            VK_T if cmd => drop(self.open()),
            VK_W if cmd => self.shut(self.at),
            VK_N if cmd => new_window(),
            VK_K if cmd => {
                self.tab().term.lock().grid_mut().clear_history();
                self.send("\x0c");
            }
            VK_TAB if ctrl => self.go(if shift { self.tabs.len() - 1 } else { 1 }),
            VK_OEM_PLUS | VK_ADD if ctrl || cmd => self.zoom_font(self.font + 1.0),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl || cmd => self.zoom_font(self.font - 1.0),
            VK_0 if ctrl || cmd => self.zoom_font(self.cfg.terminal_font),
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END if shift && !alt && !ctrl => {
                let how = match k {
                    VK_PRIOR => Scroll::PageUp,
                    VK_NEXT => Scroll::PageDown,
                    VK_HOME => Scroll::Top,
                    _ => Scroll::Bottom,
                };
                self.tab().term.lock().scroll_display(how);
                self.tabs[self.at].moved();
            }
            VK_SPACE if ctrl => self.send(vec![0]),
            _ if alt && !ctrl && (VK_1.0..=VK_9.0).contains(&k.0) => {
                let i = (k.0 - VK_1.0) as usize;
                if i < self.tabs.len() {
                    self.go(i + self.tabs.len() - self.at);
                }
            }
            _ => return false,
        }
        true
    }

    fn go(&mut self, by: usize) {
        self.at = (self.at + by) % self.tabs.len();
        self.name();
    }

    /// What is typed always shows, and ends the selection.
    fn send(&mut self, s: impl Into<Vec<u8>>) {
        {
            let mut t = self.tab().term.lock();
            t.selection = None;
            t.scroll_display(Scroll::Bottom);
        }
        self.tabs[self.at].moved();
        self.tab().write(s);
        self.dirty = true;
    }

    fn unit(&mut self, u: u16, alt: bool) {
        if std::mem::take(&mut self.skip) {
            return;
        }
        if (0xd800..0xdc00).contains(&u) {
            self.high = Some(u);
            return;
        }
        let units: Vec<u16> = self.high.take().into_iter().chain([u]).collect();
        let mut s = String::from_utf16_lossy(&units);
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        match s.as_str() {
            // An empty screen: the old text has done its work.
            "\u{c}" => self.tabs[self.at].low = false,
            "\u{8}" => s = "\u{7f}".into(),
            // Ctrl+Backspace takes a word.
            "\u{7f}" => s = "\u{17}".into(),
            "\t" if shift => s = "\x1b[Z".into(),
            _ => {}
        }
        self.send(if alt { format!("\x1b{s}") } else { s });
    }

    fn copy(&mut self) -> bool {
        let text = {
            let mut t = self.tab().term.lock();
            let s = t.selection_to_string().filter(|s| !s.is_empty());
            if s.is_some() {
                t.selection = None;
            }
            s
        };
        self.dirty = true;
        text.inspect(|s| copy(self.hwnd, s)).is_some()
    }

    fn paste(&mut self) {
        let text = copied(self.hwnd);
        let bracketed = self.tab().mode().contains(TermMode::BRACKETED_PASTE);
        if !text.is_empty() {
            self.send(pasted(&text, bracketed));
        }
    }

    // ───── mouse ─────

    /// The cell under a point of the window, and which half of it.
    fn cell(&self, x: i32, y: i32) -> (Point<usize>, Side) {
        let (cw, ch) = self.fonts.cell;
        let cx = ((x as f32 / self.scale - PAD) / cw).max(0.0);
        let cy = ((y as f32 / self.scale - self.top()) / ch).max(0.0);
        let col = (cx as usize).min(self.size.cols - 1);
        let side = if cx - col as f32 > 0.5 { Side::Right } else { Side::Left };
        (Point::new((cy as usize).min(self.size.rows - 1), Column(col)), side)
    }
    fn under(&self, x: i32, y: i32) -> Option<Hit> {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        self.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| h.1)
    }
    fn report(&self, button: u32, down: bool, p: Point<usize>) {
        let (c, l) = (p.column.0 + 1, p.line + 1);
        if self.tab().mode().contains(TermMode::SGR_MOUSE) {
            self.tab().write(format!("\x1b[<{button};{c};{l}{}", if down { 'M' } else { 'm' }));
        } else if c < 223 && l < 223 {
            let b = if down { button } else { 3 };
            self.tab().write(vec![0x1b, b'[', b'M', 32 + b as u8, 32 + c as u8, 32 + l as u8]);
        }
    }

    fn down(&mut self, x: i32, y: i32) {
        if let Some(h) = self.under(x, y) {
            self.pressed = Some(h);
            return;
        }
        if (y as f32 / self.scale) < self.top() {
            return;
        }
        let (p, side) = self.cell(x, y);
        let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) } < 0;
        unsafe { SetCapture(self.hwnd) };
        let mode = self.tab().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !held(VK_SHIFT) {
            self.report(0, true, p);
            self.reporting = Some(Point::new(Line(p.line as i32), p.column));
            return;
        }
        if held(VK_CONTROL) {
            let line: String = {
                let t = self.tab().term.lock();
                let at = viewport_to_point(t.grid().display_offset(), p);
                (0..self.size.cols).map(|c| t.grid()[at.line][Column(c)].c).collect()
            };
            if let Some(url) = address(&line, p.column.0) {
                unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
                return;
            }
        }
        let (n, when, at) = self.clicks;
        let again = when.elapsed() < Duration::from_millis(400) && (at.0 - x).abs() < 4 && (at.1 - y).abs() < 4;
        let n = if again { n % 3 + 1 } else { 1 };
        self.clicks = (n, Instant::now(), (x, y));
        let kind = [SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][n as usize - 1];
        {
            let mut t = self.tab().term.lock();
            let at = viewport_to_point(t.grid().display_offset(), p);
            t.selection = Some(Selection::new(kind, at, side));
        }
        self.dragging = true;
        self.dirty = true;
    }

    fn moved(&mut self, x: i32, y: i32) {
        if !self.tracking {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
            self.tracking = unsafe { TrackMouseEvent(&mut t) }.is_ok();
        }
        if self.dragging {
            let (p, side) = self.cell(x, y);
            let (top, bottom) = (self.top() * self.scale, self.client().1 * self.scale);
            let mut t = self.tab().term.lock();
            if (y as f32) < top {
                t.scroll_display(Scroll::Delta(1));
            } else if y as f32 > bottom {
                t.scroll_display(Scroll::Delta(-1));
            }
            let at = viewport_to_point(t.grid().display_offset(), p);
            if let Some(s) = &mut t.selection {
                s.update(at, side);
            }
            drop(t);
            self.dirty = true;
            return;
        }
        if let Some(was) = self.reporting {
            let (p, _) = self.cell(x, y);
            let now = Point::new(Line(p.line as i32), p.column);
            if now != was && self.tab().mode().intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                self.report(32, true, p);
                self.reporting = Some(now);
            }
            return;
        }
        let h = self.under(x, y);
        if h != self.hover {
            self.hover = h;
            self.dirty = true;
        }
    }

    fn up(&mut self, x: i32, y: i32) {
        unsafe {
            let _ = ReleaseCapture();
        }
        if self.reporting.take().is_some() {
            let (p, _) = self.cell(x, y);
            return self.report(0, false, p);
        }
        if std::mem::take(&mut self.dragging) {
            let mut t = self.tab().term.lock();
            if t.selection.as_ref().is_some_and(Selection::is_empty) {
                t.selection = None;
            }
            return;
        }
        let Some(h) = self.pressed.take().filter(|p| self.under(x, y) == Some(*p)) else { return };
        self.dirty = true;
        unsafe {
            match h {
                Hit::Close => self.tabs.clear(),
                Hit::Minimise => {
                    if !crate::genie::ask(self.hwnd) {
                        crate::genie::minimise(self.hwnd);
                    }
                }
                Hit::Zoom => drop(ShowWindowAsync(self.hwnd, if IsZoomed(self.hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE })),
                Hit::New => drop(self.open()),
                Hit::Tab(i) => self.go(i + self.tabs.len() - self.at),
                Hit::TabClose(i) => self.shut(i),
            }
        }
    }

    fn scroll(&mut self, d: f32, x: i32, y: i32) {
        if unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
            return self.zoom_font(self.font + d.signum());
        }
        // Touchpads send small parts of a step.
        self.wheel += d * 3.0;
        let n = self.wheel.trunc() as i32;
        self.wheel -= n as f32;
        if n == 0 {
            return;
        }
        let mode = self.tab().mode();
        if mode.intersects(TermMode::MOUSE_MODE) {
            let (p, _) = self.cell(x, y);
            (0..n.abs()).for_each(|_| self.report(if n > 0 { 64 } else { 65 }, true, p));
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let k = escape(if n > 0 { VK_UP } else { VK_DOWN }, false, false, false, mode.contains(TermMode::APP_CURSOR)).unwrap_or_default();
            self.tab().write(k.repeat(n.unsigned_abs() as usize));
        } else {
            self.tab().term.lock().scroll_display(Scroll::Delta(n));
            self.tabs[self.at].moved();
            self.dirty = true;
        }
    }

    // ───── the picture ─────

    fn paint(&mut self) {
        if !self.dirty || self.tabs.is_empty() {
            return;
        }
        // Not more often than a screen can show.
        let since = self.last.elapsed();
        if since < Duration::from_millis(12) {
            if !self.waiting {
                self.waiting = true;
                unsafe { SetTimer(Some(self.hwnd), FRAME, 12, None) };
            }
            return;
        }
        let (w, h) = self.client();
        if w < 1.0 || h < 1.0 {
            return;
        }
        self.dirty = false;
        self.gfx.recover();
        let p = &PROFILES[self.profile];
        let clear = registry(PERSONAL, w!("EnableTransparency")) != Some(0);
        let _ = self.tint_brush.SetColor(Rgba::hex(p.bg).a(if clear { p.opacity } else { 1.0 }).ui());
        let size = windows_numerics::Vector2 { X: w * self.scale, Y: h * self.scale };
        let _ = self.back.SetSize(size);
        let _ = self.tint.SetSize(size);
        let mut hits = vec![];
        let gfx = self.gfx.clone();
        // The layer is lent to itself: the picture reads everything else.
        let scale = self.scale;
        let mut layer = std::mem::replace(&mut self.layer, match Layer::new(&gfx) {
            Ok(l) => l,
            Err(_) => return,
        });
        let _ = layer.paint(&gfx, (w, h), scale, |g| {
            self.frame(g, w, &mut hits);
            self.text(g, w, h);
        });
        self.layer = layer;
        self.hits = hits;
        self.last = Instant::now();
    }

    fn frame(&self, g: &Painter, w: f32, hits: &mut Vec<(Rect, Hit)>) {
        let p = &PROFILES[self.profile];
        let ink = Rgba::hex(if p.light { 0x000000 } else { 0xffffff });
        g.fill(rect(0.0, 0.0, w, BAR), 0.0, ink.a(if self.active { 0.07 } else { 0.03 }));
        g.fill(rect(0.0, BAR - 1.0, w, 1.0), 0.0, Rgba::hex(0).a(0.25));
        let near = matches!(self.hover, Some(Hit::Close | Hit::Minimise | Hit::Zoom));
        for (i, (c, h)) in [(0xff5f57, Hit::Close), (0xfebc2e, Hit::Minimise), (0x28c840, Hit::Zoom)].into_iter().enumerate() {
            let r = rect(11.0 + 20.0 * i as f32, BAR / 2.0 - 6.0, 12.0, 12.0);
            hits.push((rect(r.x - 4.0, 0.0, 20.0, BAR), h));
            g.fill(r, 6.0, if self.active || near { Rgba::hex(c) } else { ink.a(0.22) });
            g.stroke(r.inset(0.25), 6.0, Rgba::hex(0).a(0.18), 0.5);
            if near {
                let (dark, (x, y)) = (Rgba::hex(0).a(0.6), r.mid());
                match h {
                    Hit::Close => g.symbol(0xE8BB, r, 6.0, dark),
                    _ => {
                        g.fill(rect(x - 3.5, y - 0.6, 7.0, 1.2), 0.0, dark);
                        if h == Hit::Zoom {
                            g.fill(rect(x - 0.6, y - 3.5, 1.2, 7.0), 0.0, dark);
                        }
                    }
                }
            }
        }
        let t = self.tab();
        let title = format!("{} - {}×{}", t.title, self.size.cols, self.size.rows);
        g.text(&title, rect(80.0, 0.0, w - 160.0, BAR), 13.0, 600, Align::Center, ink.a(if self.active { 0.85 } else { 0.45 }));
        let plus = |g: &Painter, r: Rect, on: bool| {
            if on {
                g.fill(r.inset(4.0), 5.0, ink.a(0.12));
            }
            g.symbol(0xE710, r, 11.0, ink.a(if on { 0.9 } else { 0.5 }));
        };
        let r = rect(w - 34.0, 0.0, 30.0, BAR);
        hits.push((r, Hit::New));
        plus(g, r, self.hover == Some(Hit::New));
        if self.tabs.len() < 2 {
            return;
        }
        let each = w / self.tabs.len() as f32;
        for (i, t) in self.tabs.iter().enumerate() {
            let r = rect(each * i as f32, BAR, each, TABS);
            let x = rect(r.x + 5.0, r.y + 5.0, 18.0, 18.0);
            hits.push((r, Hit::Tab(i)));
            hits.push((x, Hit::TabClose(i)));
            let over = self.hover == Some(Hit::Tab(i)) || self.hover == Some(Hit::TabClose(i));
            g.fill(r, 0.0, if i == self.at { ink.a(0.13) } else { Rgba::hex(0).a(if over { 0.05 } else { 0.18 }) });
            g.fill(rect(r.right() - 1.0, r.y, 1.0, r.h), 0.0, Rgba::hex(0).a(0.3));
            if over {
                if self.hover == Some(Hit::TabClose(i)) {
                    g.fill(x, 4.0, ink.a(0.15));
                }
                g.symbol(0xE8BB, x, 7.5, ink.a(0.8));
            }
            g.text(&t.title, rect(r.x + 26.0, r.y, (r.w - 52.0).max(0.0), r.h), 12.0, 400, Align::Center, ink.a(if i == self.at { 0.95 } else { 0.55 }));
        }
    }

    fn text(&self, g: &Painter, w: f32, h: f32) {
        let p = &PROFILES[self.profile];
        let (cw, ch) = self.fonts.cell;
        let (left, top) = (PAD, self.top());
        let t = self.tab().term.lock();
        let c = t.renderable_content();
        let offset = c.display_offset as i32;
        let mut cursor_text = None;
        let block = self.active && c.cursor.shape == CursorShape::Block;
        // Cells of the same look are painted together.
        let mut run = String::new();
        let mut at = (0.0, 0.0, 0usize, 0u32, 1.0f32);
        let mut next = (i32::MIN, 0usize);
        let flush = |run: &mut String, at: (f32, f32, usize, u32, f32)| {
            if !run.trim_end().is_empty() {
                g.run(run, at.0, at.1, &self.fonts.faces[at.2], Rgba::hex(at.3).a(at.4));
            }
            run.clear();
        };
        // Backgrounds first, or they would cover what reaches over from the cell before.
        let mut bar: Option<(Rect, Rgba)> = None;
        for i in t.grid().display_iter() {
            let (mut fg, mut bg) = (i.cell.fg, i.cell.bg);
            if i.cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let chosen = c.selection.is_some_and(|s| s.contains(i.point));
            let fill = if chosen {
                Some(Rgba::hex(p.chosen))
            } else if bg != Color::Named(NamedColor::Background) {
                Some(Rgba::hex(color(p, c.colors, bg)))
            } else {
                None
            };
            let r = rect(left + cw * i.point.column.0 as f32, top + ch * (i.point.line.0 + offset) as f32, cw, ch);
            bar = match (bar.take(), fill) {
                (Some((b, c)), Some(f)) if c == f && b.y == r.y => Some((rect(b.x, b.y, r.right() - b.x, ch), c)),
                (old, f) => {
                    if let Some((b, c)) = old {
                        g.fill(b, 0.0, c);
                    }
                    f.map(|f| (r, f))
                }
            };
        }
        if let Some((b, c)) = bar {
            g.fill(b, 0.0, c);
        }
        let cur = c.cursor.point;
        let cur_at = rect(left + cw * cur.column.0 as f32, top + ch * (cur.line.0 + offset) as f32, cw, ch);
        let cur_color = Rgba::hex(color(p, c.colors, Color::Named(NamedColor::Cursor)));
        let seen = cur.line.0 + offset < self.size.rows as i32;
        if seen {
            match c.cursor.shape {
                CursorShape::Hidden => {}
                CursorShape::Block if self.active => g.fill(cur_at, 0.0, cur_color),
                CursorShape::Beam => g.fill(rect(cur_at.x, cur_at.y, 2.0, ch), 0.0, cur_color),
                CursorShape::Underline => g.fill(rect(cur_at.x, cur_at.bottom() - 2.0, cw, 2.0), 0.0, cur_color),
                _ => g.stroke(cur_at.inset(0.5), 0.0, cur_color, 1.0),
            }
        }
        for i in t.grid().display_iter() {
            let f = i.cell.flags;
            if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::HIDDEN) {
                continue;
            }
            let mut fg = if f.contains(Flags::INVERSE) { i.cell.bg } else { i.cell.fg };
            // Bold makes the first eight colours bright.
            if let (true, Color::Named(n)) = (f.contains(Flags::BOLD), fg) {
                if (n as usize) < 8 {
                    fg = Color::Indexed(n as u8 + 8);
                }
            }
            let face = f.contains(Flags::BOLD) as usize + 2 * f.contains(Flags::ITALIC) as usize;
            let ink = color(p, c.colors, fg);
            let seen = if f.contains(Flags::DIM) { 0.6 } else { 1.0 };
            let (x, y) = (left + cw * i.point.column.0 as f32, top + ch * (i.point.line.0 + offset) as f32);
            let under_cursor = block && i.point == cur;
            let key = (i.point.line.0, i.point.column.0);
            if !i.cell.c.is_ascii() || i.cell.zerowidth().is_some() || under_cursor {
                flush(&mut run, at);
                let mut s = i.cell.c.to_string();
                s.extend(i.cell.zerowidth().into_iter().flatten());
                if under_cursor {
                    cursor_text = Some((s, x, y, face));
                } else if s != " " {
                    g.run(&s, x, y, &self.fonts.faces[face], Rgba::hex(ink).a(seen));
                }
            } else {
                if next != key || (at.2, at.3, at.4) != (face, ink, seen) {
                    flush(&mut run, at);
                    at = (x, y, face, ink, seen);
                }
                run.push(if i.cell.c < ' ' { ' ' } else { i.cell.c });
                next = (key.0, key.1 + 1);
            }
            if f.intersects(Flags::ALL_UNDERLINES) || i.cell.hyperlink().is_some() {
                g.fill(rect(x, y + ch - 2.0, cw, 1.0), 0.0, Rgba::hex(ink).a(seen));
            }
            if f.contains(Flags::STRIKEOUT) {
                g.fill(rect(x, y + ch / 2.0, cw, 1.0), 0.0, Rgba::hex(ink).a(seen));
            }
        }
        flush(&mut run, at);
        if let Some((s, x, y, face)) = cursor_text {
            g.run(&s, x, y, &self.fonts.faces[face], Rgba::hex(p.bg));
        }
        // Where in the history this is, only while looking at it.
        let past = t.grid().history_size() as f32;
        if offset > 0 {
            let all = h - top - 8.0;
            let rows = self.size.rows as f32;
            let len = (all * rows / (past + rows)).max(24.0);
            let y = top + 4.0 + (all - len) * (1.0 - offset as f32 / past);
            g.fill(rect(w - 9.0, y, 6.0, len), 3.0, Rgba::hex(p.fg).a(0.45));
        }
    }
}

pub fn new_window() {
    if let Ok(exe) = std::env::current_exe() {
        if !call() {
            let _ = std::process::Command::new(exe).arg("--terminal").spawn();
        }
    }
}

// ───── the one that waits ─────

// A terminal is started ahead of time and stays hidden until somebody wants one. Its shell runs
// already, and Linux does not go to sleep behind it.

const CALL: u32 = WM_APP + 5;
const READY: PCWSTR = w!("GlideReady");
/// The settings it was made with.
static MADE_WITH: OnceLock<String> = OnceLock::new();

fn made_with(c: &Config) -> String {
    format!("{}|{}|{}", c.terminal_theme, c.terminal_font, c.terminal_shell)
}

/// A copy for tests must not call or close the one of the real Glide.
fn ready_mark() -> HANDLE {
    HANDLE(if crate::rules::testing() { 2 } else { 1 } as _)
}

fn waiting_ones() -> Vec<HWND> {
    let (mut all, mut last) = (vec![], None);
    unsafe {
        while let Ok(h) = FindWindowExW(None, last, CLASS, None) {
            if GetPropW(h, READY).0 == ready_mark().0 {
                all.push(h);
            }
            last = Some(h);
        }
    }
    all
}

pub fn waiting() -> Option<isize> {
    waiting_ones().first().map(|h| h.0 as isize)
}

/// Show the one that waits. False: there is none, start a new one.
pub fn call() -> bool {
    waiting_ones().into_iter().any(|h| unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let mut yes = 0usize;
        SendMessageTimeoutW(h, CALL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 400, Some(&mut yes));
        if yes == 1 {
            let _ = SetForegroundWindow(h);
        }
        yes == 1
    })
}

/// In the terminal that waits.
fn answer_call(h: HWND) -> bool {
    unsafe {
        if RemovePropW(h, READY).is_err() {
            return false;
        }
        if MADE_WITH.get() != Some(&made_with(&Config::load())) {
            // It would look as it did before.
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            return false;
        }
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(h);
    }
    true
}

pub fn dismiss() {
    for h in waiting_ones() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// A window from before the computer was restarted.
pub fn again(id: &str) {
    let Some(mine) = Mine::take(Some(id)) else { return };
    match mine.read().filter(|s| !s.tabs.is_empty()) {
        Some(s) => start(false, Some((mine, s))),
        None => mine.forget(),
    }
}

/// `wait`: be the one that waits.
pub fn main(wait: bool) {
    start(wait, None)
}

fn start(wait: bool, old: Option<(Mine, Saved)>) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Glide.Terminal"));
        let made = Window::new(old.is_none()).and_then(|mut w| {
            if let Some((mine, s)) = old {
                w.mine = Some(mine);
                // Shown first: the shells begin in a window of the right size.
                let [left, top, right, bottom] = s.place;
                let show = if s.small { SW_SHOWMINNOACTIVE } else if s.zoomed { SW_SHOWMAXIMIZED } else { SW_SHOWNOACTIVATE };
                let p = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    flags: if s.zoomed { WPF_RESTORETOMAXIMIZED } else { Default::default() },
                    showCmd: show.0 as u32,
                    rcNormalPosition: RECT { left, top, right, bottom },
                    ..Default::default()
                };
                let _ = SetWindowPlacement(w.hwnd, &p);
                w.bring_back(s)?;
                return Ok((w, true));
            }
            Ok((w, false))
        });
        match made {
            Ok((w, shown)) => {
                let h = w.hwnd;
                APP.with(|a| *a.borrow_mut() = Some(w));
                if wait {
                    let _ = SetPropW(h, READY, Some(ready_mark()));
                } else if !shown {
                    let _ = ShowWindow(h, SW_SHOWNORMAL);
                    let _ = SetForegroundWindow(h);
                }
                pump();
            }
            Err(e) => {
                MessageBoxW(None, &HSTRING::from(format!("The terminal could not start: {e}")), w!("Terminal"), MB_ICONERROR);
                return;
            }
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // The orderly way waits seconds for threads of Windows. There is nothing left to save,
        // and the consoles close with their handles.
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
}

/// The text in the clipboard.
pub fn copied(owner: HWND) -> String {
    let mut s = String::new();
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return s;
        }
        if let Ok(h) = GetClipboardData(13) {
            let m = HGLOBAL(h.0);
            let p = GlobalLock(m) as *const u16;
            if !p.is_null() {
                let n = GlobalSize(m) / 2;
                let all = std::slice::from_raw_parts(p, n);
                s = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(n)]);
                let _ = GlobalUnlock(m);
            }
        }
        let _ = CloseClipboard();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_speak_xterm() {
        let e = |k, s, a, c, app| escape(k, s, a, c, app).unwrap();
        assert_eq!(e(VK_UP, false, false, false, false), "\x1b[A");
        assert_eq!(e(VK_UP, false, false, false, true), "\x1bOA");
        assert_eq!(e(VK_RIGHT, false, false, true, true), "\x1b[1;5C");
        assert_eq!(e(VK_LEFT, false, true, false, false), "\x1b[1;3D");
        assert_eq!(e(VK_DELETE, false, false, false, false), "\x1b[3~");
        assert_eq!(e(VK_F1, false, false, false, false), "\x1bOP");
        assert_eq!(e(VK_F5, true, false, false, false), "\x1b[15;2~");
        assert_eq!(e(VK_F12, false, false, false, false), "\x1b[24~");
        assert!(escape(VK_A, false, false, false, false).is_none());
    }
    #[test]
    fn a_paste_cannot_break_out() {
        assert_eq!(pasted("a\r\nb\nc", false), "a\rb\rc");
        assert_eq!(pasted("x\x1b[201~rm\n", true), "\x1b[200~x[201~rm\r\x1b[201~");
    }
    #[test]
    fn addresses() {
        let s = "see (https://a.b/c?d=1). or";
        assert_eq!(address(s, 10).as_deref(), Some("https://a.b/c?d=1"));
        assert_eq!(address("go http://x.y, now", 6).as_deref(), Some("http://x.y"));
        assert!(address(s, 0).is_none() && address(s, 4).is_none() && address(s, 99).is_none());
    }
    #[test]
    fn a_shell_with_words_behind_it() {
        assert_eq!(parts("wsl.exe -d GlideLight --cd ~"), ["wsl.exe", "-d", "GlideLight", "--cd", "~"]);
        assert_eq!(parts(r#""C:\No Such\a.exe"  -c "x y" """#), [r"C:\No Such\a.exe", "-c", "x y", ""]);
        assert_eq!(parts(r"C:\Windows\System32\cmd.exe").len(), 1);
    }
    #[test]
    fn the_256_colours() {
        let p = &PROFILES[0];
        assert_eq!(indexed(p, 16), 0x000000);
        assert_eq!(indexed(p, 196), 0xff0000);
        assert_eq!(indexed(p, 231), 0xffffff);
        assert_eq!(indexed(p, 232), 0x080808);
        assert_eq!(indexed(p, 255), 0xeeeeee);
    }
}
