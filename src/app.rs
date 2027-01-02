//! The state, the windows, and the loop that ties them together.
//!
//! A window procedure only writes down what happened; everything is handled afterwards, one
//! thing at a time. While something moves the loop follows the compositor frame by frame,
//! otherwise it sleeps.
use crate::apps::{self, Entry, Image, Job, Win};
use crate::config::{self, Config};
use crate::rules::{self, After};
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
use crate::chat::Who;
use crate::views::{self, Act, Isle, Opt, Theme, Ui, BAR};
use crate::watch::Cmd;
use crate::widgets::{self, Board};
use crate::{audio, genie, query, todo};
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
    /// Everything that can play, and which of it the big card shows.
    Media(Option<usize>, Vec<Media>),
    /// A program that does not do what the buttons say.
    /// What did not start, and the id of its program.
    Mute(String, String),
    Net(Net),
    Apps(Vec<Entry>),
    Icon(Option<Image>, String),
    DesignCapacity(u32),
    Say(String),
    Touch(Gesture),
    /// Things in the bin.
    Bin(i64),
    /// The names of all files are there now.
    Files,
    /// What is in the downloads, and how much of it came just now.
    Stack(Box<crate::stack::Stack>, usize),
    Ai(Box<crate::ai::Ai>),
    Watch(Box<crate::watch::Report>),
    /// Something new on the network; whether it is bad.
    Alert(String, bool),
    Notice(crate::notify::Notice),
    /// The name the small AI gave a reminder, and how the AI itself is doing.
    Named(u32, String),
    Brain,
    /// A piece of an answer in the chat; the end of it, and what went wrong.
    Piece(u32, String),
    Answered(u32, Option<String>),
    /// How the microphone is doing; what was said, or why there is nothing.
    Ear(u32, crate::hear::Now),
    Heard(u32, std::result::Result<String, String>),
    /// The weather of a place, and towns for the question with this number.
    Weather([f32; 2], std::result::Result<Box<crate::weather::Weather>, String>),
    Towns(u32, std::result::Result<Vec<crate::weather::Town>, String>),
    /// The wallpaper behind the dock and behind the widgets; empty if it cannot be told.
    Wall(Vec<std::sync::Arc<crate::lens::Part>>),
    /// The colours of it.
    Tone([u32; 3]),
    /// The picture of a window on its way into the dock, the same to keep, and one on its way out.
    Pour(isize, Option<Box<genie::Shot>>),
    Kept(isize, Box<genie::Kept>),
    Rise(isize, Option<Box<genie::Shot>>),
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
    Live,
    Hover,
    ToastOver,
    NoticeOver,
    Wallpaper,
    Settle,
    Edge,
    Screen,
    Theme,
    Power,
    Brightness(u8),
    Explorer,
    /// A click on the widgets, and the finger that begins it.
    Board(i32, i32),
    BoardDown(i32, i32),
    /// The chosen line of a menu goes dark and bright again.
    Flash,
    /// Another part of Glide wants a window minimised.
    Minimise(isize),
    Lower,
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
    minimise: u32,
}
static CODES: OnceLock<Codes> = OnceLock::new();

const TICK: usize = 1;
const TOAST: usize = 2;
/// Explorer puts its taskbar back once or twice after it was told to hide it.
const SETTLE: usize = 3;
/// Looks where the pointer is and whether the window in front fills the screen.
const EDGE: usize = 4;
/// The pointer rests on an icon of the dock, or has left it.
const HOVER: usize = 5;
/// A message of another program was there long enough.
const NOTICE: usize = 6;
const FLASH: usize = 7;
/// The dock came up for a window that pours into it, and may go again.
const LIFT: usize = 8;
/// The live wallpaper moves on.
const LIVE: usize = 9;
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
        WM_TIMER if w.0 == LIVE => Ev::Live,
        WM_TIMER if w.0 == TICK => Ev::Tick,
        WM_TIMER if w.0 == TOAST => Ev::ToastOver,
        WM_TIMER if w.0 == NOTICE => Ev::NoticeOver,
        WM_TIMER if w.0 == EDGE => Ev::Edge,
        WM_TIMER if w.0 == HOVER => Ev::Hover,
        WM_TIMER if w.0 == FLASH => Ev::Flash,
        WM_TIMER if w.0 == LIFT => Ev::Lower,
        WM_TIMER => Ev::Settle,
        WM_DISPLAYCHANGE | WM_DPICHANGED => Ev::Screen,
        WM_SETTINGCHANGE if w.0 as u32 == SPI_SETWORKAREA.0 => Ev::Screen,
        // Explorer's answer to a change of the touchpad settings, one for each.
        WM_SETTINGCHANGE if l.0 != 0 && PCWSTR(l.0 as _).as_wide() == w!("SettingsCacheChangeMessage").as_wide() => return LRESULT(0),
        WM_SETTINGCHANGE if w.0 as u32 == SPI_SETDESKWALLPAPER.0 => Ev::Wallpaper,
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
            Some(c) if m == c.minimise => Ev::Minimise(w.0 as isize),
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
        WM_LBUTTONDOWN => {
            SetCapture(h);
            EVENTS.with(|q| q.borrow_mut().push_back(Ev::BoardDown(l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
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
    Calm,
    Activity,
    Network,
    Chat,
    Weather,
    Downloads,
    /// A menu of the program in front; a line of it that has a menu of its own.
    Bar(usize, Option<usize>),
    Menu(String),
}

#[derive(Clone, Debug)]
pub enum Found {
    App(usize),
    Sum(String),
    Timer(u64),
    /// Something to write down, its day and its time.
    Remind(String, crate::todo::Day, Option<crate::todo::Time>),
    Page(&'static str, &'static str),
    File(crate::index::File),
    /// A page of Glide itself.
    Own(&'static str, Act),
    /// The text is for an AI.
    Ask(Who),
    Web,
}

/// A window in the preview above the dock.
pub struct Shot {
    pub hwnd: isize,
    pub key: String,
    pub title: String,
    /// In the preview.
    pub at: Rect,
    /// There is a living picture of it.
    pub alive: bool,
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
    /// Its program has ended, and it gets smaller until it is gone.
    pub going: bool,
}

/// Everything a view may look at.
pub struct State {
    pub cfg: Config,
    pub dark: bool,
    pub panel: Option<Panel>,
    pub toast: Option<Toast>,
    /// What other programs told, the one that is shown first.
    pub notices: Vec<crate::notify::Notice>,
    /// The pointer is on the island, and how wide the title in it is.
    pub isle_open: bool,
    pub isle_width: f32,
    pub battery: Battery,
    pub design: Option<u32>,
    pub load: Load,
    pub brightness: Option<u8>,
    pub mode: Option<usize>,
    pub refresh: Option<(u32, u32, u32)>,
    pub volume: f32,
    pub mute: bool,
    pub media: Option<Media>,
    /// All of them, that one too.
    pub players: Vec<Media>,
    /// Why there is none.
    pub no_media: Option<(String, String)>,
    pub net: Net,
    pub entries: Vec<Entry>,
    pub icons: HashMap<String, Option<Image>>,
    wanted: RefCell<HashSet<String>>,
    /// Where the knob of each switch is.
    knobs: RefCell<HashMap<String, Spring>>,
    pub wins: Vec<Win>,
    pub groups: Vec<Group>,
    /// Launchpad, desktop and bin, which are always in the dock.
    pub ends: [Spring; 4],
    pub stack: crate::stack::Stack,
    pub stack_hop: Spring,
    /// The fan: 0 still in the icon, 1 open.
    pub stack_out: Spring,
    /// Folders that were opened in there, how far it is scrolled, and what the arrow keys chose.
    pub stack_dirs: Vec<String>,
    pub stack_at: Spring,
    pub stack_pick: Option<usize>,
    /// Came since somebody looked.
    pub fresh: usize,
    /// The windows shown above an icon of the dock.
    pub preview: Vec<Shot>,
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
    /// What Windows may show by itself, and whether Glide changed any of it.
    pub calm: Vec<bool>,
    pub calmed: bool,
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
    /// The day chosen in the calendar, its things, and the one being typed.
    pub day: todo::Day,
    pub todo: todo::Todo,
    pub draft: String,
    pub draft_width: f32,
    /// All of the text in the field is selected.
    pub picked: bool,
    pub chat: crate::chat::Talk,
    pub weather: Option<Box<crate::weather::Weather>>,
    /// What went wrong with it; the towns to choose from, and the name being typed.
    pub weather_note: String,
    pub towns: Vec<crate::weather::Town>,
    pub town_draft: String,
    pub town_width: f32,
    pub ear: crate::hear::Now,
    /// What went wrong with it.
    pub ear_note: String,
    /// The last thing read about a message, and when.
    pub read_out: Option<(String, Instant)>,
    pub chat_width: f32,
    /// The first line of them that is shown.
    pub todo_from: usize,
    /// How high a panel can be.
    pub room: f32,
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
    /// Knows nothing yet.
    pub fn empty(cfg: Config) -> State {
        State {
            dark: true,
            panel: None,
            toast: None,
            notices: vec![],
            isle_open: false,
            isle_width: 0.0,
            battery: Default::default(),
            design: None,
            load: Load::default(),
            brightness: None,
            mode: None,
            refresh: None,
            volume: 0.0,
            mute: false,
            media: None,
            players: vec![],
            no_media: None,
            net: Net::default(),
            entries: vec![],
            icons: HashMap::new(),
            wanted: RefCell::default(),
            knobs: RefCell::default(),
            wins: vec![],
            groups: vec![],
            ends: [icon_spring(); 4],
            stack: Default::default(),
            stack_hop: Spring::new(0.0, 16.0, 0.4),
            stack_out: Spring::new(1.0, 15.0, 0.8),
            stack_dirs: vec![],
            stack_at: Spring::new(0.0, 26.0, 1.0),
            stack_pick: None,
            fresh: 0,
            preview: vec![],
            menu_from_bar: false,
            front: 0,
            timer: None,
            time: String::new(),
            clock: (0, 0),
            disk: 0.0,
            bin: 0,
            memory: Default::default(),
            calm: vec![],
            calmed: false,
            menus: vec![],
            ai: None,
            traffic: Default::default(),
            watch: Default::default(),
            tab: 0,
            unseen: false,
            idle: vec![],
            menus_of: 0,
            owners: vec![],
            login: false,
            light: false,
            date: String::new(),
            today: (2000, 1, 1),
            month: (2000, 1),
            query: String::new(),
            query_width: 0.0,
            day: (2000, 1, 1),
            todo: Default::default(),
            draft: String::new(),
            draft_width: 0.0,
            picked: false,
            chat: Default::default(),
            weather: None,
            weather_note: String::new(),
            towns: vec![],
            town_draft: String::new(),
            town_width: 0.0,
            ear: Default::default(),
            ear_note: String::new(),
            read_out: None,
            chat_width: 0.0,
            todo_from: 0,
            room: 1000.0,
            found: vec![],
            chosen: 0,
            armed: None,
            replaced: false,
            peek: false,
            drag: None,
            cfg,
        }
    }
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
    /// 0 off, 1 on, and what lies between while it slides. One seen for the first time stands still.
    pub fn knob(&self, name: &str, on: bool) -> f32 {
        let to = on as u32 as f32;
        let mut all = self.knobs.borrow_mut();
        let s = all.entry(name.into()).or_insert_with(|| Spring::new(to, 24.0, 0.8));
        s.to(to);
        s.pos
    }
    pub fn icon(&self) -> f32 {
        self.cfg.dock_size.clamp(28.0, 72.0)
    }
    pub fn shelf(&self) -> f32 {
        dock::shelf(self.icon())
    }
    /// As it is now, but as if nobody pointed at it.
    fn dock_plain(&self) -> dock::Row {
        let s = |s: &Spring| s.pos.clamp(0.0, 1.0);
        let scales: Vec<f32> = [1.0].into_iter().chain(self.groups.iter().map(|g| s(&g.scale))).chain([1.0; 3]).collect();
        dock::row(&scales, &self.dock_breaks(), self.icon())
    }
    pub fn dock_row(&self, now: bool) -> dock::Row {
        let s = |s: &Spring| if now { s.pos.max(0.0) } else { s.target().min(1.0) };
        let scales: Vec<f32> = [s(&self.ends[0])].into_iter().chain(self.groups.iter().map(|g| s(&g.scale))).chain(self.ends[1..].iter().map(s)).collect();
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
            views::DOWNLOADS => return "Downloads".into(),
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

/// Pages of Glide, and words somebody may look for them with.
const OWN: [(&str, &str, Act); 15] = [
    ("Shut Down and Keep Apps", "hibernate power off resume session", Act::Keep),
    ("Remove Apps", "uninstall delete programs bloatware copilot unused installed space", Act::Remove),
    ("Activity Monitor", "task manager processes force quit kill cpu history locked file", Act::Tasks),
    ("Clean Up Windows", "ads advertising copilot suggestions tips offers widgets", Act::Calm),
    ("Memory and Startup", "slow lag speed ram cpu processor performance startup", Act::Memory),
    ("To Do and Reminders", "todo tasks calendar notes remind", Act::Home),
    ("Network Monitor", "internet traffic data usage firewall", Act::Network),
    ("Ask the AI", "chat assistant talk question claude", Act::Chat),
    ("Talk to the AI", "speak voice microphone dictate say", Act::Talk),
    ("Mute or Unmute the Voice", "silent quiet read aloud speak sound", Act::Set(Opt::Speak)),
    ("Weather and What to Wear", "rain umbrella snow temperature forecast town clothes", Act::Weather),
    ("Live Wallpaper", "animated moving background desktop rain snow stars", Act::Weather),
    ("AI Tokens", "claude usage cost", Act::Activity),
    ("Control Centre", "brightness volume bluetooth wifi", Act::Quick),
    ("Glide Settings", "dock widgets corners accent gestures", Act::Settings),
];

pub fn search(text: &str, entries: &[Entry], cfg: &Config) -> Vec<Found> {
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
    if let Some((name, day, time)) = crate::hint::request(text, today(), hands()) {
        out.push(Found::Remind(name, day, time));
    }
    if let Some(v) = query::calc(text) {
        out.push(Found::Sum(v));
    }
    if let Some(t) = query::timer(text) {
        out.push(Found::Timer(t));
    }
    let apps = entries.iter().enumerate().filter_map(|(i, e)| Some((query::score(text, &e.name)? + uses(e).min(60) as i32, Found::App(i))));
    let pages = PAGES.iter().filter_map(|(n, u)| Some((query::score(text, n)? - 45, Found::Page(n, u))));
    let word = text.trim().to_lowercase();
    let own = OWN.iter().filter_map(|(n, words, a)| {
        let named = query::score(text, n).filter(|s| *s >= 150);
        let meant = (word.len() > 2 && words.split(' ').any(|w| w.starts_with(&word))).then_some(320);
        Some((named.max(meant)?, Found::Own(n, a.clone())))
    });
    let mut ranked: Vec<_> = apps.chain(pages).chain(own).collect();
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

/// Several words may be for an AI. A question comes first, but only to the one on this computer:
/// what goes to Claude has to be chosen.
fn with_ask(mut found: Vec<Found>, text: &str, small: bool, claude: bool) -> Vec<Found> {
    if text.split_whitespace().count() < 2 || matches!(found.first(), Some(Found::Remind(..) | Found::Sum(_) | Found::Timer(_))) {
        return found;
    }
    let web = found.pop();
    found.truncate(views::ROWS - 1 - small as usize - claude as usize);
    let first = crate::chat::question(text);
    if small && first {
        found.insert(0, Found::Ask(Who::Small));
    }
    found.extend(web);
    if small && !first {
        found.push(Found::Ask(Who::Small));
    }
    if claude {
        found.push(Found::Ask(Who::Claude));
    }
    found
}

/// Files come after apps, before the web, and have room for five at least.
fn with_files(mut found: Vec<Found>, files: Vec<crate::index::File>) -> Vec<Found> {
    let Some(web) = found.pop() else { return found };
    found.truncate(views::ROWS - 1 - files.len().min(5));
    let room = views::ROWS - 1 - found.len();
    found.extend(files.into_iter().take(room).map(Found::File));
    found.push(web);
    found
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

/// "31 Dec 2026 at 09:05".
pub fn moment() -> String {
    let mut buf = [0u16; 80];
    let n = unsafe { GetDateFormatEx(None, ENUM_DATE_FORMATS_FLAGS(0), None, w!("d MMM yyyy"), Some(&mut buf), None) };
    format!("{} at {}", String::from_utf16_lossy(&buf[..(n - 1).max(0) as usize]), local_time(false))
}

fn today() -> (i32, i32, i32) {
    let t = unsafe { GetLocalTime() };
    (t.wYear as i32, t.wMonth as i32, t.wDay as i32)
}

/// A time as Windows shows it here.
pub fn time_text((h, m): (u16, u16)) -> String {
    let t = SYSTEMTIME { wHour: h, wMinute: m, wYear: 2000, wMonth: 1, wDay: 1, ..Default::default() };
    let mut buf = [0u16; 40];
    let n = unsafe { GetTimeFormatEx(None, TIME_NOSECONDS, Some(&t), None, Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n - 1).max(0) as usize])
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
pub fn to_front(h: HWND) {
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

pub const DOCK: usize = 0;
pub const PANEL: usize = 1;
pub const MENU: usize = 2;
pub const PREVIEW: usize = 3;
pub const ISLAND: usize = 4;
/// Between the dock and the edge below it.
const FLOAT: f32 = 6.0;

fn any_hop(s: &mut Spring, dt: f32, dirty: &mut bool) {
    *dirty |= !s.resting();
    s.step(dt, 0.1);
}

pub fn icon_spring() -> Spring {
    Spring::new(1.0, 28.0, 0.9)
}

pub struct App {
    st: State,
    gfx: Rc<Gfx>,
    glass: [Glass; 5],
    hits: [Vec<(Rect, Act)>; 5],
    dirty: [bool; 5],
    /// The living pictures in the preview: their numbers at Windows, and their places.
    thumbs: Vec<(isize, Rect)>,
    theme: Theme,
    wall: Vec<std::sync::Arc<crate::lens::Part>>,
    /// A window lies behind the dock.
    dock_over: bool,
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
    /// It is out because a window goes into it or comes out of it.
    lifted: bool,
    board: Option<Board>,
    living: Option<crate::live::Live>,
    live_pace: Option<u32>,
    /// When the weather is asked for again, and which rain was spoken of.
    sky_due: Instant,
    sky_said: i64,
    town_nr: u32,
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
    /// Middle of the icon the preview belongs to.
    over_x: f32,
    /// When each window was last in front.
    why: crate::why::Why,
    used: HashMap<isize, Instant>,
    was_front: isize,
    ticks: u32,
    /// The thing to do whose sound was heard.
    rang: u32,
    settling: u32,
    /// A window between its place and the dock, and what the minimised ones look like.
    flow: Option<genie::Flow>,
    kept: HashMap<isize, genie::Kept>,
    /// The line of a menu that was chosen, and how often it has changed since.
    flash: Option<(Act, u32)>,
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

/// What is on a piece of glass.
pub fn draw(ui: &mut Ui, i: usize, size: (f32, f32)) {
    let s = ui.s;
    match (i, &s.panel) {
        (DOCK, _) => ui.dock(size.0, size.1),
        (MENU, _) => ui.bar(size.0),
        (PREVIEW, _) => ui.preview(),
        (ISLAND, _) => {
            if let Some(w) = views::isle(s) {
                ui.isle(w, size);
            }
        }
        (_, Some(Panel::Downloads)) => ui.downloads(),
        (_, Some(Panel::Home)) => ui.home(),
        (_, Some(Panel::Start)) => ui.start(size.0),
        (_, Some(Panel::Chat)) => ui.chat(),
        (_, Some(Panel::Weather)) => ui.weather(),
        (_, Some(Panel::Menu(k))) => ui.menu(k, size.0),
        (_, Some(Panel::Quick)) => ui.quick(size.0),
        (_, Some(Panel::System)) => ui.system(size.0),
        (_, Some(Panel::Settings)) => ui.settings(),
        (_, Some(Panel::Memory)) => ui.memory(),
        (_, Some(Panel::Calm)) => ui.calm(),
        (_, Some(Panel::Activity)) => ui.activity(),
        (_, Some(Panel::Network)) => ui.network(),
        (_, Some(Panel::Bar(..))) => ui.bar_menu(size.0),
        (_, None) => {}
    }
}

impl App {
    pub fn new(cfg: Config, replace: bool) -> Result<App> {
        unsafe {
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
            let _ = CODES.set(Codes { shell: RegisterWindowMessageW(w!("SHELLHOOK")), explorer: RegisterWindowMessageW(w!("TaskbarCreated")), minimise: genie::message() });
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
                Glass::new(&gfx, rect(sw / 2.0 - 100.0, sh, 200.0, 120.0), Kind::Panel)?,
                Glass::new(&gfx, rect(sw / 2.0 - 40.0, 3.0, 80.0, BAR - 6.0), Kind::Panel)?,
            ];
            for i in [MENU, DOCK, PREVIEW, PANEL, ISLAND] {
                root.Children()?.InsertAtTop(&glass[i].root)?;
            }

            let _ = RegisterShellHookWindow(input);
            let _ = RegisterPowerSettingNotification(HANDLE(input.0), &PANEL_BRIGHTNESS, DEVICE_NOTIFY_WINDOW_HANDLE);
            let _ = RegisterPowerSettingNotification(HANDLE(input.0), &CHARGER, DEVICE_NOTIFY_WINDOW_HANDLE);
            SetTimer(Some(input), TICK, 2000, None);

            let day = today();
            let st = State {
                battery: sys::battery(),
                brightness: sys::brightness(),
                mode: sys::power_mode(),
                refresh: sys::refresh(),
                front: GetForegroundWindow().0 as isize,
                time: local_time(false),
                clock: hands(),
                disk: sys::disk(),
                login: crate::login(),
                light: crate::term::has_light(),
                date: local_time(true),
                today: day,
                month: (day.0, day.1),
                day: today(),
                todo: todo::Todo::load(crate::config::dir().join("todo.toml")),
                ..State::empty(cfg)
            };
            let mut app = App {
                theme: Theme::new(true, true, views::ACCENTS[0]),
                wall: vec![],
                dock_over: true,
                st,
                gfx,
                glass,
                hits: Default::default(),
                dirty: [true; 5],
                thumbs: vec![],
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
                lifted: false,
                board: None,
                living: None,
                live_pace: None,
                sky_due: Instant::now(),
                sky_said: 0,
                town_nr: 0,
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
                over_x: 0.0,
                why: Default::default(),
                used: HashMap::new(),
                was_front: 0,
                ticks: 0,
                rang: 0,
                settling: 0,
                flow: None,
                kept: HashMap::new(),
                flash: None,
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
            if !crate::demo::on() {
                app.look_at_stack();
                crate::stack::start();
                crate::notify::start();
            }
            if app.st.cfg.find_files && !crate::demo::on() {
                crate::index::start();
            }
            sys::read_design_capacity();
            if replace {
                // Without a guard the taskbar and the touchpad stay as they are.
                app.guarded = taskbar::start_guard();
                app.st.replaced = app.st.cfg.replace_taskbar && app.guarded && taskbar::hide();
                app.set_gestures();
                app.reserve();
                keys::take(app.st.cfg.take_keys);
            }
            genie::heal();
            // The island swings a little more than the rest.
            app.glass[ISLAND].tune(16.5, 0.72);
            app.set_corners();
            app.set_lights();
            nap::set(app.replace && app.st.cfg.nap);
            crate::past::set(app.st.cfg.remember && !crate::demo::on());
            if app.replace && !crate::demo::on() && !crate::rules::testing() {
                crate::remove::watch(|text| post(Msg::Notice(crate::notify::Notice { app: crate::apps::TASKS.into(), name: "Remove Apps".into(), title: text, body: vec!["An update of Windows may have brought it back. Click to see it.".into()], ..Default::default() })));
            }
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
                Ok("chat") => app.st.panel = Some(Panel::Chat),
                Ok("weather") => app.st.panel = Some(Panel::Weather),
                Ok("settings") => app.st.panel = Some(Panel::Settings),
                Ok("memory") => app.act(Act::Memory),
                Ok("calm") => app.act(Act::Calm),
                Ok("downloads") => {
                    app.layout();
                    app.paint();
                    app.act(Act::Stack);
                }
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
            if app.st.cfg.small_ai && !crate::demo::on() {
                crate::brain::turn(true);
            }
            if rules::testing() && std::env::var("GLIDE_SHOW").as_deref() == Ok("notice") {
                post(Msg::Notice(crate::notify::Notice { id: 1, name: "Mail".into(), title: "Mia".into(), body: vec!["Can you send me the slides for the workshop tomorrow at 3pm?".into()], ..Default::default() }));
            }
            if rules::testing() && std::env::var_os("GLIDE_HEAR").is_some() && app.st.panel == Some(Panel::Chat) {
                app.mic();
            }
            // A question for a test.
            if let Some(q) = std::env::var("GLIDE_QUERY").ok().filter(|q| rules::testing() && !q.is_empty() && app.st.panel == Some(Panel::Chat)) {
                app.st.chat.draft = q;
                app.chat_send();
            }
            // Terminals that a shutdown cut off.
            if (replace || rules::testing()) && !crate::demo::on() && app.st.cfg.terminal_again {
                crate::again::open_all();
            }
            app.st.query = std::env::var("GLIDE_QUERY").unwrap_or_default();
            app.find();
            Ok(app)
        }
    }

    pub fn run(mut self) {
        let mut m = MSG::default();
        let mut last = Instant::now();
        let mut moved = false;
        while !self.quit {
            self.update();
            if moved && !self.moving() {
                self.gfx.trim();
            }
            moved = self.moving();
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
        self.living = None;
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
        if !rules::widgets(&self.st.cfg) {
            self.board = None;
            return;
        }
        if self.board.is_none() {
            self.board = Board::new(&self.gfx, BOARD).ok();
        }
        if let Some(b) = &mut self.board {
            b.look(&self.theme, self.wall.len() > 1, self.theme.tint.3 < 1.0 && self.st.cfg.glass >= views::OFFERED);
            b.place(self.screen, self.scale, self.st.cfg.widgets_left);
        }
        self.read_wall();
    }

    /// What the clear glass bends. Only the main screen at the corner of the desktop has one.
    fn read_wall(&mut self) {
        let s = self.screen;
        if !views::bends(self.st.cfg.glass) || self.theme.tint.3 >= 1.0 || (s.left, s.top) != (0, 0) {
            if !self.wall.is_empty() {
                post(Msg::Wall(vec![]));
            }
            return;
        }
        let dock = RECT { top: s.bottom - (150.0 * self.scale) as i32, ..s };
        let board = self.board.as_ref().map_or(RECT { right: 2, bottom: 2, ..s }, Board::area);
        crate::lens::ask((s.right, s.bottom), vec![dock, board], self.st.cfg.glass == views::WALLPAPER || self.st.panel == Some(Panel::Settings));
    }

    /// Whether anything but the wallpaper is behind the dock.
    fn look_behind(&mut self) {
        if self.wall.is_empty() {
            return;
        }
        let (x, y, w) = self.dock_rest();
        let px = |v: f32| (v * self.scale) as i32;
        let dock = RECT { left: px(x), top: px(y), right: px(x + w), bottom: px(y + self.st.shelf()) };
        let over = self.st.wins.iter().any(|w| {
            let (mut r, mut both) = (RECT::default(), RECT::default());
            unsafe { !IsIconic(hwnd(w.hwnd)).as_bool() && GetWindowRect(hwnd(w.hwnd), &mut r).is_ok() && IntersectRect(&mut both, &r, &dock).as_bool() }
        });
        self.dirty[DOCK] |= over != self.dock_over;
        self.dock_over = over;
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
        self.glass.iter().any(Glass::moving) || self.icons_moving() || !self.st.stack_hop.resting() || !self.st.stack_at.resting() || !self.st.stack_out.resting() || self.st.groups.iter().any(|g| !g.hop.resting()) || self.board.as_ref().is_some_and(Board::moving) || self.over.as_ref().is_some_and(Expose::moving) || self.pages.is_some() || self.flow.is_some() || self.st.knobs.borrow().values().any(|s| !s.resting())
    }

    fn step(&mut self, dt: f32) {
        for g in &mut self.glass {
            g.step(dt);
            let _ = g.apply(self.scale);
        }
        let call = self.flow.as_mut().and_then(|f| f.step(dt).then_some(f.hwnd));
        if let Some(h) = call {
            self.let_others_forward();
            to_front(hwnd(h));
        }
        if self.flow.as_ref().is_some_and(genie::Flow::over) {
            self.flow = None;
            self.lift(400);
            self.look_behind();
        }
        let mut slides = false;
        for s in self.st.knobs.borrow_mut().values_mut().filter(|s| !s.resting()) {
            s.step(dt, 0.004);
            slides = true;
        }
        self.dirty[PANEL] |= slides;
        self.place_thumbs();
        any_hop(&mut self.st.stack_hop, dt, &mut self.dirty[DOCK]);
        if !self.st.stack_out.resting() {
            self.st.stack_out.step(dt, 0.002);
            self.dirty[PANEL] = true;
        }
        if !self.st.stack_at.resting() {
            self.st.stack_at.step(dt, 0.2);
            self.dirty[PANEL] = true;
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
        self.st.groups.retain(|g| !(g.going && g.scale.resting()));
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
                let dock = self.dirty[DOCK];
                self.layout();
                self.paint();
                // An icon can grow under a pointer that holds still.
                if let Some(p) = self.mouse.filter(|_| dock && self.on_dock) {
                    let to = self.under(p).map(|h| (h.0, h.2));
                    if to != self.hover && matches!(to, Some((DOCK, _))) {
                        self.point(to);
                    }
                }
            }
            if let (Some(b), true) = (&mut self.board, board) {
                b.paint(&self.gfx, &self.st, self.theme, self.calm, self.wall.get(1).map(|w| &**w));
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
        self.seen().dock_down()
    }
    fn seen(&self) -> rules::Seen {
        let open = rules::open(self.st.panel.as_ref(), self.st.menu_from_bar);
        rules::Seen { hidden: self.hidden, autohide: self.st.cfg.autohide, lean: self.lean, dock_up: self.dock_up, bar_up: self.bar_up, lifted: self.lifted, open }
    }
    fn from_dock(&self) -> bool {
        self.seen().open == rules::Open::Dock
    }
    fn bar_down(&self) -> bool {
        self.seen().bar_down()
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
        self.look_behind();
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
            self.dirty = [true; 5];
        }
    }

    fn fan(&self) -> bool {
        self.st.panel == Some(Panel::Downloads) && views::shelf_view(&self.st) == views::Shelf::Fan
    }
    /// Tell the thread that reads the folder what is seen of it.
    fn look_at_stack(&self) {
        let r = views::shelf_rows(&self.st);
        // One row more on each side, so that it is there before it comes in.
        let from = ((self.st.stack_at.target() / r.row) as usize).saturating_sub(1) * r.beside;
        crate::stack::look(crate::stack::Wish { dir: self.st.stack_dirs.last().cloned(), sort: self.st.cfg.stack_sort, from });
    }
    fn stack_to(&mut self, dirs: Vec<String>) {
        self.st.stack_dirs = dirs;
        self.st.stack_at.jump(0.0);
        self.st.stack_pick = None;
        self.look_at_stack();
        self.dirty[PANEL] = true;
    }
    fn scroll_stack(&mut self, to: f32) {
        let r = views::shelf_rows(&self.st);
        self.st.stack_at.to(to.clamp(0.0, (r.all - r.seen).max(0.0)));
        if self.calm {
            self.st.stack_at.jump(self.st.stack_at.target());
        }
        self.look_at_stack();
        self.dirty[PANEL] = true;
    }
    fn stack_key(&mut self, k: VIRTUAL_KEY) {
        let n = self.st.stack.items.len();
        let (view, r) = (views::shelf_view(&self.st), views::shelf_rows(&self.st));
        if k == VK_BACK && !self.st.stack_dirs.is_empty() {
            return self.act(Act::StackBack);
        }
        if n == 0 {
            return;
        }
        let at = self.st.stack_pick;
        if k == VK_RETURN {
            if let Some(i) = at {
                self.act(views::stack_act(&self.st, i));
            }
            return;
        }
        // The fan grows upwards.
        let fan = view == views::Shelf::Fan;
        let by = match k {
            VK_UP if fan => 1,
            VK_DOWN if fan => -1,
            VK_DOWN => r.beside as i32,
            VK_UP => -(r.beside as i32),
            VK_RIGHT | VK_TAB if view == views::Shelf::Grid => 1,
            VK_LEFT if view == views::Shelf::Grid => -1,
            _ => return,
        };
        let last = if fan { views::fan_shown(&self.st) } else { n } as i32;
        let i = at.map_or(0, |i| (i as i32 + by).clamp(0, last)) as usize;
        self.st.stack_pick = Some(i);
        let y = (i / r.beside) as f32 * r.row;
        let now = self.st.stack_at.target();
        self.scroll_stack(if y < now { y } else { now.max(y + r.row - r.seen) });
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
        self.dirty = [true; 5];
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
        let (rest, now) = (self.st.dock_plain(), self.st.dock_row(true));
        // Around the middle, also while an icon comes or goes.
        let x = (w - rest.width) / 2.0 + self.at - dock::carry(&rest, &now, self.at);
        let y = if self.hidden || self.dock_down() { full + 40.0 } else { rest_y };
        if live {
            self.glass[DOCK].go(rect(x, y, now.width, self.st.shelf()), 20.0, self.calm);
            self.glass[DOCK].follow(x, now.width);
        } else {
            self.glass[DOCK].go(rect(rest_x, y, rest_w, self.st.shelf()), 20.0, self.calm);
        }
        self.glass[DOCK].live = live;
        let wall = self.wall.first().filter(|_| !self.dock_over).cloned();
        // Out of the picture there is nothing to bend.
        if y < full {
            let _ = self.glass[DOCK].bend(&self.gfx, wall.as_deref(), (0, 0), self.scale);
        }

        let y = if self.bar_down() { -BAR - 2.0 } else { 0.0 };
        self.glass[MENU].clear = !self.wall.is_empty() && !self.lean.0;
        self.glass[MENU].go(rect(0.0, y, w, BAR), 0.0, self.calm);

        // The numbers are only read while somebody looks at them.
        let looks = matches!(self.st.panel, Some(Panel::Activity | Panel::Network));
        if looks != self.looks {
            self.looks = looks;
            let _ = self.watcher.send(Cmd::Open(looks));
        }
        let below = BAR + 7.0;
        self.st.room = full - below - 9.0;
        let size = views::panel_size(&self.st);
        let fan = self.fan();
        if size.is_some() {
            self.glass[PANEL].bare = fan;
        }
        if let Some((pw, ph)) = size {
            let (x, y) = match &self.st.panel {
                Some(Panel::Home | Panel::Quick) => (w - pw - 9.0, below),
                Some(Panel::System) => (8.0, below),
                Some(Panel::Bar(..)) => (self.menu_x, BAR + 3.0),
                Some(Panel::Settings | Panel::Memory | Panel::Calm | Panel::Activity | Panel::Network | Panel::Chat | Panel::Weather) => ((w - pw) / 2.0, ((full - ph) * 0.42).max(below)),
                Some(Panel::Start) => ((w - pw) / 2.0, (full * 0.17).max(below)),
                Some(Panel::Menu(_)) if self.st.menu_from_bar => (46.0, below),
                Some(Panel::Downloads) if fan => (self.menu_x - views::FAN_AT, rest_y - ph - 8.0),
                Some(Panel::Menu(_) | Panel::Downloads) => (self.menu_x - pw / 2.0, rest_y - ph - 14.0),
                None => ((w - pw) / 2.0, below),
            };
            let y = if matches!(self.st.panel, Some(Panel::Bar(..))) { y } else { y.max(below) };
            let r = rect(x.clamp(8.0, (w - pw - 8.0).max(8.0)), y, pw, ph);
            let radius = match &self.st.panel {
                Some(Panel::Menu(_) | Panel::System | Panel::Bar(..)) => 11.0,
                Some(Panel::Start) => 22.0,
                None => ph / 2.0,
                _ if fan => 0.0,
                _ => 24.0,
            };
            // From nowhere it appears in its place; from another panel it moves over.
            let fresh = self.glass[PANEL].gone();
            // What belongs to an icon in the dock comes out of it.
            let dock = self.from_dock();
            let button = |a: Act| self.hits[MENU].iter().find(|h| h.1 == a).map(|h| (h.0.mid().0, BAR));
            // And what belongs to a button in the menu bar out of that.
            let (from, least) = match &self.st.panel {
                // The things in it fly out one by one.
                _ if fan => (Some((self.menu_x, rest_y + 8.0)), 1.0),
                _ if dock => (Some((self.menu_x, rest_y + 8.0)), 0.08),
                Some(Panel::Home) => (button(Act::Home), 0.72),
                Some(Panel::Quick) => (button(Act::Quick), 0.72),
                Some(Panel::System) => (button(Act::System), 0.88),
                Some(Panel::Bar(..)) => (Some((self.menu_x + 20.0, BAR)), 0.88),
                Some(Panel::Menu(_)) => (Some((66.0, BAR)), 0.88),
                _ => (None, 0.9),
            };
            (self.glass[PANEL].from, self.glass[PANEL].least) = (from, least);
            self.glass[PANEL].go(r, radius, self.calm || fresh);
        }
        self.glass[PANEL].show(size.is_some());
        if let Some((pw, ph)) = views::preview_size(&self.st) {
            let r = rect((self.over_x - pw / 2.0).clamp(8.0, (w - pw - 8.0).max(8.0)), rest_y - ph - 26.0, pw, ph);
            let fresh = self.glass[PREVIEW].gone();
            self.glass[PREVIEW].from = Some((self.over_x, rest_y + 8.0));
            self.glass[PREVIEW].least = 0.08;
            self.glass[PREVIEW].go(r, 16.0, self.calm || fresh);
        }
        self.glass[PREVIEW].show(!self.st.preview.is_empty());
        // The small island belongs to the menu bar and goes with it; what is new comes in any case.
        let isle = views::isle(&self.st).filter(|i| !self.hidden && !(self.bar_down() && matches!(i, Isle::Music | Isle::Timer | Isle::Open)));
        if let Some(i) = isle {
            self.st.isle_width = self.st.media.as_ref().map_or(0.0, |m| self.gfx.text_width(&m.title, 12.5, 600) + 1.0).min(170.0);
            let (pw, ph) = views::isle_size(&self.st, i).0;
            let y = if self.bar_down() { 8.0 } else { 3.0 };
            // Not over the menus of the program in front.
            let free = self.hits[MENU].iter().filter(|h| matches!(h.1, Act::BarMenu(_))).map(|h| h.0.right() + 8.0).fold(8.0, f32::max);
            let x = ((w - pw) / 2.0).max(if ph < BAR { free } else { 8.0 });
            if self.glass[ISLAND].gone() {
                // It begins as a drop and flows apart.
                self.glass[ISLAND].go(rect(x + pw / 2.0 - 30.0, y, 60.0, BAR - 6.0), (BAR - 6.0) / 2.0, true);
            }
            self.glass[ISLAND].go(rect(x, y, pw, ph), (ph / 2.0).min(30.0), self.calm);
        }
        self.glass[ISLAND].show(isle.is_some());
        let plays = self.st.media.as_ref().filter(|m| m.playing);
        let beat = match (isle, plays) {
            (Some(Isle::Music), Some(m)) => Some(((19.0, (BAR - 6.0) / 2.0), m)),
            (Some(Isle::Open), Some(m)) => Some(((34.0, 34.0), m)),
            _ => None,
        };
        let beat = beat.map(|(at, m)| {
            let c = m.cover.as_ref().map_or([1.0; 3], Image::glow);
            (at, Rgba(c[0], c[1], c[2], 1.0))
        });
        let _ = self.glass[ISLAND].beat(&self.gfx, beat, self.scale);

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
        if !self.st.preview.is_empty() {
            let r = self.glass[PREVIEW].target();
            region.push([px(r.x), px(r.y), px(r.right()), px(r.bottom()), 32]);
        }
        if self.glass[ISLAND].shown() {
            let r = self.glass[ISLAND].target();
            region.push([px(r.x), px(r.y), px(r.right()), px(r.bottom()), px(self.glass[ISLAND].radius() * 2.0)]);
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
            self.dirty = [true; 5];
            if let Some(b) = &mut self.board {
                b.forget(&self.gfx);
            }
            self.living = None;
            self.set_corners();
            if let Some(o) = &mut self.over {
                o.forget(&self.gfx);
            }
        }
        let (st, theme, gfx, scale) = (&self.st, self.theme, self.gfx.clone(), self.scale);
        for i in 0..5 {
            if !std::mem::take(&mut self.dirty[i]) {
                continue;
            }
            let (size, kind) = match i {
                DOCK => (views::dock_size(st), 0),
                PREVIEW => match views::preview_size(st) {
                    Some(size) => (size, 0),
                    None => {
                        self.hits[i].clear();
                        continue;
                    }
                },
                ISLAND => match views::isle(st).filter(|_| self.glass[ISLAND].shown()) {
                    Some(w) => views::isle_size(st, w),
                    None => {
                        self.hits[i].clear();
                        continue;
                    }
                },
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
                let mut ui = Ui { p, s: st, t: if i == ISLAND { theme.island() } else { theme }, hits: vec![], hover };
                draw(&mut ui, i, size);
                hits = ui.hits;
            });
            self.hits[i] = hits;
            let _ = self.glass[i].apply(scale);
        }
    }

    fn read_theme(&mut self) {
        self.st.dark = registry(PERSONAL, w!("SystemUsesLightTheme")) != Some(1);
        let clear = registry(PERSONAL, w!("EnableTransparency")) != Some(0);
        self.theme = Theme::of(&self.st.cfg, self.st.dark, clear);
        // The glass of old stays as it was; light lies on that of the themes.
        let shiny = clear && self.st.cfg.glass >= views::OFFERED;
        let _ = self.glass[ISLAND].look(&Look { tint: Rgba::hex(0), rim: self.theme.island().rim, shiny: false });
        for (i, g) in self.glass.iter().enumerate().take(ISLAND) {
            let _ = g.look(&Look { tint: if i == PANEL { self.theme.tint } else { self.theme.thin }, rim: self.theme.rim, shiny });
        }
        let mut on: BOOL = true.into();
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        self.calm = !on.as_bool();
        if let Some(b) = &mut self.board {
            b.look(&self.theme, self.wall.len() > 1, self.theme.tint.3 < 1.0 && self.st.cfg.glass >= views::OFFERED);
        }
        self.dirty = [true; 5];
    }

    // ───── what happens ─────

    fn find(&mut self) {
        self.st.found = search(&self.st.query, &self.st.entries, &self.st.cfg);
        if !self.st.query.trim().is_empty() {
            let files = crate::index::find(&self.st.query, views::ROWS - 1);
            self.st.found = with_files(std::mem::take(&mut self.st.found), files);
            let found = std::mem::take(&mut self.st.found);
            self.st.found = with_ask(found, &self.st.query, self.st.cfg.small_ai, crate::chat::claude().is_some());
        }
        self.st.chosen = 0;
        self.st.query_width = self.gfx.text_width(&self.st.query, views::QUERY_SIZE, 400);
        self.dirty[PANEL] = true;
    }

    fn open(&mut self, p: Panel) {
        self.show_windows(None);
        let first = self.st.panel.is_none();
        self.st.armed = None;
        self.st.picked = false;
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
                    (self.st.day, self.st.todo_from) = (self.st.today, 0);
                    self.st.no_media = None;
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
        self.dirty = [true; 5];
        self.set_pace();
        self.reveal();
        if first {
            self.before = unsafe { GetForegroundWindow() }.0 as isize;
        }
        to_front(self.input);
    }

    /// `back`: give the keyboard to the window that had it.
    fn close(&mut self, back: bool) {
        let dock = self.from_dock();
        if self.fan() {
            // Back into the icon, all together.
            self.glass[PANEL].least = 0.08;
        }
        let Some(was) = self.st.panel.take() else { return };
        if was == Panel::Downloads {
            self.stack_to(vec![]);
        }
        // A dock that hides stays while the pointer is on it.
        let (x, y, w) = self.dock_rest();
        if dock && self.mouse.is_some_and(|m| m.1 >= y && m.0 >= x && m.0 < x + w) {
            (self.on_dock, self.dock_up) = (true, true);
        }
        if was == Panel::Chat {
            self.no_mic();
        }
        self.st.armed = None;
        if self.st.drag.take().is_some() {
            // Or the mouse would still belong to a slider nobody sees.
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.st.knobs.borrow_mut().clear();
        self.dirty = [true; 5];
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
        let seconds = self.st.timer.is_some() || ((self.st.panel == Some(Panel::Home) || self.st.isle_open) && self.st.media.as_ref().is_some_and(|m| m.playing));
        unsafe { SetTimer(Some(self.input), TICK, if seconds { 1000 } else { 2000 }, None) };
    }

    /// Something the menu bar shows, and maybe the panel.
    fn state_changed(&mut self) {
        self.board_changed(&[widgets::MUSIC, widgets::SYSTEM]);
        self.dirty[MENU] = true;
        self.dirty[PANEL] = true;
        self.dirty[ISLAND] = true;
    }

    /// How long one stays.
    fn time_notice(&self) {
        // There is something to decide.
        let ms = if self.st.notices.first().is_some_and(|n| n.hint.is_some()) { 12_000 } else { 6000 };
        unsafe { SetTimer(Some(self.input), NOTICE, ms, None) };
    }

    fn next_notice(&mut self) {
        if !self.st.notices.is_empty() {
            self.st.notices.remove(0);
        }
        if self.st.notices.is_empty() {
            unsafe {
                let _ = KillTimer(Some(self.input), NOTICE);
            }
        } else {
            self.time_notice();
        }
        self.dirty[ISLAND] = true;
    }

    fn say(&mut self, symbol: u32, text: String, value: Option<f32>, color: Option<Rgba>, ms: u32) {
        let width = self.gfx.text_width(&text, 14.0, 600);
        self.st.toast = Some(Toast { symbol, text, value, color, width });
        self.dirty[ISLAND] = true;
        unsafe { SetTimer(Some(self.input), TOAST, ms, None) };
    }

    fn start_timer(&mut self, secs: u64) {
        self.st.timer = Some(match self.st.timer {
            Some((end, total)) if secs == 0 => (end + Duration::from_secs(300), total + 300),
            _ => (SystemTime::now() + Duration::from_secs(secs), secs),
        });
        self.dirty = [true; 5];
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
        // The first time all of them are just there.
        let first = st.groups.is_empty();
        let mut old: HashMap<String, (usize, Group)> = st.groups.drain(..).enumerate().map(|(i, g)| (g.key.clone(), (i, g))).collect();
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
        let room = (((self.screen.right - self.screen.left) as f32 / self.scale - 352.0) / (st.icon() + 8.0)).max(3.0) as usize;
        order.truncate(room);
        for key in order {
            let wins: Vec<isize> = st.wins.iter().filter(|w| w.key == key).map(|w| w.hwnd).collect();
            let mut g = old.remove(&key).map(|g| g.1).unwrap_or_else(|| {
                let mut scale = icon_spring();
                if !first {
                    scale.jump(0.0);
                    scale.to(1.0);
                }
                Group { key, wins: vec![], scale, hop: Spring::new(0.0, 16.0, 0.4), calls: false, going: false }
            });
            if std::mem::take(&mut g.going) {
                g.scale.to(1.0);
            }
            if wins.contains(&st.front) || wins.is_empty() {
                g.calls = false;
            }
            g.wins = wins;
            st.groups.push(g);
        }
        // What has ended shrinks where it was.
        let mut gone: Vec<(usize, Group)> = old.into_values().collect();
        gone.sort_by_key(|g| g.0);
        for (i, mut g) in gone {
            g.wins.clear();
            (g.going, g.calls) = (true, false);
            g.scale.to(0.0);
            st.groups.insert(i.min(st.groups.len()), g);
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
        // Back by another way, or closed: its picture is of no use any more.
        let busy = self.flow.as_ref().map(|f| f.hwnd);
        self.kept.retain(|h, _| busy == Some(*h) || unsafe { IsIconic(hwnd(*h)).as_bool() });
        for w in &st.wins {
            self.used.entry(w.hwnd).or_insert(now);
        }
        for h in [self.was_front, st.front] {
            if let Some(t) = self.used.get_mut(&h) {
                *t = now;
            }
        }
        self.was_front = st.front;
        self.look_behind();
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
        self.live();
        // Once more: a live wallpaper that has just come may lie above them.
        if let Some(b) = self.board.as_ref().filter(|_| self.living.is_some() && !self.covered) {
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
            self.dirty = [true; 5];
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
            self.dirty = [true; 5];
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
                Hot::Tasks => crate::tasks::call(),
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
            Msg::Mute(what, id) => {
                // An open panel has no room for messages, but the music in it has.
                if self.st.panel.is_none() {
                    self.say(views::MUTE, format!("{what} did not start"), None, Some(views::WARN), 3000);
                }
                self.st.no_media = Some((what, id));
            }
            Msg::Media(at, all) => {
                if all.iter().any(|m| m.playing && self.st.no_media.as_ref().is_some_and(|(what, _)| m.title.starts_with(what.as_str()))) {
                    self.st.no_media = None;
                }
                self.st.media = at.map(|i| all[i].clone());
                self.st.players = all;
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
            Msg::Pour(h, shot) => self.start_flow(h, true, shot),
            Msg::Rise(h, shot) => self.start_flow(h, false, shot),
            Msg::Kept(h, k) => {
                // The one that has been in there longest makes room.
                if self.kept.len() >= genie::MOST {
                    if let Some(old) = self.kept.keys().copied().min_by_key(|h| self.used.get(h).copied()) {
                        self.kept.remove(&old);
                    }
                }
                self.kept.insert(h, *k);
            }
            Msg::Weather(at, got) => {
                // Of a town that is not the chosen one any more.
                if self.st.cfg.weather_at != Some(at) {
                    return;
                }
                self.sky_due = Instant::now() + if got.is_ok() { crate::weather::OFTEN } else { crate::weather::AGAIN };
                match got {
                    Ok(w) => {
                        self.st.weather = Some(w);
                        self.st.weather_note.clear();
                    }
                    Err(e) => self.st.weather_note = e,
                }
                self.sky_changed();
                self.live();
            }
            Msg::Towns(nr, got) if nr == self.town_nr => {
                match got {
                    Ok(t) if t.is_empty() => self.st.weather_note = "No town with this name was found".into(),
                    Ok(t) => {
                        self.st.weather_note.clear();
                        self.st.towns = t;
                    }
                    Err(e) => self.st.weather_note = e,
                }
                self.sky_changed();
            }
            Msg::Towns(..) => {}
            Msg::Wall(w) => {
                self.wall = w;
                self.look_behind();
                self.glass[DOCK].unbend();
                self.dirty[DOCK] = true;
                self.dirty[MENU] = true;
                if let Some(b) = &mut self.board {
                    b.look(&self.theme, self.wall.len() > 1, self.theme.tint.3 < 1.0 && self.st.cfg.glass >= views::OFFERED);
                    b.unbend();
                }
            }
            Msg::Tone(t) if t != self.st.cfg.tone => {
                self.st.cfg.tone = t;
                self.st.cfg.save();
                self.read_theme();
            }
            Msg::Tone(_) => {}
            // Windows shows its own banner; here it is gone at once.
            Msg::Notice(n) if n.id != 0 && crate::hint::secret(&format!("{} {}", n.title, n.body.join(" "))) => {}
            Msg::Notice(mut n) => {
                if self.st.cfg.island && !self.hidden {
                    // Only what came from Windows; what Glide says itself needs no buttons.
                    if self.st.cfg.suggest && n.id != 0 {
                        let (from, text) = if n.body.is_empty() { (String::new(), n.title.clone()) } else { (n.title.clone(), n.body.join(" ")) };
                        n.hint = crate::hint::weigh(&from, &text, today(), hands());
                        if n.hint.as_ref().is_some_and(|h| h.plain && h.remind.is_some()) {
                            crate::brain::name(n.id, &n.name, &from, &text);
                        }
                    }
                    n.body = views::wrap(&n.body.join("  "), views::NOTICE - 92.0, |t| self.gfx.text_width(t, 13.0, 400));
                    if n.name.is_empty() {
                        n.name = self.st.name(&n.app);
                    }
                    self.read_out(&n);
                    self.st.notices.push(n);
                    // Who comes back to the desk need not see all of them pass.
                    if self.st.notices.len() > 5 {
                        self.st.notices.remove(1);
                    }
                    if self.st.notices.len() == 1 {
                        self.time_notice();
                    }
                    self.dirty[ISLAND] = true;
                }
            }
            Msg::Named(id, name) => {
                if let Some(n) = self.st.notices.iter_mut().find(|n| n.id == id) {
                    if let Some(h) = &mut n.hint {
                        (h.name, n.named) = (name, true);
                        self.dirty[ISLAND] = true;
                    }
                }
            }
            Msg::Brain => {
                self.dirty[PANEL] = true;
                if let crate::brain::State::Failed(why) = crate::brain::state() {
                    self.say(views::BELL, format!("Small AI: {why}"), None, Some(views::WARN), 8000);
                }
            }
            Msg::Piece(id, t) => {
                if self.st.chat.add(id, &t) {
                    self.chatted();
                }
            }
            Msg::Answered(id, trouble) => {
                if self.st.chat.end(id, trouble) {
                    self.chatted();
                }
            }
            Msg::Ear(id, now) if crate::hear::wanted(id) => {
                self.st.ear = now;
                self.dirty[PANEL] |= matches!(self.st.panel, Some(Panel::Chat));
            }
            Msg::Heard(id, r) if crate::hear::wanted(id) => {
                self.no_mic();
                match r {
                    Ok(t) if self.st.panel == Some(Panel::Chat) && !self.st.chat.busy => {
                        let d = &mut self.st.chat.draft;
                        *d = format!("{} {t}", d.trim()).trim().chars().take(8000).collect();
                        self.chat_send();
                    }
                    Ok(_) => {}
                    Err(why) => self.st.ear_note = why,
                }
                self.dirty[PANEL] = true;
            }
            // From a turn that was given up.
            Msg::Ear(..) | Msg::Heard(..) => {}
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
                self.dirty = [true; 5];
                self.find();
            }
            Msg::Icon(i, key) => {
                self.st.icons.insert(key, i);
                self.dirty[ISLAND] |= !self.st.notices.is_empty();
                self.dirty[DOCK] = true;
                self.dirty[PANEL] = true;
            }
            Msg::DesignCapacity(v) => self.st.design = Some(v),
            Msg::Touch(Gesture::Slide(dx)) => self.slide_pages(dx),
            Msg::Touch(Gesture::SlideEnd(v)) => self.end_pages(v),
            Msg::Touch(g) => self.gesture(g),
            Msg::Stack(s, new) => {
                let top = self.st.stack_dirs.last();
                // The answer to what was asked before the last click is of no use.
                if top.is_some_and(|d| *d != s.dir) || (top.is_none() && Some(&s.dir) != crate::stack::folder().as_ref()) {
                    self.st.stack.coming = s.coming;
                } else {
                    let same = self.st.stack.items.iter().map(|i| &i.path).eq(s.items.iter().map(|i| &i.path));
                    if !same {
                        // Under the finger there may be another one now.
                        self.pressed.take_if(|a| matches!(a, Act::Download(_)));
                        self.st.stack_pick = None;
                    }
                    for old in self.st.stack.items.iter().filter_map(|i| i.pic.as_ref()) {
                        if !s.items.iter().filter_map(|i| i.pic.as_ref()).any(|p| std::sync::Arc::ptr_eq(&p.px, &old.px)) {
                            self.gfx.drop_image(old);
                        }
                    }
                    self.st.stack = *s;
                    if self.st.panel == Some(Panel::Downloads) {
                        self.scroll_stack(self.st.stack_at.target());
                    }
                }
                if new > 0 && self.st.panel != Some(Panel::Downloads) {
                    self.st.fresh += new;
                    self.st.stack_hop.kick(-420.0);
                }
                self.dirty[DOCK] = true;
                self.dirty[PANEL] |= self.st.panel == Some(Panel::Downloads);
            }
            Msg::Files => {
                if self.st.panel == Some(Panel::Start) && !self.st.query.trim().is_empty() {
                    self.find();
                }
            }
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

    fn read_calm(&mut self, c: &crate::calm::Calm) {
        (self.st.calm, self.st.calmed) = (c.read(), c.changed());
        self.dirty[PANEL] = true;
    }

    fn read_memory(&mut self) {
        let was = std::mem::take(&mut self.st.memory.starters);
        self.st.memory = crate::memory::read(&mut self.why, self.st.disk);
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
        self.look_behind();
        self.ticks += 1;
        self.why.note(crate::memory::raw);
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
        if self.st.media.as_ref().is_some_and(|m| m.playing) {
            self.dirty[PANEL] |= self.st.panel == Some(Panel::Home);
            self.dirty[ISLAND] |= self.st.isle_open;
        }
        self.remind();
        self.look_at_sky();
        let time = local_time(false);
        if time != self.st.time {
            self.st.time = time;
            self.st.date = local_time(true);
            self.st.clock = hands();
            self.board_changed(&[widgets::CLOCK, widgets::CALENDAR, widgets::TODO, widgets::WEATHER]);
            let now = today();
            if self.st.day == self.st.today {
                self.st.day = now;
            }
            self.st.today = now;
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
            Ev::Leave if crate::demo::on() || crate::demo::still() => {}
            Ev::Leave => {
                self.touch(None);
                self.mouse = None;
                self.point(None);
            }
            Ev::Down(..) if self.flash.is_some() => {}
            Ev::Down(x, y) => {
                let p = self.units(x, y);
                self.pressed = None;
                self.touch(Some(p));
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
                } else if self.fan() && self.glass[PANEL].target().has(p.0, p.1) {
                    // Beside the fan there is nothing.
                    self.close(true);
                }
            }
            Ev::Up(x, y) => {
                self.touch(None);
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
                        self.choose(a);
                    }
                }
            }
            Ev::RightUp(x, y) => match self.under(self.units(x, y)).map(|h| h.2) {
                Some(Act::App(k)) => self.app_menu(k, false),
                Some(Act::Go(views::TRASH)) => {
                    let _ = self.apps.send(Job::CountBin);
                    self.dock_menu(views::TRASH, x);
                }
                Some(Act::Stack) => self.dock_menu(views::DOWNLOADS, x),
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
                Some(Act::Download(i)) => {
                    if let Some(f) = self.st.stack.items.get(i).cloned() {
                        self.show_file(f.path);
                    }
                }
                Some(Act::Pick(i)) => {
                    if let Some(Found::File(f)) = self.st.found.get(i).cloned() {
                        return self.show_file(f.path);
                    }
                    if let Some(Found::App(a)) = self.st.found.get(i) {
                        let key = self.st.entries[*a].id.clone();
                        self.menu_x = (self.screen.right - self.screen.left) as f32 / self.scale / 2.0;
                        self.st.menu_from_bar = false;
                        self.open(Panel::Menu(key));
                    }
                }
                _ => {}
            },
            Ev::Wheel(d) if self.st.panel == Some(Panel::Downloads) => {
                if !self.fan() {
                    self.scroll_stack(self.st.stack_at.target() - d * 112.0);
                }
            }
            Ev::Wheel(d) if self.st.panel == Some(Panel::Chat) => {
                let all: usize = self.st.chat.all.iter().map(|l| l.lines.len() + 1).sum();
                self.st.chat.up = (self.st.chat.up as f32 + d * 3.0).clamp(0.0, all.saturating_sub(12) as f32) as usize;
                self.dirty[PANEL] = true;
            }
            Ev::Wheel(d) => match self.hover.as_ref() {
                Some((_, Act::Brightness)) => {
                    let v = (self.st.brightness.unwrap_or(50) as f32 + d * 5.0).clamp(1.0, 100.0);
                    self.set_brightness(v / 100.0);
                }
                Some((PANEL, Act::Done(_) | Act::Forget(_) | Act::Write)) => {
                    let last = views::todo_last(&self.st);
                    self.st.todo_from = if d > 0.0 { self.st.todo_from.saturating_sub(1) } else { (self.st.todo_from + 1).min(last) };
                    self.dirty[PANEL] = true;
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
            Ev::Live => self.living.iter_mut().for_each(crate::live::Live::step),
            Ev::Hover => self.rested(),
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
                self.dirty[ISLAND] = true;
            }
            // Whoever reads it needs a little longer.
            Ev::NoticeOver if matches!(self.hover, Some((ISLAND, _))) => {}
            Ev::NoticeOver => self.next_notice(),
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
            Ev::Wallpaper => self.read_wall(),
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
            Ev::BoardDown(x, y) => {
                if let Some(b) = self.board.as_mut().filter(|_| !self.calm) {
                    b.press(&self.gfx, Some((x, y)));
                }
            }
            Ev::Minimise(h) => self.minimise(h),
            Ev::Lower => {
                unsafe {
                    let _ = KillTimer(Some(self.input), LIFT);
                }
                self.lifted = false;
                self.dirty[DOCK] = true;
            }
            // Dark, bright, and it happens.
            Ev::Flash => {
                let Some((a, n)) = self.flash.take() else { return };
                self.hover = (n > 0).then(|| (PANEL, a.clone()));
                self.dirty[PANEL] = true;
                if n < 2 {
                    self.flash = Some((a, n + 1));
                    return;
                }
                unsafe {
                    let _ = KillTimer(Some(self.input), FLASH);
                }
                if self.st.panel.is_some() {
                    self.act(a);
                }
            }
            Ev::Board(x, y) => {
                if let Some(b) = &mut self.board {
                    b.press(&self.gfx, None);
                }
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

    /// A finger on the glass; `None`: gone.
    fn touch(&mut self, at: Option<(f32, f32)>) {
        let at = at.filter(|_| !self.calm);
        let on = at.and_then(|p| [ISLAND, PANEL, PREVIEW, MENU, DOCK].into_iter().find(|i| (*i == MENU || *i == DOCK || self.glass[*i].shown()) && self.glass[*i].target().has(p.0, p.1)));
        for i in 0..5 {
            let _ = self.glass[i].press(&self.gfx, at.filter(|_| on == Some(i)));
        }
    }

    /// What was clicked. The line of a menu blinks first, so one sees what was chosen.
    fn choose(&mut self, a: Act) {
        let menu = match (&self.st.panel, &a) {
            (Some(Panel::Bar(..)), Act::BarLine(i)) => self.st.bar_lines().get(*i).is_some_and(|l| l.as_ref().is_some_and(|l| l.sub.is_empty())),
            (Some(Panel::Menu(_)), Act::Close(_)) => false,
            (Some(Panel::Menu(_) | Panel::System), _) => matches!(self.hover, Some((PANEL, _))),
            _ => false,
        };
        if !menu || self.calm {
            return self.act(a);
        }
        self.flash = Some((a, 0));
        unsafe { SetTimer(Some(self.input), FLASH, 50, None) };
    }

    // ───── into the dock and out of it ─────

    /// Middle, top and width of the icon of a window, in pixels.
    fn icon_of(&self, h: isize) -> Option<[f32; 3]> {
        let i = self.st.groups.iter().position(|g| g.wins.contains(&h))?;
        let (x, side) = *self.st.dock_row(true).at.get(i + 1)?;
        let (_, y, _) = self.dock_rest();
        let full = (self.screen.bottom - self.screen.top) as f32 / self.scale;
        let y = if self.dock_down() { full } else { y + self.st.shelf() * 0.55 };
        Some([self.glass[DOCK].left() + x + side / 2.0, y, side * 0.8].map(|v| v * self.scale))
    }
    fn pours(&self) -> bool {
        self.st.cfg.genie && !self.calm && !self.hidden && self.over.is_none() && self.pages.is_none()
    }
    /// A dock that hides comes up for the window, and stays for so long.
    fn lift(&mut self, ms: u32) {
        self.lifted = true;
        self.dirty[DOCK] = true;
        unsafe { SetTimer(Some(self.input), LIFT, ms, None) };
    }
    /// Only one at a time; the one on its way is there at once.
    fn hurry(&mut self) {
        if let Some(f) = self.flow.take() {
            let up = f.hwnd;
            let down = f.down;
            drop(f);
            if !down && unsafe { IsIconic(hwnd(up)).as_bool() } {
                to_front(hwnd(up));
            }
        }
    }
    fn minimise(&mut self, h: isize) {
        self.hurry();
        if self.pours() && self.icon_of(h).is_some() {
            // Longer than it can take; the end of the way sets the real time.
            self.lift(2500);
            genie::pour(h, self.screen, self.scale);
        } else {
            genie::minimise(hwnd(h));
        }
    }
    /// To the front, out of the dock if it is in there.
    fn bring(&mut self, h: isize) {
        self.hurry();
        if unsafe { IsIconic(hwnd(h)).as_bool() } && self.pours() && self.icon_of(h).is_some() {
            self.lift(2500);
            let icon = self.st.wins.iter().find(|w| w.hwnd == h).and_then(|w| self.st.icons.get(&w.key).cloned().flatten());
            return genie::rise(h, self.kept.remove(&h), genie::Sheet { dark: self.st.dark, icon }, self.screen, self.scale);
        }
        to_front(hwnd(h));
    }
    fn start_flow(&mut self, h: isize, down: bool, shot: Option<Box<genie::Shot>>) {
        self.hurry();
        let icon = self.icon_of(h).filter(|_| self.pours());
        self.flow = shot.zip(icon).and_then(|(s, i)| genie::Flow::new(&self.gfx, &self.root, h, down, *s, i).ok());
        if self.flow.is_none() {
            self.lift(400);
            if down { genie::minimise(hwnd(h)) } else { to_front(hwnd(h)) }
        }
    }

    // ───── the touchpad ─────

    /// Beside the taskbar the touchpad stays with Windows.
    fn set_gestures(&mut self) {
        let on = self.replace && self.guarded && self.st.cfg.gestures;
        touch::smart(on && self.st.cfg.smart_zoom);
        touch::listen(on);
        if !on {
            crate::zoom::set(false);
        }
        if !on {
            touch::restore(true);
        } else if !touch::take() {
            self.say(views::MUTE, "Gestures work fully after the next sign-in".into(), None, Some(views::WARN), 6000);
        }
    }

    /// Two fingers turn: the picture in Quick Look, or a PDF in Edge, which has keys for it.
    fn turn(&self, clockwise: bool) {
        unsafe {
            if let Ok(h) = FindWindowW(crate::peek::CLASS, None) {
                if IsWindowVisible(h).as_bool() {
                    let _ = PostMessageW(Some(h), crate::peek::TURN, WPARAM(clockwise as usize), LPARAM(0));
                    return;
                }
            }
            let front = GetForegroundWindow();
            let mut title = [0u16; 512];
            let n = GetWindowTextW(front, &mut title) as usize;
            let pdf = String::from_utf16_lossy(&title[..n]).to_lowercase().contains(".pdf");
            if pdf && apps::program(front).to_lowercase().ends_with("\\msedge.exe") {
                let k = if clockwise { VK_OEM_6 } else { VK_OEM_4 };
                keys::press(&[(VK_LCONTROL, true), (k, true), (k, false), (VK_LCONTROL, false)]);
            }
        }
    }

    fn gesture(&mut self, g: Gesture) {
        // Large: whatever the fingers do, it leads back.
        if crate::zoom::on() {
            return crate::zoom::set(false);
        }
        if let Gesture::Turn(clockwise) = g {
            return self.turn(clockwise);
        }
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
            Gesture::Twice => crate::zoom::set(true),
            Gesture::Slide(_) | Gesture::SlideEnd(_) | Gesture::Turn(_) => {}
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
        for i in [ISLAND, PANEL, PREVIEW, MENU, DOCK] {
            let g = self.glass[i].target();
            let inside = match i {
                // Icons stand out of the dock, and the edge of the screen below counts as well.
                DOCK => y > g.y - 32.0,
                ISLAND | PANEL | PREVIEW => self.glass[i].shown() && g.has(x, y),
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
            // It takes a moment to come, less to change, and does not go at once.
            let wait = if matches!(self.hover, Some((ISLAND, _))) { 120 } else if self.st.preview.is_empty() { 450 } else if matches!(self.hover, Some((DOCK, _))) { 90 } else { 260 };
            unsafe { SetTimer(Some(self.input), HOVER, wait, None) };
        }
        if on.is_some() != self.on_dock {
            self.on_dock = on.is_some();
            self.dirty[DOCK] = true;
        }
        // The dock stays while its preview is there.
        let out = self.on_dock || !self.st.preview.is_empty();
        if (self.st.cfg.autohide || self.lean.1) && self.dock_up != out {
            self.dock_up = out;
            self.dirty[DOCK] = true;
        }
        if let Some(m) = on {
            self.at = m.0 - rest_x;
            self.dirty[DOCK] = true;
        }
        let rest = self.st.dock_row(false);
        let [first, desktop, stack, last] = &mut self.st.ends;
        let all = std::iter::once(first).chain(self.st.groups.iter_mut().map(|g| &mut g.scale)).chain([desktop, stack, last]);
        for (s, (x, w)) in all.zip(&rest.at) {
            s.to(if on.is_some() && self.st.cfg.magnify { dock::size(x + w / 2.0 - self.at) } else { 1.0 });
        }
        self.st.groups.iter_mut().filter(|g| g.going).for_each(|g| g.scale.to(0.0));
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
            for i in 0..5 {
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
    /// The pointer has been where it is for a moment.
    fn rested(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.input), HOVER);
        }
        let on = matches!(self.hover, Some((ISLAND, _)));
        if on != self.st.isle_open {
            self.st.isle_open = on;
            self.set_pace();
            self.dirty[ISLAND] = true;
        }
        let key = match &self.hover {
            Some((DOCK, Act::App(k))) if self.st.panel.is_none() => Some(k.clone()),
            Some((PREVIEW, _)) => return,
            // Between two of them, or on the edge around.
            None if !self.st.preview.is_empty() && self.mouse.is_some_and(|m| self.glass[PREVIEW].target().has(m.0, m.1)) => return,
            _ => None,
        };
        self.show_windows(key);
    }

    /// The windows of a program, alive and small, above its icon; `None`: away with them.
    fn show_windows(&mut self, key: Option<String>) {
        let wins: Vec<isize> = key.as_ref().and_then(|k| self.st.groups.iter().find(|g| g.key == *k)).map(|g| g.wins.clone()).unwrap_or_default();
        if wins.is_empty() && self.st.preview.is_empty() || crate::demo::on() {
            return;
        }
        let same = !wins.is_empty() && self.st.preview.iter().map(|s| s.hwnd).eq(wins.iter().take(views::SHOTS).copied());
        if same {
            return;
        }
        for (id, _) in self.thumbs.drain(..) {
            unsafe {
                let _ = DwmUnregisterThumbnail(id);
            }
        }
        self.st.preview.clear();
        let mut x = views::SHOT_PAD;
        for h in wins.into_iter().take(views::SHOTS) {
            let source = hwnd(h);
            let id = unsafe { (!IsIconic(source).as_bool()).then(|| DwmRegisterThumbnail(self.show, source).ok()).flatten() };
            let real = id.and_then(|i| unsafe { DwmQueryThumbnailSourceSize(i) }.ok()).filter(|s| s.cx > 0 && s.cy > 0);
            let (w, high) = real.map_or((190.0, 118.0), |s| views::shot(s.cx as f32, s.cy as f32));
            let at = rect(x, 34.0 + (views::SHOT.1 - high) / 2.0, w, high);
            x += w + 18.0;
            if let Some(id) = id {
                self.thumbs.push((id, at));
            }
            let title = self.st.wins.iter().find(|w| w.hwnd == h).map(|w| w.title.clone()).unwrap_or_default();
            self.st.preview.push(Shot { hwnd: h, key: key.clone().unwrap_or_default(), title, at, alive: id.is_some() });
        }
        if let Some(h) = key.and_then(|k| self.hits[DOCK].iter().find(|h| h.1 == Act::App(k.clone())).map(|h| h.0)) {
            self.over_x = self.glass[DOCK].origin().0 + h.mid().0;
        }
        if self.st.preview.is_empty() {
            self.dock_up = self.on_dock;
        }
        self.dirty[DOCK] = true;
        self.dirty[PREVIEW] = true;
    }

    /// The living pictures go along with the glass they lie on.
    fn place_thumbs(&self) {
        for (id, at) in &self.thumbs {
            let (r, solid) = self.glass[PREVIEW].now(*at);
            let px = |v: f32| (v * self.scale).round() as i32;
            let p = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: RECT { left: px(r.x), top: px(r.y), right: px(r.right()), bottom: px(r.bottom()) },
                opacity: (solid * 255.0) as u8,
                fVisible: true.into(),
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(*id, &p);
            }
        }
    }

    fn open_folder(&mut self, path: &str) {
        self.let_others_forward();
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--files").arg(path).spawn();
        }
        self.close(false);
    }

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

    fn todo_changed(&mut self) {
        self.board_changed(&[widgets::TODO, widgets::CALENDAR]);
        self.dirty[PANEL] = true;
    }

    /// Something to do whose time has come. The sound comes at once; the words wait until they can
    /// be seen, for a panel or a film to go away.
    fn remind(&mut self) {
        let now = (today(), hands());
        let words = match self.st.todo.due(now) {
            Some(i) => Some((i.id, format!("{}  {}", time_text(i.time.unwrap_or_default()), i.text))),
            None => None,
        };
        let seen = self.st.panel.is_none() && !self.hidden;
        if let Some((id, text)) = words {
            if self.rang != id {
                self.rang = id;
                unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
                }
            }
            if seen && self.st.toast.is_none() {
                self.aloud(&match text.split_once("  ") {
                    Some((at, what)) => format!("On your to-do list at {at}: {what}"),
                    None => format!("On your to-do list: {text}"),
                });
                self.st.todo.told(id);
                self.say(views::BELL, text, None, Some(views::WARN), 20_000);
                self.todo_changed();
            }
        } else if seen && self.st.toast.is_none() {
            if let Some(text) = self.st.todo.greeting(now) {
                self.aloud(&text.replacen("Today:", "On your to-do list today:", 1));
                self.say(views::BELL, text, None, None, 12_000);
            }
        }
    }

    fn sky_changed(&mut self) {
        self.board_changed(&[widgets::WEATHER]);
        self.dirty[PANEL] |= self.st.panel == Some(Panel::Weather);
    }

    /// Asks for the weather when it is time, if anything shows it, and says once that rain is near.
    fn look_at_sky(&mut self) {
        let c = &self.st.cfg;
        let Some(at) = c.weather_at.filter(|_| !crate::demo::on()) else { return };
        if !(c.widget_weather || c.live == crate::live::WEATHER || self.st.panel == Some(Panel::Weather)) {
            return;
        }
        if Instant::now() >= self.sky_due {
            // If no answer comes at all.
            self.sky_due = Instant::now() + crate::weather::AGAIN;
            crate::weather::ask(at);
        }
        if !c.widget_weather || self.st.panel.is_some() || self.hidden || self.st.toast.is_some() {
            return;
        }
        let says = self.st.weather.as_ref().and_then(|w| w.warning(crate::ai::now(), time_text));
        // The same rain is not news when the hour moves a little.
        if let Some((from, text)) = says.filter(|(from, _)| from - self.sky_said > 4 * 3600) {
            if !crate::notify::quiet() && !crate::notify::away() {
                self.sky_said = from;
                self.say(0xE753, text, None, None, 12_000);
            }
        }
    }

    fn town_typed(&mut self) {
        self.st.picked &= !self.st.town_draft.is_empty();
        self.st.town_width = self.gfx.text_width(&self.st.town_draft, 14.0, 400);
        self.st.towns.clear();
        self.st.weather_note.clear();
        // An answer to what was there before does not count.
        self.town_nr += 1;
        self.dirty[PANEL] = true;
    }

    /// Enter: looks for the name, or takes the first one that was found.
    fn town_enter(&mut self) {
        if !self.st.towns.is_empty() {
            self.town(0);
        } else if !self.st.town_draft.trim().is_empty() {
            self.town_nr += 1;
            crate::weather::find(self.st.town_draft.clone(), self.town_nr);
        }
    }

    fn town(&mut self, i: usize) {
        let Some(t) = self.st.towns.get(i).cloned() else { return };
        (self.st.cfg.weather_town, self.st.cfg.weather_at) = (t.name, Some(t.at));
        self.st.cfg.save();
        self.st.town_draft.clear();
        self.town_typed();
        self.st.weather = None;
        (self.sky_due, self.sky_said) = (Instant::now(), 0);
        self.look_at_sky();
        self.sky_changed();
        self.live();
    }

    /// The live wallpaper, if somebody can see it and the laptop is plugged in.
    fn live(&mut self) {
        let now = crate::ai::now();
        let sky = self.st.weather.as_ref().filter(|w| !w.stale(now)).map(|w| (w.code, w.day));
        let b = &self.st.battery;
        let rests = self.calm || self.covered || self.hidden || (b.present && !b.plugged) || crate::demo::on() || crate::notify::away() || self.st.wins.iter().any(|w| unsafe { IsZoomed(hwnd(w.hwnd)).as_bool() && !IsIconic(hwnd(w.hwnd)).as_bool() });
        // For looking at it while other windows are open.
        let rests = rests && !(rules::testing() && std::env::var("GLIDE_SHOW").is_ok_and(|v| v == "live"));
        let want = crate::live::scene(self.st.cfg.live, sky).filter(|_| !rests);
        if want.is_some() && self.living.is_none() {
            self.living = crate::live::Live::new(&self.gfx).ok();
        }
        if let Some(l) = &mut self.living {
            if l.show(&self.gfx, want, self.screen, self.scale).is_err() || (want.is_none() && l.empty()) {
                self.living = None;
            }
        }
        let pace = self.living.as_ref().and_then(crate::live::Live::pace);
        if pace != self.live_pace {
            self.live_pace = pace;
            unsafe {
                match pace {
                    Some(ms) => drop(SetTimer(Some(self.input), LIVE, ms, None)),
                    None => drop(KillTimer(Some(self.input), LIVE)),
                }
            }
        }
    }

    /// Not while somebody is away, in a film, does not want to be disturbed or is speaking.
    fn aloud(&self, text: &str) {
        if self.st.cfg.speak && self.st.ear == crate::hear::Now::Idle && !crate::notify::quiet() && !crate::notify::away() {
            crate::voice::say(text);
        }
    }

    /// Who it is from. Ten messages of one person in a minute are said once.
    fn read_out(&mut self, n: &crate::notify::Notice) {
        if n.id == 0 {
            return;
        }
        let text = crate::voice::notice(&n.name, &n.title, n.body.iter().any(|l| !l.is_empty()));
        if self.st.read_out.as_ref().is_none_or(|(t, at)| *t != text || at.elapsed() > Duration::from_secs(60)) {
            self.aloud(&text);
            self.st.read_out = Some((text, Instant::now()));
        }
    }

    /// The microphone is closed, and what was said into it forgotten.
    fn no_mic(&mut self) {
        if !matches!(self.st.ear, crate::hear::Now::Getting(_)) || crate::hear::ready() {
            crate::hear::stop();
            self.st.ear = Default::default();
        }
        self.st.ear_note.clear();
        self.dirty[PANEL] |= self.st.panel == Some(Panel::Chat);
    }

    fn mic(&mut self) {
        use crate::hear::{self, Now};
        if !self.st.cfg.hear {
            // It has to be fetched first, and that is asked.
            if self.st.armed.take() == Some(Act::Mic) {
                self.set(Opt::Hear);
            } else {
                self.st.armed = Some(Act::Mic);
            }
        } else {
            match self.st.ear {
                Now::Listening(_) => hear::enough(),
                Now::Writing => self.no_mic(),
                Now::Getting(_) => {}
                Now::Idle => {
                    self.st.ear_note.clear();
                    if !hear::ready() {
                        self.st.ear = Now::Getting(0);
                        hear::turn(true);
                    } else {
                        // It would hear itself.
                        crate::voice::hush();
                        if self.st.chat.busy {
                            self.chat_send();
                        }
                        self.st.ear = Now::Listening(0.0);
                        hear::listen();
                    }
                }
            }
        }
        self.dirty[PANEL] = true;
    }

    /// Something in the chat is new.
    fn chatted(&mut self) {
        let last = self.st.chat.all.len().saturating_sub(1);
        for (i, l) in self.st.chat.all.iter_mut().enumerate() {
            if i == last || l.lines.is_empty() {
                l.lines = crate::chat::wrap(&l.text, views::SAID, |t| self.gfx.text_width(t, 14.0, 400));
            }
        }
        self.st.picked &= !self.st.chat.draft.is_empty();
        self.st.chat_width = self.gfx.text_width(&self.st.chat.draft, 14.0, 400);
        self.dirty[PANEL] |= self.st.panel == Some(Panel::Chat);
    }

    /// The question goes out, or the answer is stopped.
    fn chat_send(&mut self) {
        if self.st.chat.busy {
            crate::chat::stop();
            let id = self.st.chat.id;
            self.st.chat.end(id, Some("Stopped.".into()));
        } else if self.st.chat.ask() {
            let (d, t) = (today(), hands());
            let day = format!("{} {} {} {}, {:02}:{:02}", ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][query::weekday(d.0, d.1, d.2) as usize], d.2, views::MONTHS[(d.1 - 1) as usize], d.0, t.0, t.1);
            let c = &self.st.chat;
            match c.who {
                Who::Small => crate::brain::ask(c.id, c.past(3000), day),
                Who::Claude => crate::chat::ask_claude(c.id, c.past(60_000), day, self.st.cfg.claude_model.clone()),
            }
        }
        self.chatted();
    }

    fn drafted(&mut self) {
        self.st.picked &= !self.st.draft.is_empty();
        self.st.draft_width = self.gfx.text_width(&self.st.draft, 13.5, 400);
        self.dirty[PANEL] = true;
    }

    /// Into the list, and say so.
    fn write(&mut self, name: &str, day: crate::todo::Day, time: Option<crate::todo::Time>) {
        if self.st.todo.put(name, day, time, (today(), hands())) {
            let when = crate::todo::day_name(day, today()) + &time.map_or(String::new(), |t| format!(", {}", time_text(t)));
            self.say(views::BELL, format!("On the list: {when}"), None, None, 3000);
            self.todo_changed();
        }
    }

    fn write_down(&mut self) {
        if self.st.todo.add(&self.st.draft, self.st.day, (today(), hands())) {
            self.st.draft.clear();
            self.drafted();
            self.todo_changed();
        }
    }

    fn typed(&mut self, c: char) {
        let me = self.input;
        let st = &mut self.st;
        let (text, most) = match st.panel {
            // The first space is the one that plays and pauses.
            Some(Panel::Home) if c == ' ' && st.draft.is_empty() => return,
            Some(Panel::Home) => (&mut st.draft, 200),
            Some(Panel::Chat) => (&mut st.chat.draft, 8000),
            Some(Panel::Weather) => (&mut st.town_draft, 80),
            Some(Panel::Start) => (&mut st.query, 1000),
            _ => return,
        };
        let did = crate::field::edit(text, &mut st.picked, c, most, || crate::term::copied(me));
        if let Some(t) = did.copy {
            copy(me, &t);
        }
        if did.changed {
            match self.st.panel {
                Some(Panel::Home) => self.drafted(),
                Some(Panel::Weather) => self.town_typed(),
                Some(Panel::Chat) => {
                    self.st.ear_note.clear();
                    self.st.armed = None;
                    self.chatted()
                }
                _ => self.find(),
            }
        }
    }

    fn key(&mut self, k: VIRTUAL_KEY) {
        let held = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) } < 0;
        if k == VK_ESCAPE {
            if self.st.panel == Some(Panel::Home) && !self.st.draft.is_empty() {
                self.st.draft.clear();
                return self.drafted();
            }
            if self.st.panel == Some(Panel::Weather) && !self.st.town_draft.is_empty() {
                self.st.town_draft.clear();
                return self.town_typed();
            }
            return self.close(true);
        }
        match self.st.panel {
            Some(Panel::Home) if k == VK_SPACE && self.st.draft.is_empty() => self.act(Act::Toggle),
            Some(Panel::Home) if k == VK_RETURN => self.write_down(),
            Some(Panel::Weather) if k == VK_RETURN => self.town_enter(),
            Some(Panel::Chat) if k == VK_RETURN && matches!(self.st.ear, crate::hear::Now::Listening(_)) => crate::hear::enough(),
            Some(Panel::Chat) if k == VK_RETURN && !self.st.chat.busy => self.chat_send(),
            Some(Panel::Chat) if k == VK_UP || k == VK_PRIOR => self.event(Ev::Wheel(1.0)),
            Some(Panel::Chat) if k == VK_DOWN || k == VK_NEXT => self.event(Ev::Wheel(-1.0)),
            Some(Panel::Downloads) => self.stack_key(k),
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
            Some(Found::Remind(name, day, time)) => {
                self.close(true);
                self.write(&name, day, time);
            }
            Some(Found::Page(_, uri)) => self.page(uri),
            Some(Found::Own(_, a)) => self.act(a),
            Some(Found::Ask(who)) => {
                let text = self.st.query.trim().to_string();
                // A question from the search is a new talk.
                self.st.chat.to(who);
                self.st.chat.draft = text;
                self.open(Panel::Chat);
                self.chat_send();
            }
            // With the keys that mean administrator for an app: where it lies.
            Some(Found::File(f)) if admin => self.show_file(f.path),
            Some(Found::File(f)) if f.folder => {
                self.open_folder(&f.path);
            }
            Some(Found::File(f)) => self.page(&f.path),
            Some(Found::Web) => {
                let url = format!("{}{}", self.st.cfg.search_url, query::encode(self.st.query.trim()));
                self.page(&url);
            }
            None => {}
        }
    }

    fn show_file(&mut self, path: String) {
        self.let_others_forward();
        let _ = self.apps.send(Job::Reveal(path));
        self.close(false);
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
        // Whoever clicks does not want the preview any more.
        unsafe {
            let _ = KillTimer(Some(self.input), HOVER);
        }
        self.show_windows(None);
        let Some(g) = self.st.groups.iter_mut().find(|g| g.key == key) else { return };
        g.hop.kick(-90.0);
        let wins = g.wins.clone();
        // While a panel is open the window in front is ours; the one below it still counts.
        let front = self.st.front;
        self.close(false);
        match wins.as_slice() {
            [] => self.launch(key, false),
            [one] if *one == front && unsafe { !IsIconic(hwnd(*one)).as_bool() } => self.minimise(*one),
            // Windows of the same app take turns: the one longest out of sight comes next.
            many if many.contains(&front) => self.bring(*many.last().unwrap()),
            many => self.bring(many[0]),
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
            Act::StopLinux if self.st.light => "Click again: Ubuntu and Docker end, Light Linux stays",
            Act::StopLinux => "Click again: everything in Linux ends",
            _ => "Click again to quit Glide",
        };
        self.say(views::BOLT, what.into(), None, Some(views::WARN), 3000);
        self.st.armed = Some(a);
        self.dirty = [true; 5];
        false
    }

    fn set(&mut self, o: Opt) {
        rules::change(&mut self.st.cfg, o);
        match o {
            Opt::Island => self.st.notices.clear(),
            Opt::Suggest => self.st.notices.iter_mut().for_each(|n| n.hint = None),
            Opt::Brain => crate::brain::turn(self.st.cfg.small_ai),
            // At once, so one hears that it works.
            Opt::Speak => crate::voice::turned(self.st.cfg.speak),
            Opt::Hear => {
                self.st.ear = if self.st.cfg.hear && !crate::hear::ready() { crate::hear::Now::Getting(0) } else { Default::default() };
                crate::hear::turn(self.st.cfg.hear);
            }
            Opt::Again if !self.st.cfg.terminal_again => crate::again::forget_all(),
            Opt::Login => {
                crate::set_login(!self.st.login);
                self.st.login = crate::login();
            }
            _ => {}
        }
        self.st.cfg.save();
        match rules::after(o) {
            After::Room => {
                self.strip = None;
                self.reserve();
                self.reserve_top();
                self.refresh_windows();
            }
            After::Widgets => self.set_board(),
            After::Live => self.live(),
            After::Folder => self.stack_to(vec![]),
            After::Theme => self.read_theme(),
            After::Glass => {
                self.read_theme();
                self.read_wall();
            }
            After::Corners => self.set_corners(),
            After::Lights => self.set_lights(),
            After::Nap => nap::set(self.replace && self.st.cfg.nap),
            After::Remember => crate::past::set(self.st.cfg.remember && !crate::demo::on()),
            // One made with other settings is of no use.
            After::Terminal => {
                crate::term::dismiss();
                self.ready = None;
                self.ready_from = Instant::now() + Duration::from_secs(4);
            }
            // Beside the taskbar the keys stay with Windows.
            After::Gestures => self.set_gestures(),
            After::Keys => keys::take(self.replace && self.st.cfg.take_keys),
            After::Draw => {}
        }
        self.dirty = [true; 5];
    }

    fn act(&mut self, a: Act) {
        self.dirty = [true; 5];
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
            Act::Isle => match views::isle(&self.st) {
                Some(Isle::Notice) => {
                    let key = self.st.notices[0].app.clone();
                    self.next_notice();
                    // Its only message is that a removed program came back.
                    if key == crate::apps::TASKS {
                        crate::tasks::call_apps();
                    } else if let Some(h) = self.st.groups.iter().find(|g| g.key == key).and_then(|g| g.wins.first().copied()) {
                        self.bring(h);
                    } else if self.st.entries.iter().any(|e| e.id == key) {
                        self.launch(key, false);
                    }
                }
                Some(Isle::Music | Isle::Open | Isle::Timer) => self.toggle(Panel::Home),
                _ => {}
            },
            Act::IsleAway => {
                crate::voice::hush();
                self.next_notice()
            }
            Act::IsleReply => self.act(Act::Isle),
            Act::Weather => {
                if self.st.panel != Some(Panel::Weather) {
                    self.open(Panel::Weather);
                    self.look_at_sky();
                }
            }
            Act::Town(i) => self.town(i),
            Act::Chat => {
                // The small one if it is there.
                if self.st.chat.all.is_empty() && !self.st.cfg.small_ai && crate::chat::claude().is_some() {
                    self.st.chat.who = Who::Claude;
                }
                self.open(Panel::Chat);
            }
            // What was said for one of them does not go to the other.
            Act::ChatTo(who) if who != self.st.chat.who => {
                self.no_mic();
                self.st.chat.to(who);
                self.chatted();
            }
            Act::ChatTo(_) => {}
            Act::Mic => self.mic(),
            Act::Talk => {
                self.act(Act::Chat);
                self.mic();
            }
            Act::ChatNew => {
                self.no_mic();
                self.st.chat.to(self.st.chat.who);
                self.chatted();
            }
            Act::ChatSend => self.chat_send(),
            Act::ChatCopy(i) => {
                if let Some(l) = self.st.chat.all.get(i) {
                    copy(self.input, &l.text);
                    self.say(views::BOLT, "Copied the answer".into(), None, None, 2000);
                }
            }
            Act::IsleRemind => {
                let hint = self.st.notices.first().and_then(|n| n.hint.clone());
                self.next_notice();
                if let Some((name, (day, time))) = hint.and_then(|h| Some((h.name, h.remind?))) {
                    self.write(&name, day, time);
                }
            }
            Act::Stack => {
                self.st.fresh = 0;
                if let Some(h) = self.hits[DOCK].iter().find(|h| h.1 == Act::Stack) {
                    self.menu_x = self.glass[DOCK].origin().0 + h.0.mid().0;
                }
                self.st.menu_from_bar = false;
                if self.st.panel != Some(Panel::Downloads) {
                    self.stack_to(vec![]);
                    if !self.calm {
                        self.st.stack_out.jump(0.0);
                        self.st.stack_out.to(1.0);
                    }
                }
                self.toggle(Panel::Downloads);
            }
            Act::StackBack => {
                let mut dirs = self.st.stack_dirs.clone();
                dirs.pop();
                self.stack_to(dirs);
            }
            Act::Downloads => {
                let open = self.st.stack_dirs.last().filter(|_| self.st.panel == Some(Panel::Downloads)).cloned();
                if let Some(d) = open.or_else(crate::stack::folder) {
                    self.open_folder(&d);
                }
            }
            Act::Download(i) => {
                if let Some(f) = self.st.stack.items.get(i).cloned() {
                    match f.folder {
                        true if self.fan() => self.open_folder(&f.path),
                        // Into it, without leaving.
                        true => self.stack_to(self.st.stack_dirs.iter().cloned().chain([f.path]).collect()),
                        false => self.page(&f.path),
                    }
                }
            }
            Act::Focus(h) => {
                self.show_windows(None);
                self.bring(h);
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
            Act::Play(nr) => drop(self.media.send(media::Cmd::ToggleOne(nr))),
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
            Act::Day(d) => {
                (self.st.day, self.st.todo_from) = (d, 0);
            }
            Act::Write => self.write_down(),
            Act::Done(id) => {
                self.st.todo.flip(id);
                self.todo_changed();
            }
            Act::Forget(id) => {
                self.st.todo.drop(id);
                self.st.todo_from = self.st.todo_from.min(views::todo_last(&self.st));
                self.todo_changed();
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
            Act::Keep => {
                self.close(true);
                std::thread::spawn(|| {
                    if !sys::hibernate() {
                        post(Msg::Notice(crate::notify::Notice { name: "Shut Down and Keep Apps".into(), title: "Windows did not do it".into(), body: vec!["Hibernate is off on this computer. The apps are still open.".into()], ..Default::default() }));
                    }
                });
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
            Act::Tasks => {
                self.close(true);
                crate::tasks::call();
            }
            Act::Remove => {
                self.close(true);
                crate::tasks::call_apps();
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
            Act::Calm => {
                self.read_calm(&crate::calm::Calm::open());
                self.toggle(Panel::Calm);
            }
            Act::Kind(_) | Act::CalmAll | Act::CalmBack => {
                let mut c = crate::calm::Calm::open();
                let ok = match a {
                    Act::Kind(i) => c.set(i, !c.read().get(i).copied().unwrap_or(true)),
                    Act::CalmAll => c.all_off(),
                    _ => c.back(),
                };
                if !ok {
                    self.say(views::BOLT, "Windows did not allow that".into(), None, Some(views::WARN), 3000);
                }
                self.read_calm(&c);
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
                    if self.st.cfg.terminal_shell != crate::term::LIGHT_LINUX {
                        self.ready = None;
                        self.ready_from = Instant::now() + Duration::from_secs(24 * 3600);
                        crate::term::dismiss();
                    }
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
        let ask = |t: &str, small| with_ask(search(t, &all, &cfg), t, small, true).into_iter().map(|f| match f { Found::Ask(Who::Small) => 's', Found::Ask(_) => 'c', Found::Web => 'w', _ => '.' }).collect::<String>().trim_start_matches('.').to_string();
        assert_eq!((ask("what is a kernel?", true), ask("old invoice", true)), ("swc".into(), "wsc".into()));
        // Claude is never what Enter does by itself.
        assert_eq!((ask("what is a kernel?", false), ask("firefox", true)), ("wc".into(), "w".into()));
        assert!(matches!(&search("remind me at 5:30 pm to call mum", &all, &cfg)[0], Found::Remind(n, _, Some((17, 30))) if n == "call mum"));
        assert!(matches!(search("timer 5", &all, &cfg)[0], Found::Timer(300)));
        let sec = [e("Settings"), e("Windows Security")];
        assert_eq!(search("set", &sec, &cfg).iter().filter(|f| matches!(f, Found::App(_))).count(), 1);
        assert!(matches!(search("zzzz", &all, &cfg)[..], [Found::Web]));
        let files = |n: usize| vec![crate::index::File { path: r"C:\a.txt".into(), folder: false }; n];
        assert!(matches!(with_files(search("zzzz", &all, &cfg), files(1))[..], [Found::File(_), Found::Web]));
        let full = with_files((0..8).map(Found::App).chain([Found::Web]).collect(), files(8));
        assert_eq!((full.len(), full.iter().filter(|f| matches!(f, Found::File(_))).count()), (views::ROWS, 5));
        assert!(matches!(search("note", &all, &cfg)[0], Found::App(3)));
        cfg.uses.insert("Notepad".into(), 9);
        assert!(matches!(search("note", &all, &cfg)[0], Found::App(1)));
        assert!(matches!(search("", &all, &cfg)[0], Found::App(1)));
        assert!(matches!(search("ads", &all, &cfg)[0], Found::Own("Clean Up Windows", _)));
        assert!(matches!(search("slow", &all, &cfg)[0], Found::Own("Memory and Startup", _)));
        assert!(search("d", &all, &cfg).iter().any(|f| matches!(f, Found::Page("Display", _))));
    }
}
