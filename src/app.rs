//! The state, the windows, and the loop that ties them together.
//!
//! A window procedure only writes down what happened; everything is handled afterwards, one
//! thing at a time. While something moves the loop follows the compositor frame by frame,
//! otherwise it sleeps.
use crate::apps::{self, Entry, Image, Job, Win};
use crate::config::{self, Config};
use crate::dock;
use crate::expose::Expose;
use crate::gfx::*;
use crate::keys::{self, Hot};
use crate::lights;
use crate::menus;
use crate::nap;
use crate::media::{self, Media};
use crate::net::{self, Net};
use crate::slides::{self, Slides};
use crate::spring::Spring;
use crate::sys::{self, Battery, Load};
use crate::taskbar::{self, Strip};
use crate::touch::{self, Gesture};
use crate::views::{self, Act, Opt, Theme, Ui, BAR};
use crate::watch::Cmd;
use crate::widgets::{self, Board};
use crate::{audio, query};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::ContainerVisual;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{ABE_BOTTOM, ABE_TOP};
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Msg {
    Hot(Hot),
    Volume(f32, bool),
    /// The same, but nobody asked: a new device.
    VolumeQuiet(f32, bool),
    Media(Option<Media>),
    /// A program that does not do what the buttons say.
    Mute(String),
    Net(Net),
    Apps(Vec<Entry>),
    Icon(Option<Image>, String),
    DesignCapacity(u32),
    Say(String),
    Touch(Gesture),
    /// Things in the bin.
    Bin(i64),
    Ai(Box<crate::ai::Ai>),
    Watch(Box<crate::watch::Report>),
    /// Something new on the network; whether it is bad.
    Alert(String, bool),
}

static INBOX: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
static WINDOW: AtomicIsize = AtomicIsize::new(0);
const WAKE: u32 = WM_APP + 1;
const PRETEND: u32 = WM_APP + 2;

/// From any thread.
pub fn post(m: Msg) {
    if crate::demo::stops(&m) {
        return;
    }
    if let Some(tx) = INBOX.get().and_then(|t| t.lock().ok()) {
        let _ = tx.send(m);
    }
    wake();
}

fn wake() {
    unsafe {
        let _ = PostMessageW(Some(HWND(WINDOW.load(Ordering::Relaxed) as _)), WAKE, WPARAM(0), LPARAM(0));
    }
}

enum Ev {
    Move(i32, i32),
    Leave,
    Down(i32, i32),
    Up(i32, i32),
    RightUp(i32, i32),
    Wheel(f32),
    Char(char),
    Key(u16),
    Blur,
    Shell(u32, isize),
    Tick,
    ToastOver,
    Settle,
    Edge,
    Screen,
    Theme,
    Power,
    Brightness(u8),
    Explorer,
    /// A click on the widgets.
    Board(i32, i32),
    /// The windows of one program are laid out: pointer, click, key, and it lost the keyboard.
    OverMove(i32, i32),
    OverClick(i32, i32),
    OverKey(u16),
    OverBlur,
    /// Tests cannot touch the touchpad.
    Pretend(usize),
    Close,
}

thread_local!(static EVENTS: RefCell<VecDeque<Ev>> = RefCell::default());

struct Codes {
    shell: u32,
    explorer: u32,
}
static CODES: OnceLock<Codes> = OnceLock::new();

const TICK: usize = 1;
const TOAST: usize = 2;
/// Explorer puts its taskbar back once or twice after it was told to hide it.
const SETTLE: usize = 3;
/// Looks where the pointer is and whether the window in front fills the screen.
const EDGE: usize = 4;
const CHARGER: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
const PANEL_BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let ev = match m {
        WM_MOUSEMOVE => Ev::Move(x, y),
        WM_MOUSELEAVE => Ev::Leave,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Ev::Down(x, y),
        WM_LBUTTONUP => Ev::Up(x, y),
        WM_RBUTTONUP => Ev::RightUp(x, y),
        WM_MOUSEWHEEL => Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0),
        WM_CHAR => match char::from_u32(w.0 as u32) {
            Some(c) => Ev::Char(c),
            None => return LRESULT(0),
        },
        WM_KEYDOWN => Ev::Key(w.0 as u16),
        WM_ACTIVATE if w.0 as u16 == 0 => Ev::Blur,
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER if w.0 == TICK => Ev::Tick,
        WM_TIMER if w.0 == TOAST => Ev::ToastOver,
        WM_TIMER if w.0 == EDGE => Ev::Edge,
        WM_TIMER => Ev::Settle,
        WM_DISPLAYCHANGE | WM_DPICHANGED => Ev::Screen,
        WM_SETTINGCHANGE if w.0 as u32 == SPI_SETWORKAREA.0 => Ev::Screen,
        // Explorer's answer to a change of the touchpad settings, one for each.
        WM_SETTINGCHANGE if l.0 != 0 && PCWSTR(l.0 as _).as_wide() == w!("SettingsCacheChangeMessage").as_wide() => return LRESULT(0),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => Ev::Theme,
        WM_POWERBROADCAST => {
            let p = l.0 as *const POWERBROADCAST_SETTING;
            if w.0 as u32 == PBT_POWERSETTINGCHANGE && !p.is_null() && (*p).PowerSetting == PANEL_BRIGHTNESS && (*p).DataLength >= 4 {
                Ev::Brightness((*p).Data[0])
            } else {
                Ev::Power
            }
        }
        WM_QUERYENDSESSION => return LRESULT(1),
        WM_ENDSESSION if w.0 != 0 => {
            // The process may be gone as soon as this returns.
            taskbar::restore();
            touch::restore(false);
            Ev::Close
        }
        WM_CLOSE => Ev::Close,
        WAKE => return LRESULT(0),
        PRETEND if std::env::var_os("GLIDE_HOME").is_some() => Ev::Pretend(w.0),
        _ => match CODES.get() {
            Some(c) if m == c.shell => Ev::Shell(w.0 as u32, l.0),
            Some(c) if m == c.explorer => Ev::Explorer,
            _ => return DefWindowProcW(h, m, w, l),
        },
    };
    EVENTS.with(|q| q.borrow_mut().push_back(ev));
    // Sent messages are handled inside GetMessageW without it returning.
    if InSendMessage().as_bool() {
        wake();
    }
    match m {
        WM_POWERBROADCAST => LRESULT(1),
        WM_SETTINGCHANGE | WM_ACTIVATE | WM_DISPLAYCHANGE => {
            wake();
            DefWindowProcW(h, m, w, l)
        }
        _ => LRESULT(0),
    }
}

const BOARD: PCWSTR = w!("GlideWidgets");

unsafe extern "system" fn board_procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_LBUTTONUP => {
            EVENTS.with(|q| q.borrow_mut().push_back(Ev::Board(l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)));
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(h, m, w, l),
    }
}

const OVER: PCWSTR = w!("GlideExpose");

unsafe extern "system" fn over_procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let ev = match m {
        WM_MOUSEMOVE => Ev::OverMove(x, y),
        WM_LBUTTONUP | WM_RBUTTONUP => Ev::OverClick(x, y),
        WM_KEYDOWN => Ev::OverKey(w.0 as u16),
        WM_ACTIVATE if w.0 as u16 == 0 => Ev::OverBlur,
        WM_CLOSE => Ev::OverBlur,
        _ => return DefWindowProcW(h, m, w, l),
    };
    EVENTS.with(|q| q.borrow_mut().push_back(ev));
    wake();
    LRESULT(0)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Panel {
    Home,
    Start,
    Quick,
    System,
    Settings,
    Memory,
    Activity,
    Network,
    /// A menu of the program in front; a line of it that has a menu of its own.
    Bar(usize, Option<usize>),
    Menu(String),
}

#[derive(Clone, Debug)]
pub enum Found {
    App(usize),
    Sum(String),
    Timer(u64),
    Page(&'static str, &'static str),
    Web,
}

pub struct Toast {
    pub symbol: u32,
    pub text: String,
    pub value: Option<f32>,
    pub color: Option<Rgba>,
    pub width: f32,
}

pub struct Group {
    pub key: String,
    pub wins: Vec<isize>,
    pub scale: Spring,
    pub hop: Spring,
    /// Wants attention.
    pub calls: bool,
}

/// Everything a view may look at.
pub struct State {
    pub cfg: Config,
    pub dark: bool,
    pub panel: Option<Panel>,
    pub toast: Option<Toast>,
    pub battery: Battery,
    pub design: Option<u32>,
    pub load: Load,
    pub brightness: Option<u8>,
    pub mode: Option<usize>,
    pub refresh: Option<(u32, u32, u32)>,
    pub volume: f32,
    pub mute: bool,
    pub media: Option<Media>,
    /// Why there is none.
    pub no_media: Option<String>,
    pub net: Net,
    pub entries: Vec<Entry>,
    pub icons: HashMap<String, Option<Image>>,
    wanted: RefCell<HashSet<String>>,
    pub wins: Vec<Win>,
    pub groups: Vec<Group>,
    /// Launchpad, desktop and bin, which are always in the dock.
    pub ends: [Spring; 3],
    /// The open menu hangs from the menu bar, not above the dock.
    pub menu_from_bar: bool,
    pub front: isize,
    pub timer: Option<(SystemTime, u64)>,
    pub time: String,
    pub clock: (u16, u16),
    /// How full the system disk is.
    pub disk: f32,
    pub bin: i64,
    pub memory: crate::memory::Memory,
    pub menus: Vec<menus::Menu>,
    /// `None` until read, or if there is no Claude Code.
    pub ai: Option<Box<crate::ai::Ai>>,
    pub traffic: crate::traffic::Traffic,
    pub watch: Box<crate::watch::Report>,
    /// The page of the network panel.
    pub tab: usize,
    /// Something about the network nobody looked at yet.
    pub unseen: bool,
    /// Windows nobody used for a while: title, minutes.
    pub idle: Vec<(isize, String, u64)>,
    /// The window they belong to.
    pub menus_of: isize,
    /// Program file and entry of what has windows.
    pub owners: Vec<(String, String)>,
    /// Starts with Windows.
    pub login: bool,
    /// There is a light Linux to choose.
    pub light: bool,
    pub date: String,
    pub today: (i32, i32, i32),
    pub month: (i32, i32),
    pub query: String,
    pub query_width: f32,
    pub found: Vec<Found>,
    pub chosen: usize,
    pub armed: Option<Act>,
    pub replaced: bool,
    pub peek: bool,
    drag: Option<(Act, f32)>,
}

impl State {
    /// Seconds left, and which part of the whole that is.
    pub fn timer_left(&self) -> Option<(u64, f32)> {
        let (end, total) = self.timer?;
        let left = end.duration_since(SystemTime::now()).unwrap_or_default().as_secs_f32();
        Some((left.ceil() as u64, left / total.max(1) as f32))
    }
    pub fn dragged(&self, a: &Act) -> Option<f32> {
        self.drag.as_ref().filter(|d| d.0 == *a).map(|d| d.1)
    }
    /// Dividing lines: before the programs that are not pinned, and before the bin.
    pub fn dock_breaks(&self) -> Vec<usize> {
        let (pins, all) = (self.cfg.pins.len(), self.groups.len());
        if pins < all { vec![pins + 1, all + 1] } else { vec![all + 1] }
    }
    pub fn icon(&self) -> f32 {
        self.cfg.dock_size.clamp(28.0, 72.0)
    }
    pub fn shelf(&self) -> f32 {
        dock::shelf(self.icon())
    }
    pub fn dock_row(&self, now: bool) -> dock::Row {
        let s = |s: &Spring| if now { s.pos } else { 1.0 };
        let scales: Vec<f32> = [s(&self.ends[0])].into_iter().chain(self.groups.iter().map(|g| s(&g.scale))).chain([s(&self.ends[1]), s(&self.ends[2])]).collect();
        dock::row(&scales, &self.dock_breaks(), self.icon())
    }
    /// The lines of the open menu.
    pub fn bar_lines(&self) -> &[Option<menus::Line>] {
        let Some(Panel::Bar(i, sub)) = &self.panel else { return &[] };
        let Some(m) = self.menus.get(*i) else { return &[] };
        match sub.and_then(|s| m.lines.get(s)?.as_ref()) {
            Some(l) => &l.sub,
            None => &m.lines,
        }
    }
    /// The program file, if it is a plain one.
    pub fn file_of(&self, key: &str) -> Option<String> {
        if apps::is_path(key) {
            return Some(key.into());
        }
        self.entries.iter().find(|e| e.id == key).map(|e| e.exe.clone()).filter(|e| apps::is_path(e))
    }
    pub fn name(&self, key: &str) -> String {
        match key {
            views::TRASH => return "Bin".into(),
            views::LAUNCHPAD => return "Apps".into(),
            views::DOCK => return "Dock".into(),
            _ => {}
        }
        self.entries.iter().find(|e| e.id == key).map(|e| e.name.clone()).unwrap_or_else(|| if apps::is_path(key) { apps::stem(key) } else { key.into() })
    }
    /// A view found no icon for this.
    pub fn want(&self, key: &str) {
        self.wanted.borrow_mut().insert(key.into());
    }
}

const PAGES: [(&str, &str); 12] = [
    ("Display", "ms-settings:display"),
    ("Sound", "ms-settings:sound"),
    ("Bluetooth & devices", "ms-settings:bluetooth"),
    ("Wi-Fi", "ms-settings:network-wifi"),
    ("Power & battery", "ms-settings:powersleep"),
    ("Installed apps", "ms-settings:appsfeatures"),
    ("Startup apps", "ms-settings:startupapps"),
    ("Windows Update", "ms-settings:windowsupdate"),
    ("Storage", "ms-settings:storagesense"),
    ("Personalization", "ms-settings:personalization"),
    ("Touchpad", "ms-settings:devices-touchpad"),
    ("Night light", "ms-settings:nightlight"),
];

fn search(text: &str, entries: &[Entry], cfg: &Config) -> Vec<Found> {
    let uses = |e: &Entry| cfg.uses.get(&e.id).copied().unwrap_or(0);
    if text.trim().is_empty() {
        let mut all: Vec<usize> = (0..entries.len()).collect();
        all.sort_by_key(|&i| {
            let e = &entries[i];
            (std::cmp::Reverse(uses(e)), cfg.pins.iter().position(|p| *p == e.id).unwrap_or(usize::MAX))
        });
        all.truncate(views::SHOWN);
        return all.into_iter().map(Found::App).collect();
    }
    let mut out = vec![];
    if let Some(v) = query::calc(text) {
        out.push(Found::Sum(v));
    }
    if let Some(t) = query::timer(text) {
        out.push(Found::Timer(t));
    }
    let apps = entries.iter().enumerate().filter_map(|(i, e)| Some((query::score(text, &e.name)? + uses(e).min(60) as i32, Found::App(i))));
    let pages = PAGES.iter().filter_map(|(n, u)| Some((query::score(text, n)? - 45, Found::Page(n, u))));
    let mut ranked: Vec<_> = apps.chain(pages).collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    // Scattered letters only count when nothing better was found.
    if ranked.first().is_some_and(|r| r.0 >= 150) {
        ranked.retain(|r| r.0 >= 105);
    }
    let room = views::ROWS - 1 - out.len();
    out.extend(ranked.into_iter().take(room).map(|r| r.1));
    out.push(Found::Web);
    out
}

pub fn registry(key: PCWSTR, name: impl Param<PCWSTR>) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) }.ok().ok().map(|_| v)
}
pub const PERSONAL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

fn local_time(date: bool) -> String {
    let mut buf = [0u16; 80];
    let n = unsafe {
        match date {
            true => GetDateFormatEx(None, ENUM_DATE_FORMATS_FLAGS(0), None, w!("ddd d MMM"), Some(&mut buf), None),
            false => GetTimeFormatEx(None, TIME_NOSECONDS, None, None, Some(&mut buf)),
        }
    };
    String::from_utf16_lossy(&buf[..(n - 1).max(0) as usize])
}

fn today() -> (i32, i32, i32) {
    let t = unsafe { GetLocalTime() };
    (t.wYear as i32, t.wMonth as i32, t.wDay as i32)
}

fn hands() -> (u16, u16) {
    let t = unsafe { GetLocalTime() };
    (t.wHour, t.wMinute)
}

pub fn copy(owner: HWND, text: &str) {
    unsafe {
        let s: Vec<u16> = text.encode_utf16().chain([0]).collect();
        if OpenClipboard(Some(owner)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, s.len() * 2) {
            let p = GlobalLock(m) as *mut u16;
            if !p.is_null() {
                p.copy_from_nonoverlapping(s.as_ptr(), s.len());
                let _ = GlobalUnlock(m);
                let _ = SetClipboardData(13, Some(HANDLE(m.0))); // CF_UNICODETEXT
            }
        }
        let _ = CloseClipboard();
    }
}

fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}

fn class_of(h: HWND) -> String {
    let mut name = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut name) }.max(0) as usize;
    String::from_utf16_lossy(&name[..n])
}

/// Bring a window to the front. Windows only allows that to whoever had the last input.
fn to_front(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        if SetForegroundWindow(h).as_bool() && GetForegroundWindow() == h {
            return;
        }
        keys::press(&[(keys::NOTHING, true), (keys::NOTHING, false)]);
        if SetForegroundWindow(h).as_bool() && GetForegroundWindow() == h {
            return;
        }
        let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(GetForegroundWindow(), None));
        if other != 0 && other != me && AttachThreadInput(me, other, true).as_bool() {
            let _ = SetForegroundWindow(h);
            let _ = AttachThreadInput(me, other, false);
        }
    }
}

/// The window that is in front while Task view is open.
const TASK_VIEW: &str = "XamlExplorerHostIslandWindow";

const DOCK: usize = 0;
const PANEL: usize = 1;
const MENU: usize = 2;
/// Between the dock and the edge below it.
const FLOAT: f32 = 6.0;

fn icon_spring() -> Spring {
    Spring::new(1.0, 28.0, 0.9)
}

pub struct App {
    st: State,
    gfx: Rc<Gfx>,
    glass: [Glass; 3],
    hits: [Vec<(Rect, Act)>; 3],
    dirty: [bool; 3],
    theme: Theme,
    show: HWND,
    input: HWND,
    root: ContainerVisual,
    corners: Vec<Layer>,
    _target: DesktopWindowTarget,
    _queue: DispatcherQueueController,
    inbox: Receiver<Msg>,
    screen: RECT,
    scale: f32,
    hover: Option<(usize, Act)>,
    pressed: Option<Act>,
    mouse: Option<(f32, f32)>,
    region: Vec<[i32; 5]>,
    hidden: bool,
    calm: bool,
    known: HashMap<isize, String>,
    before: isize,
    top: Option<Strip>,
    strip: Option<Strip>,
    /// Where on the resting dock the pointer is or was last.
    at: f32,
    on_dock: bool,
    /// A dock that hides is out at the moment.
    dock_up: bool,
    board: Option<Board>,
    over: Option<Expose>,
    watcher: Sender<Cmd>,
    /// Somebody sees the numbers of the network.
    looks: bool,
    pages: Option<Slides>,
    /// The order of the pages.
    lane: Vec<isize>,
    /// The terminal that waits, and when there may be another one.
    ready: Option<isize>,
    ready_from: Instant,
    /// The window in front reaches the top edge, the bottom edge.
    lean: (bool, bool),
    /// The menu bar is out although it hides, and how long the pointer has waited for it.
    bar_up: bool,
    waited: u32,
    /// Minimised to show the desktop, the front one first.
    swept: Vec<isize>,
    /// Something fills the screen, nobody can see the desktop.
    covered: bool,
    replace: bool,
    /// Somebody puts everything back if this process dies.
    guarded: bool,
    /// Middle of what the open menu belongs to.
    menu_x: f32,
    /// When each window was last in front.
    used: HashMap<isize, Instant>,
    was_front: isize,
    ticks: u32,
    settling: u32,
    quit: bool,
    audio: Sender<audio::Cmd>,
    media: Sender<media::Cmd>,
    net: Sender<net::Cmd>,
    apps: Sender<Job>,
    light: Sender<u8>,
}

pub const CLASS: PCWSTR = w!("GlideInput");

fn screen() -> (RECT, RECT, f32) {
    unsafe {
        let m = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (i.rcMonitor, i.rcWork, x as f32 / 96.0)
    }
}

impl App {
    pub fn new(cfg: Config, replace: bool) -> Result<App> {
        unsafe {
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
            let _ = CODES.set(Codes { shell: RegisterWindowMessageW(w!("SHELLHOOK")), explorer: RegisterWindowMessageW(w!("TaskbarCreated")) });
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            let (scr, _, scale) = screen();
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
            let (w, h) = (scr.right - scr.left, scr.bottom - scr.top);
            // One window shows everything and lets clicks through, the other takes the clicks
            // and is cut to the islands. Neither is ever resized while something moves.
            let show = CreateWindowExW(ex | WS_EX_TRANSPARENT | WS_EX_LAYERED, w!("Static"), w!("Glide"), WS_POPUP, scr.left, scr.top, w, h, None, None, Some(module), None)?;
            let input = CreateWindowExW(ex, CLASS, w!("Glide"), WS_POPUP, scr.left, scr.top, w, h, None, None, Some(module), None)?;
            SetWindowRgn(input, Some(CreateRectRgn(0, 0, 0, 0)), false);
            let on: BOOL = true.into();
            DwmSetWindowAttribute(show, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4)?;
            WINDOW.store(input.0 as isize, Ordering::Relaxed);
            let (tx, inbox) = channel();
            let _ = INBOX.set(Mutex::new(tx));

            let gfx = Gfx::new()?;
            let target = gfx.target(show)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let (sw, sh) = ((scr.right - scr.left) as f32 / scale, (scr.bottom - scr.top) as f32 / scale);
            let glass = [
                Glass::new(&gfx, rect(sw / 2.0 - 150.0, sh + 30.0, 300.0, 62.0), Kind::Dock)?,
                Glass::new(&gfx, rect(sw / 2.0 - 100.0, 40.0, 200.0, 44.0), Kind::Panel)?,
                Glass::new(&gfx, rect(0.0, -BAR, sw, BAR), Kind::Bar)?,
            ];
            for i in [MENU, DOCK, PANEL] {
                root.Children()?.InsertAtTop(&glass[i].root)?;
            }

            let _ = RegisterShellHookWindow(input);
            let _ = RegisterPowerSettingNotification(HANDLE(input.0), &PANEL_BRIGHTNESS, DEVICE_NOTIFY_WINDOW_HANDLE);
            let _ = RegisterPowerSettingNotification(HANDLE(input.0), &CHARGER, DEVICE_NOTIFY_WINDOW_HANDLE);
            SetTimer(Some(input), TICK, 2000, None);

            let day = today();
            let st = State {
                dark: true,
                panel: None,
                toast: None,
                battery: sys::battery(),
                design: None,
                load: Load::default(),
                brightness: sys::brightness(),
                mode: sys::power_mode(),
                refresh: sys::refresh(),
                volume: 0.0,
                mute: false,
                media: None,
                no_media: None,
                net: Net::default(),
                entries: vec![],
                icons: HashMap::new(),
                wanted: RefCell::default(),
                wins: vec![],
                groups: vec![],
                ends: [icon_spring(); 3],
                menu_from_bar: false,
                front: GetForegroundWindow().0 as isize,
                timer: None,
                time: local_time(false),
                clock: hands(),
                disk: sys::disk(),
                bin: 0,
                memory: Default::default(),
                menus: vec![],
                ai: None,
                traffic: Default::default(),
                watch: Default::default(),
                tab: 0,
                unseen: false,
                idle: vec![],
                menus_of: 0,
                owners: vec![],
                login: crate::login(),
                light: crate::term::has_light(),
                date: local_time(true),
                today: day,
                month: (day.0, day.1),
                query: String::new(),
                query_width: 0.0,
                found: vec![],
                chosen: 0,
                armed: None,
                replaced: false,
                peek: false,
                drag: None,
                cfg,
            };
            let mut app = App {
                theme: Theme::new(true, true, 0),
                st,
                gfx,
                glass,
                hits: Default::default(),
                dirty: [true; 3],
                show,
                input,
                root,
                corners: vec![],
                _target: target,
                _queue: queue,
                inbox,
                screen: scr,
                scale,
                hover: None,
                pressed: None,
                mouse: None,
                region: vec![],
                hidden: false,
                calm: false,
                known: HashMap::new(),
                before: 0,
                top: None,
                strip: None,
                at: 0.0,
                on_dock: false,
                dock_up: false,
                board: None,
                over: None,
                watcher: crate::watch::start(),
                looks: false,
                pages: None,
                lane: vec![],
                ready: None,
                ready_from: Instant::now() + Duration::from_secs(3),
                lean: (false, false),
                bar_up: false,
                waited: 0,
                swept: vec![],
                covered: false,
                replace,
                guarded: false,
                menu_x: 0.0,
                used: HashMap::new(),
                was_front: 0,
                ticks: 0,
                settling: 0,
                quit: false,
                audio: audio::start(),
                media: media::start(),
                net: {
                    crate::ai::start();
                    net::start()
                },
                apps: apps::start(),
                light: sys::brightness_thread(),
            };
            if crate::demo::on() {
                crate::demo::fill(&mut app.st);
                app.st.traffic.points = (0..crate::traffic::POINTS - 40).map(crate::demo::point).collect();
            }
            app.st.load.read();
            app.read_theme();
            let _ = app.apps.send(Job::List);
            sys::read_design_capacity();
            if replace {
                // Without a guard the taskbar and the touchpad stay as they are.
                app.guarded = taskbar::start_guard();
                app.st.replaced = app.st.cfg.replace_taskbar && app.guarded && taskbar::hide();
                app.set_gestures();
                app.reserve();
                keys::take(app.st.cfg.take_keys);
            }
            app.set_corners();
            app.set_lights();
            nap::set(app.replace && app.st.cfg.nap);
            app.reserve_top();
            let _ = app.apps.send(Job::CountBin);
            let class = WNDCLASSW { lpfnWndProc: Some(board_procedure), hInstance: module, lpszClassName: BOARD, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            RegisterClassW(&class);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(over_procedure), lpszClassName: OVER, ..class });
            app.set_board();
            app.place_windows();
            let _ = ShowWindow(show, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(input, SW_SHOWNOACTIVATE);
            // For looking at a panel without touching anything.
            match std::env::var("GLIDE_SHOW").as_deref() {
                Ok("home") => app.st.panel = Some(Panel::Home),
                Ok("start") => app.st.panel = Some(Panel::Start),
                Ok("settings") => app.st.panel = Some(Panel::Settings),
                Ok("memory") => app.act(Act::Memory),
                Ok("activity") => app.act(Act::Activity),
                Ok("network") => {
                    app.act(Act::Network);
                    app.st.tab = std::env::var("GLIDE_TAB").ok().and_then(|t| t.parse().ok()).unwrap_or(0);
                }
                Ok("system") => app.st.panel = Some(Panel::System),
                Ok("quick") => app.st.panel = Some(Panel::Quick),
                Ok("menu") => app.st.panel = Some(Panel::Menu("Microsoft.Windows.Explorer".into())),
                _ => {}
            }
            app.st.query = std::env::var("GLIDE_QUERY").unwrap_or_default();
            app.find();
            Ok(app)
        }
    }

    pub fn run(mut self) {
        let mut m = MSG::default();
        let mut last = Instant::now();
        while !self.quit {
            self.update();
            unsafe {
                if self.moving() {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                    // Ends with the next frame of the compositor, or at once if the screen is off.
                    let before = Instant::now();
                    if DwmFlush().is_err() || before.elapsed() < Duration::from_micros(300) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let dt = last.elapsed().as_secs_f32().min(1.0 / 30.0);
                    last = Instant::now();
                    self.step(if self.calm { 10.0 } else { dt });
                } else {
                    if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                        break;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                    last = Instant::now();
                }
            }
        }
        self.over = None;
        self.pages = None;
        self.board = None;
        self.strip = None;
        self.top = None;
        crate::term::dismiss();
        touch::listen(false);
        touch::restore(true);
        taskbar::restore();
        self.st.cfg.save();
    }

    /// Black where a round screen would end, over everything but what is truly full screen.
    fn set_corners(&mut self) {
        if let Ok(all) = self.root.Children() {
            self.corners.drain(..).for_each(|l| drop(all.Remove(&l.visual)));
        }
        if !self.st.cfg.corners {
            return;
        }
        const R: f32 = 14.0;
        let w = (self.screen.right - self.screen.left) as f32;
        for left in [true, false] {
            let made = (|| {
                let mut l = Layer::new(&self.gfx)?;
                // A thick line around a round screen, of which only the corner is in the picture.
                l.paint(&self.gfx, (R, R), self.scale, |p| {
                    let x = if left { 0.0 } else { R - 100.0 };
                    p.stroke(rect(x, 0.0, 100.0, 100.0).inset(-R / 2.0), R * 1.5, Rgba(0.0, 0.0, 0.0, 1.0), R);
                })?;
                let x = if left { 0.0 } else { w - (R * self.scale).ceil() };
                l.visual.SetOffset(windows_numerics::Vector3 { X: x, Y: 0.0, Z: 0.0 })?;
                self.root.Children()?.InsertAtTop(&l.visual)?;
                Ok::<_, Error>(l)
            })();
            self.corners.extend(made);
        }
    }

    /// The buttons of other windows; not while only trying things out beside the taskbar.
    fn set_lights(&self) {
        if self.replace {
            self.leave_buttons();
            lights::show(self.st.cfg.lights);
        }
    }

    fn leave_buttons(&self) {
        let off = &self.st.cfg.lights_off;
        lights::leave(self.st.wins.iter().filter(|w| off.contains(&w.key)).map(|w| w.hwnd).collect());
    }

    /// There is a window for widgets only if there are widgets.
    fn set_board(&mut self) {
        let c = &self.st.cfg;
        if !(c.widget_clock || c.widget_calendar || c.widget_system || c.widget_music || c.widget_ai) {
            self.board = None;
            return;
        }
        if self.board.is_none() {
            self.board = Board::new(&self.gfx, BOARD).ok();
        }
        if let Some(b) = &mut self.board {
            b.look(&self.theme);
            b.place(self.screen, self.scale, self.st.cfg.widgets_left);
        }
    }

    fn board_changed(&mut self, which: &[usize]) {
        if let Some(b) = &mut self.board {
            which.iter().for_each(|i| b.dirty[*i] = true);
        }
    }

    fn icons_moving(&self) -> bool {
        self.st.ends.iter().chain(self.st.groups.iter().map(|g| &g.scale)).any(|s| !s.resting())
    }

    fn moving(&self) -> bool {
        self.glass.iter().any(Glass::moving) || self.icons_moving() || self.st.groups.iter().any(|g| !g.hop.resting()) || self.board.as_ref().is_some_and(Board::moving) || self.over.as_ref().is_some_and(Expose::moving) || self.pages.is_some()
    }

    fn step(&mut self, dt: f32) {
        for g in &mut self.glass {
            g.step(dt);
            let _ = g.apply(self.scale);
        }
        if let Some(b) = &mut self.board {
            b.step(dt);
        }
        if let Some(s) = &mut self.pages {
            s.step(dt);
            if s.over() {
                self.pages = None;
            }
        }
        if let Some(o) = &mut self.over {
            o.step(dt);
            if o.over() {
                self.over = None;
            }
        }
        let mut any = self.icons_moving();
        for s in self.st.ends.iter_mut().chain(self.st.groups.iter_mut().map(|g| &mut g.scale)) {
            s.step(dt, 0.002);
        }
        for g in &mut self.st.groups {
            any |= !g.hop.resting();
            g.hop.step(dt, 0.1);
        }
        self.dirty[DOCK] |= any;
        if self.hidden && !self.moving() {
            unsafe {
                let _ = ShowWindow(self.show, SW_HIDE);
                let _ = ShowWindow(self.input, SW_HIDE);
            }
        }
    }

    /// Handle what has come in, then lay out and paint what it changed.
    fn update(&mut self) {
        while let Some(e) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
            self.event(e);
        }
        while let Ok(m) = self.inbox.try_recv() {
            self.message(m);
        }
        if let Some(o) = self.over.as_mut().filter(|o| o.dirty) {
            o.paint(&self.gfx, self.theme);
        }
        let board = self.board.as_ref().is_some_and(|b| b.dirty.contains(&true)) && !self.covered;
        if self.dirty.contains(&true) || board {
            if self.dirty.contains(&true) {
                self.layout();
                self.paint();
            }
            if let (Some(b), true) = (&mut self.board, board) {
                b.paint(&self.gfx, &self.st, self.theme, self.calm);
            }
            let wanted: Vec<String> = self.st.wanted.borrow_mut().drain().collect();
            for key in wanted {
                // Asked once; until it comes there is an empty tile.
                if self.known_icon(&key) {
                    let _ = self.apps.send(Job::Icon(key));
                }
            }
        }
    }
    fn known_icon(&mut self, key: &str) -> bool {
        thread_local!(static ASKED: RefCell<HashSet<String>> = RefCell::default());
        ASKED.with(|a| a.borrow_mut().insert(key.to_string()))
    }

    // ───── where things are ─────

    fn bottom(&self) -> f32 {
        let (all, work, scale) = screen();
        // Without the taskbar the edge is ours, otherwise the bar stands on the taskbar.
        let y = if self.edge_is_ours() { all.bottom } else { work.bottom };
        (y - all.top) as f32 / scale
    }

    fn edge_is_ours(&self) -> bool {
        self.st.replaced && !self.st.peek
    }
    /// A dock that hides, and has no reason to be out.
    fn dock_down(&self) -> bool {
        let menu = matches!(self.st.panel, Some(Panel::Menu(_))) && !self.st.menu_from_bar;
        (self.st.cfg.autohide || self.lean.1) && !self.dock_up && !menu
    }
    fn bar_down(&self) -> bool {
        self.hidden || (self.lean.0 && !self.bar_up && (self.st.panel.is_none() || matches!(self.st.panel, Some(Panel::Menu(_)) if !self.st.menu_from_bar)))
    }
    /// Windows may use the whole screen.
    fn all_is_theirs(&self) -> bool {
        self.st.cfg.fullscreen && self.edge_is_ours()
    }
    /// A place of its own for the menu bar, or it would lie on the title bars.
    fn reserve_top(&mut self) {
        self.top = None;
        if !self.all_is_theirs() {
            let top = Strip::new(self.show, ABE_TOP);
            top.place(self.screen, (BAR * self.scale).round() as i32);
            self.top = Some(top);
        }
        unsafe {
            if self.all_is_theirs() {
                SetTimer(Some(self.input), EDGE, 150, None);
            } else {
                let _ = KillTimer(Some(self.input), EDGE);
            }
        }
        self.lower_icons();
        self.look_at_edges();
    }

    /// Nothing keeps the desktop's icons from the menu bar while windows may use all of the screen.
    fn lower_icons(&self) {
        if self.replace && self.edge_is_ours() {
            taskbar::lower_icons(if self.all_is_theirs() { (BAR * self.scale).round() as i32 } else { 0 });
        }
    }

    /// Menu bar and dock make way for a window that reaches their edge, and come back when the
    /// pointer waits there (the dock has a sensitive line of its own).
    fn look_at_edges(&mut self) {
        if crate::demo::on() {
            return;
        }
        let was = (self.lean, self.bar_up);
        let mut at = POINT::default();
        unsafe {
            let f = GetForegroundWindow();
            let _ = GetCursorPos(&mut at);
            let name = class_of(f);
            if !self.all_is_theirs() {
                self.lean = (false, false);
            } else if ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&name.as_str()) {
                self.lean = (false, false);
            } else if !f.0.is_null() && ![TASK_VIEW, "GlideInput", "GlideExpose", "Windows.UI.Core.CoreWindow", "ForegroundStaging"].contains(&name.as_str()) {
                // A dialog counts as the window it belongs to.
                let f = GetAncestor(f, GA_ROOTOWNER);
                let mut r = RECT::default();
                let there = GetWindowRect(f, &mut r).is_ok() && IsWindowVisible(f).as_bool() && !IsIconic(f).as_bool();
                let s = self.screen;
                let here = r.left < s.right && r.right > s.left;
                self.lean = (there && here && r.top <= s.top + 2, there && here && r.bottom >= s.bottom - 2);
            }
        }
        let y = at.y - self.screen.top;
        let inside = at.x >= self.screen.left && at.x < self.screen.right;
        if self.lean.0 && !self.bar_up {
            // Not at once: the buttons of a window are up there too.
            self.waited = if inside && y <= 0 { self.waited + 1 } else { 0 };
            self.bar_up = self.waited >= 3;
        } else if self.bar_up && (!self.lean.0 || y as f32 > (BAR + 6.0) * self.scale) && self.st.panel.is_none() {
            (self.bar_up, self.waited) = (false, 0);
        }
        if was != (self.lean, self.bar_up) {
            self.dirty = [true; 3];
        }
    }

    fn dock_strip(&self) -> i32 {
        ((self.st.shelf() + 2.0 * FLOAT) * self.scale).round() as i32
    }

    fn reserve(&mut self) {
        if self.st.replaced && !self.st.peek {
            // One that hides takes no room.
            self.strip = (!self.st.cfg.autohide && !self.st.cfg.fullscreen).then(|| {
                let strip = Strip::new(self.input, ABE_BOTTOM);
                strip.place(self.screen, self.dock_strip());
                strip
            });
            self.settling = 25;
            unsafe { SetTimer(Some(self.input), SETTLE, 120, None) };
        } else {
            self.strip = None;
        }
    }

    fn place_windows(&mut self) {
        let (scr, _, scale) = screen();
        (self.screen, self.scale) = (scr, scale);
        for h in [self.show, self.input] {
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), scr.left, scr.top, scr.right - scr.left, scr.bottom - scr.top, SWP_NOACTIVATE);
            }
        }
        self.dirty = [true; 3];
    }

    /// The dock at rest: left edge, top edge, width.
    fn dock_rest(&self) -> (f32, f32, f32) {
        let w = (self.screen.right - self.screen.left) as f32 / self.scale;
        let width = self.st.dock_row(false).width;
        ((w - width) / 2.0, self.bottom() - FLOAT - self.st.shelf(), width)
    }

    fn layout(&mut self) {
        let w = (self.screen.right - self.screen.left) as f32 / self.scale;
        let full = (self.screen.bottom - self.screen.top) as f32 / self.scale;
        let (rest_x, rest_y, rest_w) = self.dock_rest();

        // The dock grows to both sides of the pointer.
        let live = self.icons_moving() || self.on_dock;
        let (rest, now) = (self.st.dock_row(false), self.st.dock_row(true));
        let x = rest_x + self.at - dock::carry(&rest, &now, self.at);
        let y = if self.hidden || self.dock_down() { full + 40.0 } else { rest_y };
        if live {
            self.glass[DOCK].go(rect(x, y, now.width, self.st.shelf()), 20.0, self.calm);
            self.glass[DOCK].follow(x, now.width);
        } else {
            self.glass[DOCK].go(rect(rest_x, y, rest_w, self.st.shelf()), 20.0, self.calm);
        }
        self.glass[DOCK].live = live;

        let y = if self.bar_down() { -BAR - 2.0 } else { 0.0 };
        self.glass[MENU].go(rect(0.0, y, w, BAR), 0.0, self.calm);

        // The numbers are only read while somebody looks at them.
        let looks = matches!(self.st.panel, Some(Panel::Activity | Panel::Network));
        if looks != self.looks {
            self.looks = looks;
            let _ = self.watcher.send(Cmd::Open(looks));
        }
        let size = views::panel_size(&self.st);
        if let Some((pw, ph)) = size {
            let below = BAR + 7.0;
            let (x, y) = match &self.st.panel {
                Some(Panel::Home | Panel::Quick) => (w - pw - 9.0, below),
                Some(Panel::System) => (8.0, below),
                Some(Panel::Bar(..)) => (self.menu_x, BAR + 3.0),
                Some(Panel::Settings | Panel::Memory | Panel::Activity | Panel::Network) => ((w - pw) / 2.0, ((full - ph) * 0.42).max(below)),
                Some(Panel::Start) => ((w - pw) / 2.0, (full * 0.17).max(below)),
                Some(Panel::Menu(_)) if self.st.menu_from_bar => (46.0, below),
                Some(Panel::Menu(_)) => (self.menu_x - pw / 2.0, rest_y - ph - 14.0),
                None => ((w - pw) / 2.0, below + 5.0),
            };
            let y = if matches!(self.st.panel, Some(Panel::Bar(..))) { y } else { y.max(below) };
            let r = rect(x.clamp(8.0, (w - pw - 8.0).max(8.0)), y, pw, ph);
            let radius = match &self.st.panel {
                Some(Panel::Menu(_) | Panel::System | Panel::Bar(..)) => 11.0,
                Some(Panel::Start) => 22.0,
                None => ph / 2.0,
                _ => 24.0,
            };
            // From nowhere it appears in its place; from another panel it moves over.
            let fresh = self.glass[PANEL].gone();
            self.glass[PANEL].go(r, radius, self.calm || fresh);
        }
        self.glass[PANEL].show(size.is_some());

        let px = |v: f32| (v * self.scale).round() as i32;
        // The edge of the screen belongs to the dock above it: easy to hit.
        let down = |y: f32| if self.edge_is_ours() { full } else { y };
        let dock = if self.on_dock { rect(rest_x - 60.0, rest_y - 32.0, rest_w + 120.0, self.st.shelf() + 32.0) } else { rect(rest_x, rest_y, rest_w, self.st.shelf()) };
        let dock = if self.dock_down() { rect(rest_x, self.bottom() - 2.0, rest_w, 2.0) } else { dock };
        let mut region = vec![[px(dock.x), px(dock.y), px(dock.right()), px(down(dock.bottom())), 0]];
        if !self.bar_down() {
            region.push([0, 0, px(w), px(BAR), 0]);
        }
        if size.is_some() {
            let r = self.glass[PANEL].target();
            region.push([px(r.x), px(r.y), px(r.right()), px(r.bottom()), px(self.glass[PANEL].radius() * 2.0)]);
        }
        if region != self.region {
            unsafe {
                let all = CreateRectRgn(0, 0, 0, 0);
                for r in &region {
                    let one = CreateRoundRectRgn(r[0], r[1], r[2] + 1, r[3] + 1, r[4], r[4]);
                    CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
                    let _ = DeleteObject(one.into());
                }
                SetWindowRgn(self.input, Some(all), false); // takes the region over
            }
            self.region = region;
        }
        for g in &self.glass {
            let _ = g.apply(self.scale);
        }
    }

    fn paint(&mut self) {
        if self.gfx.recover() {
            self.glass.iter_mut().for_each(|g| drop(g.forget(&self.gfx)));
            self.dirty = [true; 3];
            if let Some(b) = &mut self.board {
                b.forget(&self.gfx);
            }
            self.set_corners();
            if let Some(o) = &mut self.over {
                o.forget(&self.gfx);
            }
        }
        let (st, theme, gfx, scale) = (&self.st, self.theme, self.gfx.clone(), self.scale);
        for i in 0..3 {
            if !std::mem::take(&mut self.dirty[i]) {
                continue;
            }
            let (size, kind) = match i {
                DOCK => (views::dock_size(st), 0),
                MENU => (((self.screen.right - self.screen.left) as f32 / scale, BAR), 0),
                _ => match views::panel_size(st) {
                    Some(size) => (size, views::panel_kind(st)),
                    // It fades away with what it showed last.
                    None => {
                        self.hits[i].clear();
                        continue;
                    }
                },
            };
            let hover = self.hover.as_ref().filter(|h| h.0 == i).map(|h| h.1.clone());
            let mut hits = vec![];
            let _ = self.glass[i].paint(&gfx, kind, size, scale, |p| {
                let mut ui = Ui { p, s: st, t: theme, hits: vec![], hover };
                match (i, &st.panel) {
                    (DOCK, _) => ui.dock(size.0, size.1),
                    (MENU, _) => ui.bar(size.0),
                    (_, Some(Panel::Home)) => ui.home(),
                    (_, Some(Panel::Start)) => ui.start(size.0),
                    (_, Some(Panel::Menu(k))) => ui.menu(k, size.0),
                    (_, Some(Panel::Quick)) => ui.quick(size.0),
                    (_, Some(Panel::System)) => ui.system(size.0),
                    (_, Some(Panel::Settings)) => ui.settings(),
                    (_, Some(Panel::Memory)) => ui.memory(),
                    (_, Some(Panel::Activity)) => ui.activity(),
                    (_, Some(Panel::Network)) => ui.network(),
                    (_, Some(Panel::Bar(..))) => ui.bar_menu(size.0),
                    (_, None) => ui.note(size.0),
                }
                hits = ui.hits;
            });
            self.hits[i] = hits;
            let _ = self.glass[i].apply(scale);
        }
    }

    fn read_theme(&mut self) {
        self.st.dark = registry(PERSONAL, w!("SystemUsesLightTheme")) != Some(1);
        let clear = registry(PERSONAL, w!("EnableTransparency")) != Some(0);
        self.theme = Theme::new(self.st.dark, clear, self.st.cfg.accent);
        for (i, g) in self.glass.iter().enumerate() {
            let _ = g.look(&Look { tint: if i == PANEL { self.theme.tint } else { self.theme.thin }, rim: self.theme.rim });
        }
        let mut on: BOOL = true.into();
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        self.calm = !on.as_bool();
        if let Some(b) = &mut self.board {
            b.look(&self.theme);
        }
        self.dirty = [true; 3];
    }

    // ───── what happens ─────

    fn find(&mut self) {
        self.st.found = search(&self.st.query, &self.st.entries, &self.st.cfg);
        self.st.chosen = 0;
        self.st.query_width = self.gfx.text_width(&self.st.query, views::QUERY_SIZE, 400);
        self.dirty[PANEL] = true;
    }

    fn open(&mut self, p: Panel) {
        let first = self.st.panel.is_none();
        self.st.armed = None;
        self.hover = None;
        // The icons settle down; a menu points at where one was.
        self.point(None);
        match p {
            Panel::Start => {
                self.st.query.clear();
                self.st.panel = Some(p);
                self.find();
            }
            _ => {
                if p == Panel::Home {
                    self.st.month = (self.st.today.0, self.st.today.1);
                    let _ = self.media.send(media::Cmd::Look);
                }
                if p == Panel::Quick {
                    self.st.brightness = sys::brightness();
                    self.st.mode = sys::power_mode();
                    self.st.refresh = sys::refresh();
                    let _ = self.net.send(net::Cmd::Look);
                }
                self.st.panel = Some(p);
            }
        }
        self.st.battery = sys::battery();
        self.dirty = [true; 3];
        self.set_pace();
        self.reveal();
        if first {
            self.before = unsafe { GetForegroundWindow() }.0 as isize;
        }
        to_front(self.input);
    }

    /// `back`: give the keyboard to the window that had it.
    fn close(&mut self, back: bool) {
        if self.st.panel.take().is_none() {
            return;
        }
        self.st.armed = None;
        self.st.drag = None;
        self.dirty = [true; 3];
        self.set_pace();
        if back && unsafe { GetForegroundWindow() } == self.input && self.before != 0 {
            unsafe {
                let _ = SetForegroundWindow(hwnd(self.before));
            }
        }
    }

    fn toggle(&mut self, p: Panel) {
        if self.st.panel.as_ref() == Some(&p) {
            self.close(true);
        } else {
            self.open(p);
        }
    }

    /// Once a second only while seconds are visible.
    fn set_pace(&self) {
        let seconds = self.st.timer.is_some() || (self.st.panel == Some(Panel::Home) && self.st.media.as_ref().is_some_and(|m| m.playing));
        unsafe { SetTimer(Some(self.input), TICK, if seconds { 1000 } else { 2000 }, None) };
    }

    /// Something the menu bar shows, and maybe the panel.
    fn state_changed(&mut self) {
        self.board_changed(&[widgets::MUSIC, widgets::SYSTEM]);
        self.dirty[MENU] = true;
        self.dirty[PANEL] = true;
    }

    fn say(&mut self, symbol: u32, text: String, value: Option<f32>, color: Option<Rgba>, ms: u32) {
        let width = self.gfx.text_width(&text, 14.0, 600);
        self.st.toast = Some(Toast { symbol, text, value, color, width });
        self.dirty[PANEL] = true;
        unsafe { SetTimer(Some(self.input), TOAST, ms, None) };
    }

    fn start_timer(&mut self, secs: u64) {
        self.st.timer = Some(match self.st.timer {
            Some((end, total)) if secs == 0 => (end + Duration::from_secs(300), total + 300),
            _ => (SystemTime::now() + Duration::from_secs(secs), secs),
        });
        self.dirty = [true; 3];
        self.set_pace();
    }

    fn refresh_windows(&mut self) {
        // What dock and menu bar show of it. Many programs change their title all the time, and
        // to paint for that would keep the processor busy.
        let seen = |st: &State| (st.front, st.groups.iter().map(|g| (g.key.clone(), g.wins.clone(), g.calls)).collect::<Vec<_>>());
        let before = seen(&self.st);
        let st = &mut self.st;
        let front = unsafe { GetForegroundWindow() };
        if front != self.input && Some(front) != self.over.as_ref().map(|o| o.hwnd) {
            st.front = front.0 as isize;
        }
        st.wins = apps::open(&st.entries, &mut self.known);
        if crate::demo::on() {
            (st.wins, st.front) = (crate::demo::windows(&st.entries), 1);
        }
        let mut old: HashMap<String, Group> = st.groups.drain(..).map(|g| (g.key.clone(), g)).collect();
        let mut order: Vec<String> = st.cfg.pins.clone();
        // Oldest first, so buttons do not jump around as windows come forward.
        let mut running: Vec<&Win> = st.wins.iter().collect();
        running.sort_by_key(|w| w.hwnd);
        for w in running {
            if !order.contains(&w.key) {
                order.push(w.key.clone());
            }
        }
        // As many as fit, large as they are at rest.
        let room = (((self.screen.right - self.screen.left) as f32 / self.scale - 300.0) / (st.icon() + 8.0)).max(3.0) as usize;
        order.truncate(room);
        for key in order {
            let wins: Vec<isize> = st.wins.iter().filter(|w| w.key == key).map(|w| w.hwnd).collect();
            let mut g = old.remove(&key).unwrap_or_else(|| Group { key, wins: vec![], scale: icon_spring(), hop: Spring::new(0.0, 16.0, 0.4), calls: false });
            if wins.contains(&st.front) || wins.is_empty() {
                g.calls = false;
            }
            g.wins = wins;
            st.groups.push(g);
        }
        if seen(st) != before {
            self.dirty[DOCK] = true;
            self.dirty[MENU] = true;
        }
        if matches!(st.panel, Some(Panel::Menu(_))) {
            self.dirty[PANEL] = true;
        }
        // When each was last in front; one seen for the first time counts from now.
        let now = Instant::now();
        let st = &self.st;
        self.used.retain(|h, _| st.wins.iter().any(|w| w.hwnd == *h));
        for w in &st.wins {
            self.used.entry(w.hwnd).or_insert(now);
        }
        for h in [self.was_front, st.front] {
            if let Some(t) = self.used.get_mut(&h) {
                *t = now;
            }
        }
        self.was_front = st.front;
        self.leave_buttons();
        if !matches!(self.st.panel, Some(Panel::Bar(..))) {
            self.read_menus();
        }
    }

    /// Out of the way of anything that fills the screen.
    fn reveal(&mut self) {
        if crate::demo::on() {
            self.covered = false;
            self.board.iter().for_each(Board::raise);
            return self.keep_bars_up();
        }
        let full = unsafe {
            let f = GetForegroundWindow();
            let mut r = RECT::default();
            let _ = GetWindowRect(f, &mut r);
            let name = class_of(f);
            let s = self.screen;
            let shell = ["Progman", "WorkerW", "Windows.UI.Core.CoreWindow", TASK_VIEW, "GlideInput", "GlideExpose"].contains(&name.as_str());
            // A maximised window reaches over the edges while there is no taskbar, but it is not
            // full screen: that has no title bar.
            let style = WINDOW_STYLE(GetWindowLongPtrW(f, GWL_STYLE) as u32);
            let maximised = IsZoomed(f).as_bool() && style.contains(WS_CAPTION);
            !shell && !maximised && r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom
        };
        let was = self.covered;
        self.covered = full || unsafe { IsZoomed(GetForegroundWindow()).as_bool() };
        if std::env::var("GLIDE_SHOW").is_ok_and(|v| v == "widgets") {
            self.covered = false;
            self.board.iter().for_each(Board::raise);
        } else if let Some(b) = self.board.as_ref().filter(|_| !self.covered || !was) {
            b.sink();
        }
        let hide = full && self.st.panel.is_none();
        if hide != self.hidden {
            self.hidden = hide;
            if !hide {
                unsafe {
                    let _ = ShowWindow(self.show, SW_SHOWNOACTIVATE);
                    let _ = ShowWindow(self.input, SW_SHOWNOACTIVATE);
                }
                self.place_windows();
            }
            self.dirty = [true; 3];
        }
    }

    fn power_changed(&mut self) {
        let now = sys::battery();
        let was = std::mem::replace(&mut self.st.battery, now);
        if now == was {
            return;
        }
        if (now.percent, now.plugged, now.charging, now.present) != (was.percent, was.plugged, was.charging, was.present) {
            self.state_changed();
        }
        if matches!(self.st.panel, Some(Panel::Home | Panel::Quick)) {
            self.dirty = [true; 3];
        }
        if !now.present {
            return;
        }
        if now.plugged != was.plugged {
            let text = if now.plugged { format!("Plugged in  ·  {}%", now.percent) } else { format!("On battery  ·  {}%", now.percent) };
            self.say(views::BOLT, text, None, Some(if now.plugged { views::GOOD } else { views::WARN }), 3500);
            if self.st.cfg.auto_refresh_rate {
                self.follow_charger();
            }
        } else if !now.plugged {
            for (limit, color) in [(20, views::WARN), (10, views::BAD)] {
                if was.percent > limit && now.percent <= limit {
                    self.say(views::BOLT, format!("Battery at {}%", now.percent), None, Some(color), 8000);
                }
            }
        }
    }

    fn follow_charger(&mut self) {
        if let Some((_, lo, hi)) = sys::refresh() {
            sys::set_refresh(if self.st.battery.plugged { hi } else { lo });
            self.st.refresh = sys::refresh();
        }
    }

    fn message(&mut self, m: Msg) {
        match m {
            Msg::Hot(h) => match h {
                Hot::Start => self.toggle(Panel::Start),
                Hot::Quick => self.toggle(Panel::Quick),
                Hot::Home => self.toggle(Panel::Home),
                Hot::Desktop => self.act(Act::Desktop),
                Hot::VolumeUp => drop(self.audio.send(audio::Cmd::Nudge(0.02))),
                Hot::VolumeDown => drop(self.audio.send(audio::Cmd::Nudge(-0.02))),
                Hot::Mute => drop(self.audio.send(audio::Cmd::Mute)),
            },
            Msg::Volume(v, mute) => {
                (self.st.volume, self.st.mute) = (v, mute);
                self.state_changed();
                if self.st.panel.is_none() {
                    self.say(views::volume_symbol(v, mute), format!("{:.0}", v * 100.0), Some(if mute { 0.0 } else { v }), None, 1500);
                }
            }
            Msg::VolumeQuiet(v, mute) => {
                (self.st.volume, self.st.mute) = (v, mute);
                self.state_changed();
            }
            Msg::Mute(why) => {
                // An open panel has no room for messages, but the music in it has.
                if self.st.panel.is_none() {
                    self.say(views::MUTE, why.clone(), None, Some(views::WARN), 3000);
                }
                self.st.no_media = Some(why);
            }
            Msg::Media(m) => {
                if m.is_some() {
                    self.st.no_media = None;
                }
                self.st.media = m;
                self.state_changed();
                self.set_pace();
            }
            Msg::Ai(a) => {
                self.st.ai = Some(a);
                self.board_changed(&[widgets::AI]);
                self.dirty[PANEL] |= self.st.panel == Some(Panel::Activity);
            }
            Msg::Watch(r) => {
                self.st.watch = r;
                self.dirty[PANEL] |= matches!(self.st.panel, Some(Panel::Activity | Panel::Network));
            }
            Msg::Alert(text, bad) => {
                self.st.unseen = true;
                self.dirty[MENU] = true;
                // Not over a film; the dot in the menu bar stays.
                if self.st.cfg.tell_network && self.st.panel.is_none() && !self.bar_down() {
                    self.say(views::WEB, text, None, bad.then_some(views::WARN), if bad { 9000 } else { 5000 });
                }
            }
            Msg::Net(n) => {
                self.st.net = n;
                self.state_changed();
            }
            Msg::Apps(mut list) => {
                if crate::demo::on() {
                    list = crate::demo::apps(list);
                    self.st.cfg.pins = crate::demo::pins(&list);
                }
                self.st.entries = list;
                self.known.clear();
                if self.st.cfg.pins.is_empty() {
                    self.st.cfg.pins = apps::default_pins(&self.st.entries);
                    self.st.cfg.save();
                }
                let cfg = &mut self.st.cfg;
                let new = apps::add_files(&mut cfg.pins, &mut cfg.files_added, &self.st.entries);
                if apps::add_terminal(&mut cfg.pins, &mut cfg.terminal_added, &self.st.entries) || new {
                    cfg.save();
                }
                self.refresh_windows();
                self.dirty = [true; 3];
                self.find();
            }
            Msg::Icon(i, key) => {
                self.st.icons.insert(key, i);
                self.dirty[DOCK] = true;
                self.dirty[PANEL] = true;
            }
            Msg::DesignCapacity(v) => self.st.design = Some(v),
            Msg::Touch(Gesture::Slide(dx)) => self.slide_pages(dx),
            Msg::Touch(Gesture::SlideEnd(v)) => self.end_pages(v),
            Msg::Touch(g) => self.gesture(g),
            Msg::Bin(n) => {
                if (n == 0) != (self.st.bin == 0) {
                    // A full one looks different.
                    let _ = self.apps.send(Job::Icon(views::TRASH.into()));
                }
                if n != self.st.bin {
                    self.st.bin = n;
                    self.dirty[PANEL] = true;
                }
            }
            Msg::Say(s) => self.say(views::MUTE, s, None, Some(views::WARN), 3000),
        }
    }

    /// See that a terminal waits.
    fn keep_terminal(&mut self) {
        if !self.replace || !self.st.cfg.terminal_ready {
            return;
        }
        let now = Instant::now();
        if let Some(h) = crate::term::waiting() {
            self.ready = Some(h);
        } else {
            if self.ready.take().is_some_and(|h| !unsafe { IsWindow(Some(hwnd(h))) }.as_bool()) {
                // Nobody took it, it ended: Linux was shut down, perhaps on purpose.
                self.ready_from = now + Duration::from_secs(120);
            }
            if now >= self.ready_from {
                self.ready_from = now + Duration::from_secs(10);
                let _ = self.apps.send(Job::Terminal);
            }
        }
    }

    fn read_memory(&mut self) {
        let was = std::mem::take(&mut self.st.memory.starters);
        self.st.memory = crate::memory::read();
        if self.st.panel == Some(Panel::Memory) {
            self.st.memory.starters = was;
        }
        let mut all: Vec<(String, String)> = vec![];
        for w in &self.st.wins {
            let exe = apps::program(hwnd(w.hwnd)).rsplit('\\').next().unwrap_or("").to_lowercase();
            // Explorer is also the desktop, and Glide is us.
            if !exe.is_empty() && !["explorer.exe", "glide.exe", "applicationframehost.exe"].contains(&exe.as_str()) && !all.iter().any(|a| a.0 == exe) {
                all.push((exe, w.key.clone()));
            }
        }
        self.st.owners = all;
        self.st.idle = self.st.wins.iter().filter(|w| w.hwnd != self.st.front).filter_map(|w| Some((w.hwnd, w.title.clone(), self.used.get(&w.hwnd)?.elapsed().as_secs() / 60))).filter(|w| w.2 >= 30).collect();
        self.st.idle.sort_by_key(|w| std::cmp::Reverse(w.2));
        self.st.idle.truncate(views::IDLE);
        self.dirty[PANEL] = true;
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if self.st.panel == Some(Panel::Memory) {
            self.read_memory();
        }
        if crate::demo::on() {
            let t = &mut self.st.traffic.points;
            t.push_back(crate::demo::point(self.ticks as usize));
            if t.len() > crate::traffic::POINTS {
                t.pop_front();
            }
        } else {
            self.st.traffic.sample();
        }
        self.dirty[MENU] |= self.st.cfg.show_network && !self.hidden;
        self.dirty[PANEL] |= matches!(self.st.panel, Some(Panel::Activity | Panel::Network));
        self.keep_terminal();
        self.lower_icons();
        if let Some((end, _)) = self.st.timer {
            self.state_changed();
            if end <= SystemTime::now() {
                self.st.timer = None;
                self.set_pace();
                self.say(views::TIMER, "Time is up".into(), None, None, 12_000);
                unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
                }
            }
        }
        if self.st.panel == Some(Panel::Home) && self.st.media.as_ref().is_some_and(|m| m.playing) {
            self.dirty[PANEL] = true;
        }
        let time = local_time(false);
        if time != self.st.time {
            self.st.time = time;
            self.st.date = local_time(true);
            self.st.clock = hands();
            self.board_changed(&[widgets::CLOCK, widgets::CALENDAR]);
            self.st.today = today();
            self.state_changed();
        }
        if self.pages.as_ref().is_some_and(|p| !p.ended() && p.heard.elapsed() > Duration::from_secs(3)) {
            // The touchpad fell silent.
            self.end_pages(0.0);
        }
        if self.ticks % 15 == 0 && !self.hidden {
            let _ = self.apps.send(Job::CountBin);
        }
        if self.ticks % 150 == 0 {
            self.st.disk = sys::disk();
        }
        if (self.st.cfg.show_load || self.st.cfg.widget_system) && !self.hidden {
            let shown = |l: &Load| ((l.cpu * 12.0).round() as i32, (l.mem * 25.0).round() as i32);
            let was = shown(&self.st.load);
            self.st.load.read();
            if shown(&self.st.load) != was {
                self.dirty[MENU] |= self.st.cfg.show_load;
                self.board_changed(&[widgets::SYSTEM]);
            }
        }
        if self.ticks % 8 == 0 || matches!(self.st.panel, Some(Panel::Home | Panel::Quick)) {
            self.power_changed();
        }
        self.reveal();
        if self.st.replaced && !self.st.peek {
            taskbar::keep_hidden();
        }
    }

    fn event(&mut self, e: Ev) {
        match e {
            Ev::Move(x, y) => self.moved(x, y),
            // The pictures move a pointer that is not there.
            Ev::Leave if crate::demo::on() => {}
            Ev::Leave => {
                self.mouse = None;
                self.point(None);
            }
            Ev::Down(x, y) => {
                let p = self.units(x, y);
                self.pressed = None;
                if let Some((i, r, a)) = self.under(p) {
                    if a.slides() {
                        unsafe { SetCapture(self.input) };
                        self.st.drag = Some((a, 0.0));
                        self.slide(i, r, p.0);
                    } else {
                        self.pressed = Some(a);
                    }
                } else if self.glass[MENU].target().has(p.0, p.1) {
                    // An empty place in the menu bar.
                    self.close(true);
                }
            }
            Ev::Up(x, y) => {
                if let Some((a, v)) = self.st.drag.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if a == Act::Seek {
                        let _ = self.media.send(media::Cmd::Seek(v));
                    }
                    return;
                }
                let hit = self.under(self.units(x, y)).map(|h| h.2);
                if let (Some(a), Some(b)) = (self.pressed.take(), hit) {
                    if a == b {
                        self.act(a);
                    }
                }
            }
            Ev::RightUp(x, y) => match self.under(self.units(x, y)).map(|h| h.2) {
                Some(Act::App(k)) => self.app_menu(k, false),
                Some(Act::Go(views::TRASH)) => {
                    let _ = self.apps.send(Job::CountBin);
                    self.dock_menu(views::TRASH, x);
                }
                Some(Act::Start) if self.glass[DOCK].target().has(self.units(x, y).0, self.units(x, y).1) => self.dock_menu(views::LAUNCHPAD, x),
                None if self.glass[DOCK].target().has(self.units(x, y).0, self.units(x, y).1) => self.dock_menu(views::DOCK, x),
                Some(Act::Wifi) => self.page("ms-settings:network-wifi"),
                Some(Act::Bluetooth) => self.page("ms-settings:bluetooth"),
                Some(Act::Refresh) => {
                    self.st.cfg.auto_refresh_rate ^= true;
                    self.st.cfg.save();
                    if self.st.cfg.auto_refresh_rate {
                        self.follow_charger();
                    }
                    self.state_changed();
                }
                Some(Act::Pick(i)) => {
                    if let Some(Found::App(a)) = self.st.found.get(i) {
                        let key = self.st.entries[*a].id.clone();
                        self.menu_x = (self.screen.right - self.screen.left) as f32 / self.scale / 2.0;
                        self.st.menu_from_bar = false;
                        self.open(Panel::Menu(key));
                    }
                }
                _ => {}
            },
            Ev::Wheel(d) => match self.hover.as_ref() {
                Some((_, Act::Brightness)) => {
                    let v = (self.st.brightness.unwrap_or(50) as f32 + d * 5.0).clamp(1.0, 100.0);
                    self.set_brightness(v / 100.0);
                }
                Some((MENU, Act::Quick)) | Some((PANEL, Act::Volume | Act::Mute)) => drop(self.audio.send(audio::Cmd::Nudge(d * 0.02))),
                _ => {}
            },
            Ev::Char(c) => self.typed(c),
            Ev::Key(k) => self.key(VIRTUAL_KEY(k)),
            Ev::Blur => self.close(false),
            Ev::Shell(code, h) => {
                if code == HSHELL_REDRAW | HSHELL_HIGHBIT {
                    if let Some(g) = self.st.groups.iter_mut().find(|g| g.wins.contains(&h)) {
                        if !g.calls {
                            g.hop.kick(-420.0);
                        }
                        g.calls = true;
                    }
                }
                self.refresh_windows();
                self.reveal();
                if self.all_is_theirs() {
                    self.look_at_edges();
                }
            }
            Ev::Tick => self.tick(),
            Ev::Settle => {
                self.settling = self.settling.saturating_sub(1);
                if self.settling == 0 {
                    unsafe {
                        let _ = KillTimer(Some(self.input), SETTLE);
                    }
                }
                if self.st.replaced && !self.st.peek {
                    taskbar::keep_hidden();
                }
                self.reveal();
            }
            Ev::Edge => self.look_at_edges(),
            Ev::ToastOver => {
                unsafe {
                    let _ = KillTimer(Some(self.input), TOAST);
                }
                self.st.toast = None;
                self.dirty[PANEL] = true;
            }
            Ev::Screen => {
                let old = self.screen;
                self.place_windows();
                self.st.refresh = sys::refresh();
                if old != self.screen {
                    self.set_corners();
                    self.set_board();
                    if let Some(s) = &self.top {
                        s.place(self.screen, (BAR * self.scale).round() as i32);
                    }
                    if let Some(s) = &self.strip {
                        s.place(self.screen, self.dock_strip());
                    }
                    self.refresh_windows();
                }
            }
            Ev::Theme => self.read_theme(),
            Ev::Power => self.power_changed(),
            Ev::Brightness(v) => {
                if self.st.drag.is_none() && self.st.brightness.is_some() {
                    self.st.brightness = Some(v.min(100));
                    self.dirty[PANEL] = true;
                }
            }
            Ev::Explorer => {
                // Explorer started again, with a new taskbar that knows nothing of us.
                if self.st.replaced && !self.st.peek {
                    self.strip = None;
                    taskbar::hide();
                    self.reserve();
                }
                self.reserve_top();
                self.place_windows();
                self.set_board();
            }
            Ev::Board(x, y) => {
                if let Some(a) = self.board.as_ref().and_then(|b| b.under(x, y)) {
                    self.act(a);
                }
            }
            Ev::OverMove(x, y) => {
                if let Some(o) = &mut self.over {
                    o.point(x, y);
                }
            }
            Ev::OverClick(x, y) => {
                let to = self.over.as_ref().and_then(|o| o.under(x, y));
                self.end_expose(to);
            }
            Ev::OverKey(k) => match (VIRTUAL_KEY(k), &mut self.over) {
                (VK_ESCAPE, _) => self.end_expose(None),
                (VK_RETURN | VK_SPACE, Some(o)) => {
                    let to = o.chosen();
                    self.end_expose(to);
                }
                (VK_RIGHT | VK_DOWN | VK_TAB, Some(o)) => o.turn(1),
                (VK_LEFT | VK_UP, Some(o)) => o.turn(-1),
                _ => {}
            },
            Ev::OverBlur => {
                if let Some(o) = self.over.as_mut().filter(|o| !o.leaving()) {
                    o.leave(None, self.calm);
                }
            }
            // Hundreds: three fingers to the side, in hundredths of the width.
            Ev::Pretend(i) if i >= 1000 => self.slide_pages((i as f32 - 2000.0) / 100.0),
            Ev::Pretend(100) => self.end_pages(0.0),
            Ev::Pretend(i) => {
                if let Some(g) = touch::ALL.get(i) {
                    self.gesture(*g);
                }
            }
            Ev::Close => self.quit = true,
        }
    }

    // ───── the touchpad ─────

    /// Beside the taskbar the touchpad stays with Windows.
    fn set_gestures(&mut self) {
        let on = self.replace && self.guarded && self.st.cfg.gestures;
        touch::listen(on);
        if !on {
            touch::restore(true);
        } else if !touch::take() {
            self.say(views::MUTE, "Gestures work fully after the next sign-in".into(), None, Some(views::WARN), 6000);
        }
    }

    fn gesture(&mut self, g: Gesture) {
        if self.over.as_ref().is_some_and(|o| !o.leaving()) {
            return self.end_expose(None);
        }
        // Windows shows its own overview: the way back.
        if class_of(unsafe { GetForegroundWindow() }) == TASK_VIEW {
            if g == Gesture::Down {
                keys::press(&[(VK_ESCAPE, true), (VK_ESCAPE, false)]);
            }
            return;
        }
        match g {
            Gesture::Down => self.expose(),
            Gesture::Pinch if !self.swept.is_empty() && self.uncovered().is_empty() => self.sweep(),
            Gesture::Pinch => {
                if self.st.panel != Some(Panel::Start) {
                    self.open(Panel::Start);
                }
            }
            Gesture::Spread if self.st.panel.is_some() => self.close(true),
            Gesture::Spread => self.sweep(),
            Gesture::Edge | Gesture::Tap4 => self.toggle(Panel::Home),
            Gesture::Tap3 => self.toggle(Panel::Start),
            Gesture::Slide(_) | Gesture::SlideEnd(_) => {}
        }
    }

    fn slide_pages(&mut self, dx: f32) {
        if self.pages.is_none() || self.pages.as_ref().is_some_and(|p| p.ended() && dx == 0.0) {
            // Another swipe while the last one still rolls out starts from where that one goes.
            self.pages = None;
            if dx != 0.0 || self.over.is_some() || class_of(unsafe { GetForegroundWindow() }) == TASK_VIEW {
                return;
            }
            self.close(true);
            let open = self.uncovered();
            self.lane = slides::order(&self.lane, &open);
            let Some(front) = open.iter().find(|h| **h == self.st.front).or(open.first()) else { return };
            let start = self.lane.iter().position(|h| h == front).unwrap_or(0);
            self.pages = Slides::new(&self.gfx, OVER, self.screen, self.lane.clone(), start).ok();
            self.keep_bars_up();
        }
        if let Some(p) = &mut self.pages {
            p.drag(dx);
        }
    }

    fn end_pages(&mut self, speed: f32) {
        let Some(p) = self.pages.as_mut().filter(|p| !p.ended()) else { return };
        let to = p.end(speed);
        self.st.front = to;
        // Behind the pages, so it is ready when they are gone.
        to_front(hwnd(to));
    }

    /// The menu bar and the dock stay in reach.
    fn keep_bars_up(&self) {
        for h in [self.show, self.input] {
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    /// The windows of the program in front, side by side.
    fn expose(&mut self) {
        self.refresh_windows();
        if let Some(key) = self.st.wins.iter().find(|w| w.hwnd == self.st.front).map(|w| w.key.clone()) {
            self.expose_app(key);
        }
    }

    fn expose_app(&mut self, key: String) {
        self.close(true);
        self.refresh_windows();
        let wins: Vec<_> = self.st.wins.iter().filter(|w| w.key == key).map(|w| (w.hwnd, w.title.clone())).collect();
        let icon = self.st.icons.get(&key).cloned().flatten();
        self.over = Expose::new(&self.gfx, OVER, self.screen, self.scale, &self.theme, &wins, icon, self.calm).ok();
        if let Some(o) = &self.over {
            self.before = self.st.front;
            to_front(o.hwnd);
            self.keep_bars_up();
        }
    }

    fn end_expose(&mut self, to: Option<isize>) {
        let Some(o) = self.over.as_mut().filter(|o| !o.leaving()) else { return };
        o.leave(to, self.calm);
        to_front(hwnd(to.unwrap_or(self.before)));
    }

    /// Windows that lie on the desktop, the front one first.
    fn uncovered(&mut self) -> Vec<isize> {
        self.refresh_windows();
        self.st.wins.iter().map(|w| w.hwnd).filter(|h| unsafe { !IsIconic(hwnd(*h)).as_bool() }).collect()
    }

    /// Everything out of the way of the desktop, and the next time back again.
    fn sweep(&mut self) {
        let open = self.uncovered();
        unsafe {
            if !open.is_empty() {
                for h in &open {
                    let _ = ShowWindowAsync(hwnd(*h), SW_SHOWMINNOACTIVE);
                }
                self.swept = open;
                // Or the keys would still go to a window nobody sees.
                if let Ok(d) = FindWindowW(w!("Progman"), None) {
                    to_front(d);
                }
                return;
            }
            // The one that was in front comes last and is in front again. One after the other, on
            // a thread, because a program that hangs would keep us waiting.
            let mut back = std::mem::take(&mut self.swept);
            back.retain(|h| IsWindow(Some(hwnd(*h))).as_bool());
            self.let_others_forward();
            std::thread::spawn(move || {
                for h in back.iter().rev() {
                    let _ = ShowWindow(hwnd(*h), SW_RESTORE);
                }
                if let Some(h) = back.first() {
                    to_front(hwnd(*h));
                }
            });
        }
    }

    fn units(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }

    fn under(&self, (x, y): (f32, f32)) -> Option<(usize, Rect, Act)> {
        for i in [PANEL, MENU, DOCK] {
            let g = self.glass[i].target();
            let inside = match i {
                // Icons stand out of the dock, and the edge of the screen below counts as well.
                DOCK => y > g.y - 32.0,
                PANEL => self.glass[i].shown() && g.has(x, y),
                _ => g.has(x, y),
            };
            if !inside {
                continue;
            }
            let y = if i == DOCK { y.min(g.bottom() - 1.0) } else { y };
            let (ox, oy) = self.glass[i].origin();
            // The last one painted is on top.
            return self.hits[i].iter().rev().find(|h| h.0.has(x - ox, y - oy)).map(|h| (i, h.0, h.1.clone()));
        }
        None
    }

    fn point(&mut self, to: Option<(usize, Act)>) {
        // Icons grow with the nearness of the pointer, but hold still under a menu.
        let (rest_x, rest_y, rest_w) = self.dock_rest();
        let g = self.glass[DOCK].target();
        let on = self.mouse.filter(|m| {
            let shelf = m.1 >= rest_y && m.0 >= g.x.min(rest_x) && m.0 < g.right().max(rest_x + rest_w);
            self.st.panel.is_none() && (shelf || to.as_ref().is_some_and(|t| t.0 == DOCK))
        });
        if to != self.hover {
            for i in [&self.hover, &to].into_iter().flatten().map(|h| h.0) {
                self.dirty[i] = true;
            }
            self.hover = to;
        }
        if on.is_some() != self.on_dock {
            self.on_dock = on.is_some();
            self.dirty[DOCK] = true;
        }
        if (self.st.cfg.autohide || self.lean.1) && self.dock_up != self.on_dock {
            self.dock_up = self.on_dock;
            self.dirty[DOCK] = true;
        }
        if let Some(m) = on {
            self.at = m.0 - rest_x;
            self.dirty[DOCK] = true;
        }
        let rest = self.st.dock_row(false);
        let [first, desktop, last] = &mut self.st.ends;
        let all = std::iter::once(first).chain(self.st.groups.iter_mut().map(|g| &mut g.scale)).chain([desktop, last]);
        for (s, (x, w)) in all.zip(&rest.at) {
            s.to(if on.is_some() && self.st.cfg.magnify { dock::size(x + w / 2.0 - self.at) } else { 1.0 });
        }
    }

    fn moved(&mut self, x: i32, y: i32) {
        if self.mouse.is_none() {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.input, dwHoverTime: 0 };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
        }
        let p = self.units(x, y);
        self.mouse = Some(p);
        if let Some((a, _)) = self.st.drag.clone() {
            for i in 0..3 {
                if let Some(r) = self.hits[i].iter().find(|h| h.1 == a).map(|h| h.0) {
                    return self.slide(i, r, p.0);
                }
            }
        }
        let to = self.under(p).map(|h| (h.0, h.2));
        // With one menu open the pointer opens the others.
        if let (Some(Panel::Bar(i, _)), Some((MENU, Act::BarMenu(k)))) = (&self.st.panel, &to) {
            if i != k {
                let k = *k;
                self.bar_menu(k);
            }
        }
        self.point(to);
    }

    fn bar_menu(&mut self, i: usize) {
        if matches!(self.st.panel, Some(Panel::Bar(k, _)) if k == i) {
            return self.close(true);
        }
        let h = hwnd(self.st.menus_of);
        let Some(m) = self.st.menus.get_mut(i) else { return };
        menus::again(h, m);
        if let Some(r) = self.hits[MENU].iter().find(|x| x.1 == Act::BarMenu(i)) {
            self.menu_x = r.0.x;
        }
        self.open(Panel::Bar(i, None));
    }

    fn bar_line(&mut self, i: usize) {
        let Some(l) = self.st.bar_lines().get(i).cloned().flatten() else { return };
        if !l.sub.is_empty() {
            if let Some(Panel::Bar(k, _)) = self.st.panel {
                return self.open(Panel::Bar(k, Some(i)));
            }
        }
        let h = self.st.menus_of;
        self.close(true);
        match l.run {
            Some(menus::Do::Windows) => {
                if let Some(k) = self.st.wins.iter().find(|w| w.hwnd == h).map(|w| w.key.clone()) {
                    self.expose_app(k);
                }
            }
            Some(d) => menus::run(h, d),
            None => {}
        }
    }

    /// Those of the program in front, if it is another one now.
    fn read_menus(&mut self) {
        let front = self.st.front;
        // A new window may come to the front before it is in the list.
        let known = self.st.wins.iter().any(|w| w.hwnd == front);
        let of = if known { front } else { 0 };
        if self.st.menus_of == of {
            return;
        }
        self.st.menus_of = of;
        self.st.menus = match known {
            true if crate::demo::on() => menus::of(hwnd(front), "", "GlideFiles"),
            true => {
                let exe = apps::program(hwnd(front)).rsplit('\\').next().unwrap_or("").to_lowercase();
                menus::of(hwnd(front), &exe, &class_of(hwnd(front)))
            }
            false => vec![],
        };
        self.dirty[MENU] = true;
    }

    /// A menu above the dock, for something that is no program.
    fn dock_menu(&mut self, key: &str, x: i32) {
        let p = Panel::Menu(key.into());
        if self.st.panel.as_ref() == Some(&p) {
            return self.close(true);
        }
        self.menu_x = x as f32 / self.scale;
        self.st.menu_from_bar = false;
        self.open(p);
    }

    /// The menu of a program: above its icon, or below its name in the menu bar.
    fn app_menu(&mut self, key: String, from_bar: bool) {
        let p = Panel::Menu(key.clone());
        if self.st.panel.as_ref() == Some(&p) && self.st.menu_from_bar == from_bar {
            return self.close(true);
        }
        if let Some(h) = self.hits[DOCK].iter().find(|h| h.1 == Act::App(key.clone())) {
            self.menu_x = self.glass[DOCK].origin().0 + h.0.mid().0;
        }
        self.st.menu_from_bar = from_bar;
        self.open(p);
    }

    fn slide(&mut self, i: usize, r: Rect, x: f32) {
        let v = ((x - self.glass[i].origin().0 - r.x) / r.w).clamp(0.0, 1.0);
        let Some(d) = &mut self.st.drag else { return };
        d.1 = v;
        match d.0 {
            Act::Volume => {
                self.st.volume = v;
                let _ = self.audio.send(audio::Cmd::Set(v));
            }
            Act::Brightness => self.set_brightness(v),
            _ => {}
        }
        self.dirty[i] = true;
    }

    fn set_brightness(&mut self, v: f32) {
        // Never quite dark: a black screen is hard to leave again.
        let v = (v * 100.0).round().max(1.0) as u8;
        self.st.brightness = Some(v);
        let _ = self.light.send(v);
        self.state_changed();
    }

    fn typed(&mut self, c: char) {
        if self.st.panel != Some(Panel::Start) {
            return;
        }
        match c {
            '\u{8}' => drop(self.st.query.pop()),
            // Ctrl+Backspace
            '\u{7f}' => {
                let cut = self.st.query.trim_end().rfind(' ').map_or(0, |i| i + 1);
                self.st.query.truncate(cut);
            }
            c if !c.is_control() && self.st.query.len() < 200 => self.st.query.push(c),
            _ => return,
        }
        self.find();
    }

    fn key(&mut self, k: VIRTUAL_KEY) {
        let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) } < 0;
        if k == VK_ESCAPE {
            return self.close(true);
        }
        match self.st.panel {
            Some(Panel::Home) if k == VK_SPACE => self.act(Act::Toggle),
            Some(Panel::Start) => {
                let n = self.st.found.len();
                if n == 0 {
                    return;
                }
                let grid = self.st.query.trim().is_empty();
                let step = if grid { views::COLUMNS } else { 1 };
                let c = self.st.chosen;
                self.st.chosen = match k {
                    VK_DOWN => (c + step).min(n - 1),
                    VK_UP => c.saturating_sub(step),
                    VK_RIGHT | VK_TAB if grid => (c + 1).min(n - 1),
                    VK_LEFT if grid => c.saturating_sub(1),
                    VK_RETURN => return self.pick(c, held(VK_CONTROL) && held(VK_SHIFT)),
                    _ => return,
                };
                self.dirty[PANEL] = true;
            }
            _ => {}
        }
    }

    fn pick(&mut self, i: usize, admin: bool) {
        match self.st.found.get(i).cloned() {
            Some(Found::App(a)) => {
                let key = self.st.entries[a].id.clone();
                *self.st.cfg.uses.entry(key.clone()).or_default() += 1;
                self.st.cfg.save();
                self.launch(key, admin);
            }
            Some(Found::Sum(v)) => {
                copy(self.input, &v);
                self.close(true);
                self.say(views::BOLT, format!("Copied {v}"), None, None, 2000);
            }
            Some(Found::Timer(t)) => {
                self.start_timer(t);
                self.close(true);
            }
            Some(Found::Page(_, uri)) => self.page(uri),
            Some(Found::Web) => {
                let url = format!("{}{}", self.st.cfg.search_url, query::encode(self.st.query.trim()));
                self.page(&url);
            }
            None => {}
        }
    }

    fn page(&mut self, url: &str) {
        self.let_others_forward();
        let _ = self.apps.send(Job::Web(url.into()));
        self.close(false);
    }

    fn let_others_forward(&self) {
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
    }

    fn launch(&mut self, key: String, admin: bool) {
        if let Some(g) = self.st.groups.iter_mut().find(|g| g.key == key) {
            g.hop.kick(-420.0);
        }
        self.let_others_forward();
        let _ = self.apps.send(Job::Open { key, admin });
        self.close(false);
    }

    fn click_app(&mut self, key: String) {
        let Some(g) = self.st.groups.iter_mut().find(|g| g.key == key) else { return };
        g.hop.kick(-90.0);
        let wins = g.wins.clone();
        // While a panel is open the window in front is ours; the one below it still counts.
        let front = self.st.front;
        self.close(false);
        match wins.as_slice() {
            [] => self.launch(key, false),
            [one] if *one == front && unsafe { !IsIconic(hwnd(*one)).as_bool() } => unsafe {
                let _ = ShowWindowAsync(hwnd(*one), SW_MINIMIZE);
            },
            // Windows of the same app take turns: the one longest out of sight comes next.
            many if many.contains(&front) => to_front(hwnd(*many.last().unwrap())),
            many => to_front(hwnd(many[0])),
        }
    }

    fn look_after(&mut self, c: Cmd) {
        let _ = self.watcher.send(c);
        self.dirty[PANEL] = true;
    }

    /// Things that cannot be undone want a second click.
    fn sure(&mut self, a: Act) -> bool {
        if self.st.armed.as_ref() == Some(&a) {
            return true;
        }
        let what = match a {
            Act::Restart => "Click again to restart",
            Act::ShutDown => "Click again to shut down",
            Act::CloseIdle(_) => "Click again: this also ends what runs in the window",
            Act::StopLinux => "Click again: everything in Linux ends",
            _ => "Click again to quit Glide",
        };
        self.say(views::BOLT, what.into(), None, Some(views::WARN), 3000);
        self.st.armed = Some(a);
        self.dirty = [true; 3];
        false
    }

    fn set(&mut self, o: Opt) {
        let c = &mut self.st.cfg;
        match o {
            Opt::Size(i) => c.dock_size = views::SIZES[i as usize],
            Opt::Magnify => c.magnify ^= true,
            Opt::AutoHide => c.autohide ^= true,
            Opt::FullScreen => c.fullscreen ^= true,
            Opt::Corners => c.corners ^= true,
            Opt::Lights => c.lights ^= true,
            Opt::Nap => c.nap ^= true,
            Opt::Ready => c.terminal_ready ^= true,
            Opt::Light => c.terminal_shell = if c.terminal_shell == crate::term::LIGHT_LINUX { String::new() } else { crate::term::LIGHT_LINUX.into() },
            Opt::Load => c.show_load ^= true,
            Opt::Net => c.show_network ^= true,
            Opt::Tell => c.tell_network ^= true,
            Opt::Clock => c.widget_clock ^= true,
            Opt::Calendar => c.widget_calendar ^= true,
            Opt::System => c.widget_system ^= true,
            Opt::Music => c.widget_music ^= true,
            Opt::Ai => c.widget_ai ^= true,
            Opt::Side => c.widgets_left ^= true,
            Opt::Accent(i) => c.accent = i,
            Opt::Profile(i) => c.terminal_theme = crate::term::PROFILES[i].name.into(),
            Opt::Font(d) => c.terminal_font = (c.terminal_font + d as f32).clamp(8.0, 40.0),
            Opt::Keys => c.take_keys ^= true,
            Opt::Gestures => c.gestures ^= true,
            Opt::Login => {
                crate::set_login(!self.st.login);
                self.st.login = crate::login();
            }
        }
        self.st.cfg.save();
        match o {
            Opt::Size(_) | Opt::AutoHide | Opt::FullScreen => {
                self.strip = None;
                self.reserve();
                self.reserve_top();
                self.refresh_windows();
            }
            Opt::Clock | Opt::Calendar | Opt::System | Opt::Music | Opt::Ai | Opt::Side => self.set_board(),
            Opt::Accent(_) => self.read_theme(),
            Opt::Corners => self.set_corners(),
            Opt::Lights => self.set_lights(),
            Opt::Nap => nap::set(self.replace && self.st.cfg.nap),
            // One made with other settings is of no use.
            Opt::Ready | Opt::Light | Opt::Profile(_) | Opt::Font(_) => {
                crate::term::dismiss();
                self.ready = None;
                self.ready_from = Instant::now() + Duration::from_secs(4);
            }
            // Beside the taskbar the keys stay with Windows.
            Opt::Gestures => self.set_gestures(),
            Opt::Keys => keys::take(self.replace && self.st.cfg.take_keys),
            _ => {}
        }
        self.dirty = [true; 3];
    }

    fn act(&mut self, a: Act) {
        self.dirty = [true; 3];
        let post_close = |h: isize| unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        };
        match a {
            Act::Start | Act::Spotlight => self.toggle(Panel::Start),
            Act::Home => self.toggle(Panel::Home),
            Act::Desktop => {
                self.end_expose(None);
                self.close(false);
                self.sweep();
            }
            Act::Quick => self.toggle(Panel::Quick),
            Act::System => self.toggle(Panel::System),
            Act::Front => {
                if let Some(k) = self.st.wins.iter().find(|w| w.hwnd == self.st.front).map(|w| w.key.clone()) {
                    self.app_menu(k, true);
                }
            }
            Act::Go(what) => self.page(what),
            Act::App(k) => self.click_app(k),
            Act::OpenNew(k) => self.launch(k, false),
            Act::Admin(k) => self.launch(k, true),
            Act::Pin(k) => {
                let pins = &mut self.st.cfg.pins;
                match pins.iter().position(|p| *p == k) {
                    Some(i) => drop(pins.remove(i)),
                    None => pins.push(k),
                }
                self.st.cfg.save();
                self.refresh_windows();
                self.close(true);
            }
            Act::Focus(h) => {
                to_front(hwnd(h));
                self.close(false);
            }
            Act::Close(h) => post_close(h),
            Act::CloseAll(k) => {
                self.st.wins.iter().filter(|w| w.key == k).for_each(|w| post_close(w.hwnd));
                if self.st.panel != Some(Panel::Memory) {
                    self.close(true);
                }
            }
            Act::Pick(i) => self.pick(i, false),
            Act::Toggle => drop(self.media.send(media::Cmd::Toggle)),
            Act::Next => drop(self.media.send(media::Cmd::Next)),
            Act::Previous => drop(self.media.send(media::Cmd::Previous)),
            Act::Mute => drop(self.audio.send(audio::Cmd::Mute)),
            Act::Timer(s) => self.start_timer(s),
            Act::TimerStop => {
                self.st.timer = None;
                self.set_pace();
            }
            Act::Wifi => {
                if let Some(on) = self.st.net.wifi {
                    let _ = self.net.send(net::Cmd::Wifi(!on));
                }
            }
            Act::Bluetooth => {
                if let Some(on) = self.st.net.bluetooth {
                    let _ = self.net.send(net::Cmd::Bluetooth(!on));
                }
            }
            Act::Refresh => {
                if let Some((now, lo, hi)) = self.st.refresh {
                    self.st.cfg.auto_refresh_rate = false;
                    sys::set_refresh(if now == hi { lo } else { hi });
                    self.st.refresh = sys::refresh();
                }
            }
            Act::Dark => {
                let light = self.st.dark as u32;
                unsafe {
                    for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
                        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, PERSONAL, name, REG_DWORD.0, Some(&light as *const _ as _), 4);
                    }
                    // Tell everybody, and wait for nobody.
                    let _ = SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ImmersiveColorSet").0 as isize));
                }
                self.read_theme();
            }
            Act::NightLight => self.page("ms-settings:nightlight"),
            Act::Taskbar => {
                if self.st.replaced {
                    self.st.peek = !self.st.peek;
                    self.strip = None;
                    if self.st.peek {
                        taskbar::restore();
                    } else {
                        taskbar::hide();
                    }
                    self.reserve();
                    self.reserve_top();
                }
            }
            Act::Power(i) => {
                if !sys::set_power_mode(i) {
                    self.say(views::BOLT, "Windows did not accept that".into(), None, Some(views::WARN), 3000);
                }
                self.st.mode = sys::power_mode();
            }
            Act::Month(d) => {
                let (y, m) = self.st.month;
                let n = y * 12 + m - 1 + d;
                self.st.month = (n.div_euclid(12), n.rem_euclid(12) + 1);
            }
            Act::Lock => {
                self.close(true);
                unsafe {
                    let _ = LockWorkStation();
                }
            }
            Act::Sleep => {
                self.close(true);
                std::thread::spawn(|| unsafe { SetSuspendState(false, false, false) });
            }
            Act::Restart | Act::ShutDown => {
                if self.sure(a.clone()) {
                    // The tool of Windows asks open programs to save, and needs no rights of ours.
                    let how = if a == Act::Restart { "/r" } else { "/s" };
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("shutdown.exe").args([how, "/t", "0"]).creation_flags(0x0800_0000).spawn();
                }
            }
            Act::Settings => {
                self.st.login = crate::login();
                self.st.light = crate::term::has_light();
                self.toggle(Panel::Settings);
            }
            Act::Activity => {
                self.toggle(Panel::Activity);
            }
            Act::Network => {
                if std::mem::take(&mut self.st.unseen) {
                    self.st.tab = 3;
                }
                self.toggle(Panel::Network);
                self.dirty[MENU] = true;
            }
            Act::Tab(i) => {
                self.st.tab = i;
                self.dirty[PANEL] = true;
            }
            // Shown at once; the numbers follow.
            Act::Range(i) => {
                let w = &mut self.st.watch;
                (w.range, w.picked) = (i, None);
                w.bars.clear();
                w.programs.clear();
                self.look_after(Cmd::Range(i));
            }
            Act::Column(i) => {
                let w = &mut self.st.watch;
                w.picked = if w.picked == Some(i) { None } else { Some(i) };
                self.look_after(Cmd::Pick(i));
            }
            Act::Scan => {
                self.st.watch.scanning = true;
                self.look_after(Cmd::Scan);
            }
            Act::Block(key) => {
                if let Some(p) = self.st.watch.programs.iter().find(|p| p.key == key).cloned() {
                    self.look_after(Cmd::Block(p.files, !p.blocked));
                }
            }
            Act::BlockAll => {
                let on = !self.st.watch.closed;
                self.look_after(Cmd::BlockAll(on));
            }
            Act::Memory => {
                self.read_memory();
                self.toggle(Panel::Memory);
            }
            Act::Starter(i) => {
                if let Some(s) = self.st.memory.starters.get(i).cloned() {
                    if !crate::memory::set(&s, !s.on) {
                        self.say(views::BOLT, "Windows did not allow that".into(), None, Some(views::WARN), 3000);
                    }
                    // In its place: a list that sorts itself under the pointer is no fun.
                    if let Some(x) = self.st.memory.starters.get_mut(i) {
                        x.on = !s.on;
                    }
                    self.dirty[PANEL] = true;
                }
            }
            Act::CloseIdle(h) => {
                if self.sure(Act::CloseIdle(h)) {
                    post_close(h);
                }
            }
            Act::BarMenu(i) => self.bar_menu(i),
            Act::BarLine(i) => self.bar_line(i),
            Act::StopLinux => {
                if self.sure(a) {
                    self.st.armed = None;
                    // Or the terminal that waits would wake it again. One that is opened may.
                    self.ready = None;
                    self.ready_from = Instant::now() + Duration::from_secs(24 * 3600);
                    crate::term::dismiss();
                    crate::memory::stop_linux();
                    self.dirty[PANEL] = true;
                }
            }
            Act::Set(o) => {
                self.set(o);
                if matches!(self.st.panel, Some(Panel::Menu(_))) {
                    self.close(true);
                }
            }
            Act::Windows(k) => self.expose_app(k),
            Act::Buttons(k) => {
                let off = &mut self.st.cfg.lights_off;
                if off.contains(&k) {
                    off.retain(|o| *o != k);
                } else {
                    off.push(k);
                }
                self.st.cfg.save();
                self.set_lights();
                self.close(true);
            }
            Act::Hide(k) => {
                for w in self.st.wins.iter().filter(|w| w.key == k) {
                    unsafe {
                        let _ = ShowWindowAsync(hwnd(w.hwnd), SW_MINIMIZE);
                    }
                }
                self.close(false);
            }
            Act::Reveal(k) => {
                if let Some(f) = self.st.file_of(&k) {
                    self.let_others_forward();
                    let _ = self.apps.send(Job::Reveal(f));
                }
                self.close(false);
            }
            Act::EmptyBin => {
                self.let_others_forward();
                self.close(false);
                let _ = self.apps.send(Job::EmptyBin);
            }
            Act::File => {
                self.st.cfg.save();
                self.page(&config::path().to_string_lossy());
            }
            Act::Quit => self.quit = self.sure(Act::Quit),
            Act::Seek | Act::Volume | Act::Brightness => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searching() {
        let e = |n: &str| Entry { name: n.into(), id: n.into(), exe: String::new() };
        let all = [e("Paint"), e("Notepad"), e("Display Thing"), e("Notes")];
        let mut cfg = Config::default();
        assert!(matches!(search("2+2", &all, &cfg)[0], Found::Sum(_)));
        assert!(matches!(search("timer 5", &all, &cfg)[0], Found::Timer(300)));
        let sec = [e("Settings"), e("Windows Security")];
        assert_eq!(search("set", &sec, &cfg).iter().filter(|f| matches!(f, Found::App(_))).count(), 1);
        assert!(matches!(search("zzzz", &all, &cfg)[..], [Found::Web]));
        assert!(matches!(search("note", &all, &cfg)[0], Found::App(3)));
        cfg.uses.insert("Notepad".into(), 9);
        assert!(matches!(search("note", &all, &cfg)[0], Found::App(1)));
        assert!(matches!(search("", &all, &cfg)[0], Found::App(1)));
        assert!(search("d", &all, &cfg).iter().any(|f| matches!(f, Found::Page("Display", _))));
    }
}
