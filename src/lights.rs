//! The three round buttons at the left of every window, in the place of those of Windows.
//!
//! Nothing is put into other programs. Two small windows lie on each title bar and go where it
//! goes: the left one has the buttons, the right one covers the old ones in the colour of the
//! bar. They live on a thread of their own, because a program may take its time to answer.
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlideLights");
const COLORS: [u32; 3] = [0xff5f57, 0xfebc2e, 0x28c840];
/// Look at everything again: soon after something happened, and now and then.
const SOON: usize = 1;
const SLOW: usize = 2;
const AGAIN: u32 = WM_APP + 1;

static ON: AtomicBool = AtomicBool::new(false);
static HOST: AtomicIsize = AtomicIsize::new(0);
static LEAVE: Mutex<Option<HashSet<isize>>> = Mutex::new(None);

/// What the left of a title bar looks like.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Windows draws icon and title: there is room, the title moves over.
    Plain,
    /// The same, but after the arrow that goes back.
    After,
    /// The program draws something of its own; only its icon is covered.
    Own,
    /// The same, but it leaves as much room as on a Mac.
    Room,
    /// A tab begins right there. The buttons take the place of its icon, its name stays.
    Tab,
}

impl Kind {
    /// Glide writes the title again, beside the buttons.
    fn titled(self) -> bool {
        matches!(self, Kind::Plain | Kind::After)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Geo {
    kind: Kind,
    /// Of the old buttons, in pixels from the top right corner of the window.
    wide: i32,
    high: i32,
    /// Where the middle of the new ones is, from the top, and how much is covered there.
    mid: i32,
    tall: i32,
}

/// Middle and radius of each button, from the left edge of what covers the bar.
fn dots(kind: Kind) -> ([f32; 3], f32) {
    match kind {
        Kind::Own => ([4.5, 17.5, 30.5], 4.5),
        Kind::Tab => ([5.0, 16.0, 27.0], 4.5),
        _ => ([12.0, 32.0, 52.0], 6.0),
    }
}
/// Where the cover starts, from the left edge of the window.
fn start(kind: Kind) -> f32 {
    match kind {
        Kind::Plain => 6.0,
        Kind::After => 44.0,
        Kind::Own => 4.0,
        Kind::Room => 2.0,
        Kind::Tab => 10.0,
    }
}
fn button(kind: Kind, x: f32) -> Option<usize> {
    let (at, _) = dots(kind);
    let half = (at[1] - at[0]) / 2.0;
    at.iter().position(|m| (x - m).abs() <= half)
}

/// From what a window answers along its title bar, right to left: how wide its buttons are.
fn width_of(step: i32, answers: &[u32]) -> Option<i32> {
    let ours = |a: &u32| [HTCLOSE, HTMAXBUTTON, HTMINBUTTON].contains(a);
    // A border may come first.
    let first = answers.iter().position(ours).filter(|i| *i as i32 * step <= 12)?;
    // There may be a little air between two of them, but the bar goes on after the last.
    let air = (8 / step) as usize;
    let last = (first..answers.len()).take_while(|i| (i.saturating_sub(air)..=*i).any(|j| ours(&answers[j]))).filter(|i| ours(&answers[*i])).last()?;
    let ends = answers.len() > last + 1 + air;
    (ends && answers[first..=last].contains(&HTCLOSE)).then_some((last + 1) as i32 * step)
}

struct Item {
    target: HWND,
    left: HWND,
    right: HWND,
    geo: Option<Geo>,
    tries: u8,
    zoomed: bool,
    /// Not before: windows fly in, and grow.
    from: Instant,
    shown: bool,
    colors: Option<(u32, u32)>,
    hover: Option<usize>,
    near: bool,
    pressed: Option<usize>,
    painted: Option<Painted>,
}

#[derive(Clone, PartialEq)]
struct Painted {
    geo: Geo,
    colors: (u32, u32),
    title: String,
    front: bool,
    near: bool,
    hover: Option<usize>,
    can: [bool; 3],
    round: bool,
    scale: f32,
}

struct Lights {
    items: Vec<Item>,
    front: HWND,
    /// Hears the front program move its windows.
    hook: Option<(u32, HWINEVENTHOOK)>,
    more: u8,
    grab: Option<Grab>,
}

/// A window that is dragged by what covers its title bar.
#[derive(Clone, Copy)]
struct Grab {
    target: HWND,
    from: POINT,
    /// Where the window was then.
    at: POINT,
    moving: bool,
}

thread_local!(static ALL: RefCell<Lights> = RefCell::new(Lights { items: vec![], front: HWND::default(), hook: None, more: 0, grab: None }));

pub fn show(on: bool) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    ON.store(on, Relaxed);
    if on && !STARTED.swap(true, Relaxed) {
        std::thread::spawn(|| unsafe { run() });
    }
    look();
}

/// These windows keep the buttons they have.
pub fn leave(which: HashSet<isize>) {
    if let Ok(mut l) = LEAVE.lock() {
        if l.as_ref() == Some(&which) {
            return;
        }
        *l = Some(which);
    }
    look();
}

fn look() {
    let h = HOST.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), AGAIN, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn run() -> Option<()> {
    let module: HINSTANCE = GetModuleHandleW(None).ok()?.into();
    let class = WNDCLASSW { lpfnWndProc: Some(procedure), style: CS_DBLCLKS, hInstance: module, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW).ok()?, ..Default::default() };
    RegisterClassW(&class);
    let host = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("Glide host"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None).ok()?;
    HOST.store(host.0 as isize, Relaxed);
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
        SetWinEventHook(a, b, None, Some(heard), 0, 0, flags);
    }
    SetTimer(Some(host), SLOW, 2000, None);
    soon(10);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    Some(())
}

fn soon(ms: u32) {
    unsafe {
        SetTimer(Some(HWND(HOST.load(Relaxed) as _)), SOON, ms, None);
    }
}

/// Everything happens one after the other. A call that comes while another one waits for a
/// program is dropped; there is always a later look.
fn with(f: impl FnOnce(&mut Lights)) {
    ALL.with(|a| match a.try_borrow_mut() {
        Ok(mut l) => f(&mut l),
        Err(_) => soon(30),
    })
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() || !ON.load(Relaxed) {
        return;
    }
    match event {
        EVENT_OBJECT_LOCATIONCHANGE => with(|l| l.moved(h)),
        EVENT_OBJECT_NAMECHANGE => with(|l| {
            if l.items.iter().any(|i| i.target == h) {
                soon(30);
            }
        }),
        EVENT_SYSTEM_FOREGROUND => with(|l| {
            // The bars change their colour, some slowly.
            l.more = 2;
            l.sync();
            soon(70);
        }),
        EVENT_SYSTEM_MINIMIZESTART | EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY | EVENT_OBJECT_CLOAKED => with(|l| {
            if let Some(i) = l.items.iter_mut().find(|i| i.target == h) {
                i.hide();
                soon(30);
            }
        }),
        EVENT_SYSTEM_MINIMIZEEND => with(|l| {
            if let Some(i) = l.items.iter_mut().find(|i| i.target == h) {
                i.from = Instant::now() + Duration::from_millis(200);
            }
            soon(210);
        }),
        // Small things appear all the time.
        _ if GetAncestor(h, GA_ROOT) == h => soon(60),
        _ => {}
    }
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let x = l.0 as i16 as i32;
    match m {
        AGAIN => with(Lights::sync),
        WM_TIMER => {
            if w.0 == SOON {
                let _ = KillTimer(Some(h), SOON);
            }
            with(|l| {
                l.sync();
                if w.0 == SOON && l.more > 0 {
                    l.more -= 1;
                    soon(250);
                }
            });
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE if GetCapture() == h => with(Lights::drag),
        WM_MOUSEMOVE => with(|a| {
            if let Some(i) = a.items.iter_mut().find(|i| i.left == h) {
                if !i.near {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                }
                let at = i.under(x);
                i.point(at, a.front);
            }
        }),
        WM_MOUSELEAVE => with(|a| {
            if let Some(i) = a.items.iter_mut().find(|i| i.left == h) {
                i.pressed = None;
                i.point(None, a.front);
            }
        }),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let mut grab = None;
            with(|a| {
                if let Some(i) = a.items.iter_mut().find(|i| i.left == h || i.right == h) {
                    i.pressed = if i.left == h { i.under(x) } else { None };
                    if i.pressed.is_none() {
                        grab = Some(i.target);
                    }
                }
            });
            // What is no button is title bar.
            if let Some(t) = grab {
                let _ = SetForegroundWindow(t);
                if m == WM_LBUTTONDBLCLK {
                    let _ = PostMessageW(Some(t), WM_NCLBUTTONDBLCLK, WPARAM(HTCAPTION as usize), LPARAM(0));
                } else {
                    let (mut from, mut r) = (POINT::default(), RECT::default());
                    let _ = GetCursorPos(&mut from);
                    let _ = GetWindowRect(t, &mut r);
                    SetCapture(h);
                    with(|a| a.grab = Some(Grab { target: t, from, at: POINT { x: r.left, y: r.top }, moving: false }));
                }
            }
        }
        WM_CAPTURECHANGED => with(|a| a.grab = None),
        WM_LBUTTONUP if GetCapture() == h => {
            let mut held = None;
            with(|a| held = a.grab.take());
            let _ = ReleaseCapture();
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            // Dropped at the top: as large as the screen.
            if let Some(g) = held.filter(|g| g.moving && p.y <= monitor(g.target).top + 1 && style(g.target).contains(WS_MAXIMIZEBOX)) {
                let _ = PostMessageW(Some(g.target), WM_SYSCOMMAND, WPARAM(SC_MAXIMIZE as usize), LPARAM(0));
            }
        }
        WM_LBUTTONUP => with(|a| {
            if let Some(i) = a.items.iter_mut().find(|i| i.left == h) {
                if let Some(b) = i.pressed.take().filter(|b| i.under(x) == Some(*b) && i.can()[*b]) {
                    let what = match b {
                        0 => SC_CLOSE,
                        1 => SC_MINIMIZE,
                        _ if IsZoomed(i.target).as_bool() => SC_RESTORE,
                        _ => SC_MAXIMIZE,
                    };
                    if what != SC_MINIMIZE || !crate::genie::ask(i.target) {
                        let _ = PostMessageW(Some(i.target), WM_SYSCOMMAND, WPARAM(what as usize), LPARAM(0));
                    }
                }
            }
        }),
        WM_CLOSE => {}
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

/// `None` if the window does not answer in time, or must not be asked.
fn ask(h: HWND, m: u32, l: LPARAM) -> Option<u32> {
    let mut out = 0usize;
    let ok = unsafe { SendMessageTimeoutW(h, m, WPARAM(0), l, SMTO_ABORTIFHUNG, 60, Some(&mut out)) };
    (ok.0 != 0).then_some(out as u32)
}

fn frame(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32);
    }
    r
}

fn monitor(h: HWND) -> RECT {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
    }
    m.rcMonitor
}

fn scale(h: HWND) -> f32 {
    unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0
}

fn style(h: HWND) -> WINDOW_STYLE {
    WINDOW_STYLE(unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32)
}

/// Finds the buttons of a window by asking it what is where.
/// `icon`: Windows says there is an icon. `room`: from the left edge to the old buttons.
/// `free`: is this place, from the left edge, nothing but title bar?
fn kind_of(class: &str, icon: bool, room: f32, free: impl Fn(f32) -> bool) -> Kind {
    if !icon && class == "CASCADIA_HOSTING_WINDOW_CLASS" {
        // The terminal of Windows says that all of it is bar, also where its first tab is.
        Kind::Tab
    } else if icon && [40.0, 60.0, 90.0].into_iter().filter(|x| *x < room).all(&free) {
        Kind::Plain
    } else if !icon && [16.0, 30.0, 45.0, 60.0, 74.0].into_iter().all(free) {
        Kind::Room
    } else {
        Kind::Own
    }
}
/// The tabs of that terminal are at the top edge when it fills the screen.
fn tab_middle(zoomed: bool) -> f32 {
    if zoomed {
        16.0
    } else {
        25.0
    }
}

fn measure(h: HWND) -> Option<Geo> {
    // Also tells whether it runs as administrator: that one could not be told to close.
    ask(h, WM_NULL, LPARAM(0))?;
    let (f, s) = (frame(h), scale(h));
    let px = |v: f32| (v * s).round() as i32;
    let at = |x: i32, y: i32| ask(h, WM_NCHITTEST, LPARAM((((y as u32) << 16) | (x as u32 & 0xffff)) as i32 as isize));
    let y = f.top + px(16.0);
    let mut row = vec![];
    for i in 0..px(240.0) / 2 {
        let a = at(f.right - 1 - i * 2, y)?;
        row.push(a);
        // No button for a while: that was the last.
        if row.len() > px(12.0) as usize && !row[row.len() - 8..].iter().any(|a| [HTCLOSE, HTMAXBUTTON, HTMINBUTTON].contains(a)) {
            break;
        }
    }
    // What Windows itself draws is wider than what it answers.
    let drawn = {
        let (mut b, mut r) = (RECT::default(), RECT::default());
        unsafe {
            let _ = DwmGetWindowAttribute(h, DWMWA_CAPTION_BUTTON_BOUNDS, &mut b as *mut _ as _, size_of::<RECT>() as u32);
            let _ = GetWindowRect(h, &mut r);
        }
        let wide = f.right - (r.left + b.left);
        (b.right - b.left >= px(30.0) && (px(30.0)..px(240.0)).contains(&wide)).then_some(wide)
    };
    let (wide, high) = match width_of(2, &row) {
        Some(w) => {
            let mut high = px(16.0);
            while high < px(60.0) && at(f.right - px(20.0), f.top + high)? == HTCLOSE {
                high += 1;
            }
            (w.max(drawn.unwrap_or(0)), high)
        }
        // Explorer and others leave their buttons to Windows and do not answer for them.
        None => (drawn?, px(32.0)),
    };
    let mut name = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut name) }.max(0) as usize;
    let (mut mid, mut tall) = (high / 2, high);
    let class = String::from_utf16_lossy(&name[..n]);
    let kind = if class == "ApplicationFrameWindow" {
        // With an arrow to go back the bar is higher, and the arrow lower than an icon would be.
        if low_ink(h, f, px(1.0))? {
            (mid, tall) = (px(24.0), px(46.0));
            Kind::After
        } else {
            Kind::Plain
        }
    } else {
        let icon = at(f.left + px(16.0), y)? == HTSYSMENU;
        let free = |x: f32| at(f.left + px(x), y).is_some_and(|a| a == HTCAPTION);
        let kind = kind_of(&class, icon, (f.right - f.left - wide) as f32 / s, free);
        if kind == Kind::Tab {
            mid = px(tab_middle(unsafe { IsZoomed(h) }.as_bool()));
            tall = mid + px(10.0);
        }
        kind
    };
    Some(Geo { kind, wide, high, mid, tall })
}

/// Is what is drawn at the left of the bar mostly in the lower half? Asks the window, because
/// something may lie on it.
fn low_ink(h: HWND, f: RECT, one: i32) -> Option<bool> {
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    let mut r = RECT::default();
    let (x, y) = unsafe {
        GetWindowRect(h, &mut r).ok()?;
        (f.left - r.left + 10 * one, f.top - r.top + 4 * one)
    };
    let mut p = Picture::new(x + 28 * one, y + 40 * one)?;
    unsafe {
        // All of it, also what the graphics card draws.
        PrintWindow(h, p.dc, PRINT_WINDOW_FLAGS(2)).ok().ok()?;
        let _ = GdiFlush();
    }
    let (mut rows, mut count, mut bg) = (0, 0, None);
    p.each(|a, b, c| {
        if a >= x && b >= y {
            let bg = *bg.get_or_insert(c);
            if (brightness(c) - brightness(bg)).abs() > 0.08 {
                (rows, count) = (rows + (b - y) as i64, count + 1);
            }
        }
        c
    });
    Some(count > 0 && rows / count > 16 * one as i64)
}

fn title(h: HWND) -> String {
    let mut t = [0u16; 200];
    let n = unsafe { InternalGetWindowText(h, &mut t) }.max(0) as usize;
    String::from_utf16_lossy(&t[..n])
}

/// What the screen shows there, if it shows this window.
fn color(h: HWND, x: i32, y: i32) -> Option<u32> {
    unsafe {
        if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != h {
            return None;
        }
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        (c != CLR_INVALID).then_some((c & 0xff) << 16 | (c & 0xff00) | (c >> 16 & 0xff))
    }
}

impl Lights {
    /// Compare what there is with what there should be.
    fn sync(&mut self) {
        let on = ON.load(Relaxed);
        unsafe {
            self.front = GetForegroundWindow();
            if !self.front.is_invalid() {
                self.front = GetAncestor(self.front, GA_ROOTOWNER);
            }
        }
        self.follow(on);
        let mut open = if on { crate::apps::windows() } else { vec![] };
        let left = LEAVE.lock().ok().and_then(|l| l.clone()).unwrap_or_default();
        open.retain(|h| {
            let mut id = 0;
            unsafe { GetWindowThreadProcessId(*h, Some(&mut id)) };
            let mut name = [0u16; 16];
            let n = unsafe { GetClassNameW(*h, &mut name) }.max(0) as usize;
            id != std::process::id() && !String::from_utf16_lossy(&name[..n]).starts_with("Glide") && !left.contains(&(h.0 as isize)) && style(*h).contains(WS_CAPTION)
        });
        self.items.retain(|i| open.contains(&i.target));
        for h in open {
            if !self.items.iter().any(|i| i.target == h) {
                self.items.extend(Item::new(h));
            }
        }
        let now = Instant::now();
        let mut next = None;
        for i in &mut self.items {
            if i.from > now {
                next = Some(next.unwrap_or(i.from).min(i.from));
                continue;
            }
            i.update(self.front);
        }
        if let Some(t) = next {
            soon((t - now).as_millis() as u32 + 5);
        }
    }

    fn follow(&mut self, on: bool) {
        let mut id = 0;
        unsafe {
            GetWindowThreadProcessId(self.front, Some(&mut id));
            if on && self.hook.as_ref().is_some_and(|h| h.0 == id) {
                return;
            }
            if let Some((_, h)) = self.hook.take() {
                let _ = UnhookWinEvent(h);
            }
            if on && id != 0 && id != std::process::id() {
                let h = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, None, Some(heard), id, 0, WINEVENT_OUTOFCONTEXT);
                self.hook = Some((id, h));
            }
        }
    }

    fn drag(&mut self) {
        let Some(g) = &mut self.grab else { return };
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
            if !g.moving {
                if (p.x - g.from.x).abs().max((p.y - g.from.y).abs()) < 5 {
                    return;
                }
                g.moving = true;
                if IsZoomed(g.target).as_bool() {
                    // It gets its old size back, below the pointer.
                    let mut w = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                    let _ = GetWindowPlacement(g.target, &mut w);
                    let (n, f) = (w.rcNormalPosition, frame(g.target));
                    let part = (g.from.x - f.left) as f32 / (f.right - f.left).max(1) as f32;
                    g.at = POINT { x: g.from.x - ((n.right - n.left) as f32 * part) as i32, y: f.top };
                    let _ = ShowWindowAsync(g.target, SW_RESTORE);
                }
            }
            let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
            let _ = SetWindowPos(g.target, None, g.at.x + p.x - g.from.x, g.at.y + p.y - g.from.y, 0, 0, flags);
        }
    }

    fn moved(&mut self, h: HWND) {
        let Some(i) = self.items.iter_mut().find(|i| i.target == h) else { return };
        let zoomed = unsafe { IsZoomed(h) }.as_bool();
        if zoomed != i.zoomed {
            // It grows or shrinks now, and its bar has another height afterwards.
            // While it is dragged by its cover that one has to stay, it has the mouse.
            if self.grab.is_none() {
                i.hide();
            }
            (i.zoomed, i.geo, i.tries) = (zoomed, None, 0);
            i.from = Instant::now() + Duration::from_millis(220);
            soon(225);
        } else if i.shown {
            i.place();
        }
    }
}

impl Item {
    fn new(target: HWND) -> Option<Item> {
        let make = || unsafe {
            let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            CreateWindowExW(ex, CLASS, w!("Glide buttons"), WS_POPUP, 0, 0, 1, 1, None, None, Some(GetModuleHandleW(None).ok()?.into()), None).ok()
        };
        let left = make()?;
        let Some(right) = make() else {
            unsafe {
                let _ = DestroyWindow(left);
            }
            return None;
        };
        let zoomed = unsafe { IsZoomed(target) }.as_bool();
        Some(Item { target, left, right, geo: None, tries: 0, zoomed, from: Instant::now() + Duration::from_millis(180), shown: false, colors: None, hover: None, near: false, pressed: None, painted: None })
    }

    fn hide(&mut self) {
        if self.shown {
            self.shown = false;
            (self.near, self.hover, self.pressed) = (false, None, None);
            for h in [self.left, self.right] {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }

    fn can(&self) -> [bool; 3] {
        let s = style(self.target);
        [true, s.contains(WS_MINIMIZEBOX), s.contains(WS_MAXIMIZEBOX)]
    }

    fn under(&self, x: i32) -> Option<usize> {
        button(self.geo?.kind, x as f32 / scale(self.target))
    }

    fn point(&mut self, at: Option<usize>, front: HWND) {
        let near = at.is_some();
        if (self.near, self.hover) != (near, at) {
            (self.near, self.hover) = (near, at);
            self.paint(front);
        }
    }

    /// Something that has all of the screen has no title bar.
    fn full(&self) -> bool {
        let f = frame(self.target);
        unsafe {
            let r = monitor(self.target);
            !IsZoomed(self.target).as_bool() && f.left <= r.left && f.top <= r.top && f.right >= r.right && f.bottom >= r.bottom
        }
    }

    fn update(&mut self, front: HWND) {
        unsafe {
            if IsIconic(self.target).as_bool() || IsHungAppWindow(self.target).as_bool() || self.full() {
                return self.hide();
            }
            let zoomed = IsZoomed(self.target).as_bool();
            if zoomed != self.zoomed {
                (self.zoomed, self.geo, self.tries) = (zoomed, None, 0);
            }
            if self.geo.is_none() && self.tries < 6 {
                // A program that is only just starting does not know its buttons yet. One behind
                // others is asked again when it comes to the front.
                self.tries += (front == self.target) as u8;
                self.geo = measure(self.target);
            }
            let Some(g) = self.geo else { return self.hide() };
            let (f, s) = (frame(self.target), scale(self.target));
            let px = |v: f32| (v * s).round() as i32;
            // Beside what is covered, and above any letters.
            let l = match g.kind {
                Kind::Own | Kind::Tab => (f.left + px(43.0), f.top + g.mid - px(8.0)),
                Kind::After => (f.left + px(start(g.kind) - 2.0), f.top + px(5.0)),
                Kind::Room => (f.left + px(76.0), f.top + g.mid - px(8.0)),
                Kind::Plain => (f.right - g.wide - px(4.0), f.top + px(6.0)),
            };
            let new = (color(self.target, l.0, l.1), color(self.target, f.right - g.wide - px(4.0), f.top + px(6.0)));
            self.colors = match (new, self.colors) {
                ((Some(a), Some(b)), _) => Some((a, b)),
                ((a, b), Some(old)) => Some((a.unwrap_or(old.0), b.unwrap_or(old.1))),
                // Covered by another window, so nobody misses them.
                _ => return self.hide(),
            };
            self.paint(front);
            self.place();
            if !self.shown {
                self.shown = true;
                for h in [self.left, self.right] {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
            }
            self.stack();
        }
    }

    fn place(&self) {
        let Some(g) = self.geo else { return };
        let (f, s) = (frame(self.target), scale(self.target));
        let x = f.left + (start(g.kind) * s).round() as i32;
        let flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING;
        unsafe {
            let _ = SetWindowPos(self.left, None, x, f.top, 0, 0, flags);
            let _ = SetWindowPos(self.right, None, f.right - g.wide, f.top, 0, 0, flags);
        }
    }

    /// Directly above the window they belong to, below everything that is above it.
    fn stack(&self) {
        unsafe {
            let (mut h, mut seen) = (self.target, 0);
            let mut above = HWND_TOP;
            while let Ok(up) = GetWindow(h, GW_HWNDPREV) {
                h = up;
                if h == self.left || h == self.right {
                    seen += 1;
                    if seen == 2 {
                        return;
                    }
                } else if IsWindowVisible(h).as_bool() {
                    let top = |h: HWND| WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST);
                    if top(h) == top(self.target) {
                        above = h;
                    } else if top(self.target) {
                        above = HWND_TOPMOST;
                    }
                    break;
                }
            }
            let flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE | SWP_NOOWNERZORDER;
            if above == HWND_TOP {
                // Asked for the top, Windows would put it below the window in front, which is not
                // ours. Coming down from the topmost it stops above that one.
                let _ = SetWindowPos(self.left, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                above = HWND_NOTOPMOST;
            }
            let _ = SetWindowPos(self.left, Some(above), 0, 0, 0, 0, flags);
            let _ = SetWindowPos(self.right, Some(self.left), 0, 0, 0, 0, flags);
        }
    }

    fn paint(&mut self, front: HWND) {
        let (Some(geo), Some(colors)) = (self.geo, self.colors) else { return };
        let s = scale(self.target);
        let title = if geo.kind.titled() { title(self.target) } else { String::new() };
        let new = Painted { geo, colors, title, front: front == self.target, near: self.near, hover: self.hover, can: self.can(), round: !self.zoomed, scale: s };
        if self.painted.as_ref() == Some(&new) {
            return;
        }
        let px = |v: f32| (v * s).round() as i32;
        let f = frame(self.target);
        // Left.
        let (at, r) = dots(geo.kind);
        let bg = colors.0;
        let light = brightness(bg) > 0.5;
        let room = f.right - f.left - geo.wide - px(start(geo.kind) + 4.0);
        let mut p = Picture::new(1, 1);
        let words = if geo.kind.titled() { p.as_mut().map_or(0, |p| p.width(&new.title, s)) } else { 0 };
        let wide = match geo.kind {
            Kind::Own => px(38.0),
            Kind::Room => px(70.0),
            Kind::Tab => px(33.0),
            _ => (px(72.0) + words + px(6.0)).min(room).max(px(66.0)),
        };
        p = Picture::new(wide, geo.tall);
        if let Some(p) = &mut p {
            let mid = geo.mid as f32;
            let half = if geo.kind.titled() { mid - 2.0 * s } else { 9.0 * s };
            let ink = if light { 0x000000 } else { 0xffffff };
            if words > 0 {
                p.text(&new.title, px(72.0), wide - px(2.0), geo.mid, bg, mix(bg, ink, if new.front { 0.9 } else { 0.45 }), s);
            }
            p.each(|x, y, c| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                if (y - mid).abs() > half {
                    return 0;
                }
                let mut c = if c >> 24 != 0 || words > 0 && x > 70.0 * s { c } else { bg };
                for i in 0..3 {
                    let (dx, dy) = ((x - at[i] * s) / s, (y - mid) / s);
                    let d = (dx * dx + dy * dy).sqrt();
                    let part = ((r - d) * s + 0.5).clamp(0.0, 1.0);
                    if part == 0.0 {
                        continue;
                    }
                    let mut dot = if new.can[i] && (new.front || new.near) { COLORS[i] } else { mix(bg, ink, 0.22) };
                    if new.hover == Some(i) && new.can[i] {
                        dot = mix(dot, 0xffffff, 0.12);
                    }
                    if new.near && new.can[i] {
                        dot = mix(dot, 0, 0.62 * sign(i, dx, dy, s));
                    }
                    c = mix(c, dot, part);
                }
                0xff000000 | c & 0xffffff
            });
            p.show(self.left);
        }
        // Right: nothing but the bar.
        if let Some(mut p) = Picture::new(geo.wide, geo.high) {
            let round = if new.round { 8.0 * s } else { 0.0 };
            let edge = if new.round { 1.0 } else { 0.0 };
            let w = geo.wide as f32 - edge;
            p.each(|x, y, _| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5 - edge);
                let (dx, dy) = ((x - (w - round)).max(0.0), (round - y).max(0.0));
                let a = if y < 0.0 || x > w { 0.0 } else if dx > 0.0 && dy > 0.0 { (round - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0) } else { 1.0 };
                let k = |sh: u32| (((colors.1 >> sh) & 0xff) as f32 * a).round() as u32;
                ((a * 255.0) as u32) << 24 | k(16) << 16 | k(8) << 8 | k(0)
            });
            p.show(self.right);
        }
        self.painted = Some(new);
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        for h in [self.left, self.right] {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}

fn brightness(c: u32) -> f32 {
    let k = |sh: u32| (c >> sh & 0xff) as f32 / 255.0;
    0.3 * k(16) + 0.59 * k(8) + 0.11 * k(0)
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let k = |sh: u32| {
        let (a, b) = ((a >> sh & 0xff) as f32, (b >> sh & 0xff) as f32);
        ((a + (b - a) * t).round() as u32) << sh
    };
    k(16) | k(8) | k(0)
}

/// How much of the point belongs to the cross, the line or the plus on a button.
fn sign(i: usize, x: f32, y: f32, s: f32) -> f32 {
    let bar = |along: f32, off: f32| (((0.6 - off.abs()) * s + 0.5).clamp(0.0, 1.0)) * (((3.0 - along.abs()) * s + 0.5).clamp(0.0, 1.0));
    let (u, v) = ((x + y) * std::f32::consts::FRAC_1_SQRT_2, (x - y) * std::f32::consts::FRAC_1_SQRT_2);
    match i {
        0 => bar(u, v).max(bar(v, u)),
        1 => bar(x, y),
        _ => bar(x, y).max(bar(y, x)),
    }
}

/// A small picture in memory, 0xAARRGGBB.
pub struct Picture {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pub px: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Picture {
    pub fn new(w: i32, h: i32) -> Option<Picture> {
        unsafe {
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let dc = CreateCompatibleDC(None);
            let mut px = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut px, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bitmap.into());
            Some(Picture { dc, bitmap, old, px: px as _, w, h })
        }
    }
    fn font<T>(&self, s: f32, f: impl FnOnce() -> T) -> T {
        unsafe {
            let font = CreateFontW(-(12.0 * s).round() as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
            let old = SelectObject(self.dc, font.into());
            let out = f();
            SelectObject(self.dc, old);
            let _ = DeleteObject(font.into());
            out
        }
    }
    fn width(&self, t: &str, s: f32) -> i32 {
        let t: Vec<u16> = t.encode_utf16().collect();
        self.font(s, || {
            let mut size = SIZE::default();
            unsafe {
                let _ = GetTextExtentPoint32W(self.dc, &t, &mut size);
            }
            size.cx
        })
    }
    fn text(&mut self, t: &str, x: i32, right: i32, mid: i32, bg: u32, ink: u32, s: f32) {
        let mut t: Vec<u16> = t.encode_utf16().collect();
        let swap = |c: u32| COLORREF((c & 0xff) << 16 | c & 0xff00 | c >> 16 & 0xff);
        self.each(|_, _, _| bg);
        self.font(s, || unsafe {
            SetTextColor(self.dc, swap(ink));
            SetBkMode(self.dc, TRANSPARENT);
            let mut r = RECT { left: x, top: 0, right, bottom: 2 * mid };
            DrawTextW(self.dc, &mut t, &mut r, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
            let _ = GdiFlush();
        });
    }
    fn each(&mut self, mut f: impl FnMut(i32, i32, u32) -> u32) {
        // The section has exactly this many and lives as long as `self`.
        let all = unsafe { std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize) };
        for (i, p) in all.iter_mut().enumerate() {
            *p = f(i as i32 % self.w, i as i32 / self.w, *p);
        }
    }
    fn show(&self, h: HWND) {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        unsafe {
            let _ = UpdateLayeredWindow(h, None, None, Some(&SIZE { cx: self.w, cy: self.h }), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buttons_are_found_from_the_answers() {
        // A border, close, maximise, a little air, minimise, then the bar.
        let row = [HTRIGHT, HTCLOSE, HTCLOSE, HTMAXBUTTON, HTMAXBUTTON, HTCAPTION, HTMINBUTTON, HTCAPTION, HTCAPTION, HTCAPTION, HTCAPTION, HTCAPTION];
        assert_eq!(width_of(2, &row), Some(14));
        // Never the end of them, none at all, or none that closes.
        assert_eq!(width_of(2, &[HTCLOSE; 5]), None);
        assert_eq!(width_of(2, &[HTCLIENT; 9]), None);
        assert_eq!(width_of(2, &[HTMINBUTTON, HTCAPTION, HTCAPTION, HTCAPTION, HTCAPTION, HTCAPTION, HTCAPTION]), None);
        // Something far from the edge is not them.
        assert_eq!(width_of(8, &[HTCAPTION, HTCAPTION, HTCAPTION, HTCLOSE, HTCAPTION]), None);
    }
    #[test]
    fn each_button_has_its_place() {
        for k in [Kind::Plain, Kind::Own, Kind::After, Kind::Room, Kind::Tab] {
            for (i, x) in dots(k).0.into_iter().enumerate() {
                assert_eq!(button(k, x), Some(i));
            }
            assert_eq!(button(k, 100.0), None);
        }
    }
    /// 2026-12: the coloured buttons lay on the first tab of the terminal of Windows.
    #[test]
    fn what_kind_of_title_bar() {
        let (terminal, other) = ("CASCADIA_HOSTING_WINDOW_CLASS", "Chrome_WidgetWin_1");
        let (all, none) = (|_: f32| true, |_: f32| false);
        assert_eq!(kind_of(terminal, false, 900.0, all), Kind::Tab);
        // Set to show no tabs it has the title bar of Windows.
        assert_eq!(kind_of(terminal, true, 900.0, all), Kind::Plain);
        assert_eq!(kind_of(other, false, 900.0, all), Kind::Room);
        assert_eq!(kind_of(other, true, 900.0, all), Kind::Plain);
        assert_eq!(kind_of(other, false, 900.0, none), Kind::Own);
        assert_eq!(kind_of(other, true, 900.0, none), Kind::Own);
        // Something of its own where the buttons would go, or right behind the icon.
        assert_eq!(kind_of(other, false, 900.0, |x| x != 60.0), Kind::Own);
        assert_eq!(kind_of(other, true, 900.0, |x| x != 40.0), Kind::Own);
        // A narrow window: what lies under its old buttons does not count.
        assert_eq!(kind_of(other, true, 50.0, |x| x < 50.0), Kind::Plain);
    }
    #[test]
    fn a_tab_keeps_its_name() {
        // The name begins about 44 from the edge. Nothing is written over it.
        let (at, r) = dots(Kind::Tab);
        assert!(start(Kind::Tab) + at[2] + r <= 43.0);
        assert!(!Kind::Tab.titled() && !Kind::Own.titled() && !Kind::Room.titled());
        assert!(Kind::Plain.titled() && Kind::After.titled());
        // Not cut off at the top.
        assert!(tab_middle(true) - r > 0.0 && tab_middle(true) < tab_middle(false));
    }
    #[test]
    fn colours_mix() {
        assert_eq!(mix(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(mix(0x102030, 0xffffff, 0.0), 0x102030);
        assert!(brightness(0xf3f3f3) > 0.5 && brightness(0x202020) < 0.5);
    }
}
