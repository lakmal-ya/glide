//! Space on a file in the file window: a look into it without opening it, after Quick Look.
//!
//! Text is read here, at most 64 KB of it; for everything else Windows makes the picture, as it
//! does for icons. Nothing in a file is run, and one that lies only in the cloud is not fetched.
use crate::apps::{pixels, Image};
use crate::gfx::{Align::*, *};
use crate::views::Theme;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("GlidePeek");
/// From the touchpad: a quarter of a turn, clockwise if `wParam` is not 0. The file stays as it is.
pub const TURN: u32 = WM_APP + 2;
const WAKE: u32 = WM_APP + 1;
/// Slow files show the window empty after a moment.
const SLOW: usize = 1;
const HEAD: f32 = 42.0;
const FOOT: f32 = 30.0;
const TEXT: (f32, f32) = (780.0, 640.0);
const READ: usize = 64 << 10;
const MARGIN: f32 = 18.0;

enum Content {
    /// Lines, and whether the file goes on.
    Text(Vec<String>, bool),
    Picture(Image),
    /// Nothing to see but what it is.
    Icon(Option<Image>),
}

struct Got {
    path: String,
    content: Content,
    facts: String,
}

struct Ask {
    path: String,
    most: SIZE,
}

struct Peek {
    hwnd: HWND,
    owner: HWND,
    gfx: Rc<Gfx>,
    theme: Theme,
    paper: Rgba,
    mono: IDWriteTextFormat,
    cell: (f32, f32),
    layer: Layer,
    path: String,
    got: Option<Got>,
    /// Long lines are broken here.
    rows: Vec<String>,
    from: usize,
    size: (f32, f32),
    ask: Sender<Ask>,
    answers: Receiver<Got>,
    _target: DesktopWindowTarget,
}

thread_local! {
    static PEEK: RefCell<Option<Peek>> = const { RefCell::new(None) };
}

/// Text if it is some: UTF-8, or UTF-16 with its mark. `whole`: there is no more of it.
fn text(bytes: &[u8], whole: bool) -> Option<String> {
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match bytes {
        [0xFF, 0xFE, ..] => return Some(wide(u16::from_le_bytes)),
        [0xFE, 0xFF, ..] => return Some(wide(u16::from_be_bytes)),
        _ => {}
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => Some(s.into()),
        // Cut in the middle of a letter.
        Err(e) if !whole && e.error_len().is_none() => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok().map(String::from),
        Err(_) => None,
    }
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(|l| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect()).collect()
}

fn broken(lines: &[String], wide: usize) -> Vec<String> {
    let mut out = vec![];
    for l in lines {
        let c: Vec<char> = l.chars().collect();
        if c.is_empty() {
            out.push(String::new());
        }
        out.extend(c.chunks(wide.max(1)).map(|p| p.iter().collect::<String>()));
    }
    out
}

pub fn amount(b: u64) -> String {
    match b {
        0..=1023 => format!("{b} bytes"),
        1024..=1_048_575 => format!("{} KB", b >> 10),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", b as f64 / 1_073_741_824.0),
    }
}

fn read(a: &Ask) -> Got {
    use std::io::Read;
    use std::os::windows::fs::MetadataExt;
    let meta = std::fs::metadata(&a.path).ok();
    let is_file = meta.as_ref().is_some_and(|m| m.is_file());
    // Offline, or fetched when somebody reads it.
    let away = meta.as_ref().is_some_and(|m| m.file_attributes() & (0x1000 | 0x40000 | 0x40_0000) != 0);
    let mut facts = vec![];
    if is_file {
        if let Some((_, e)) = a.path.rsplit('\\').next().and_then(|n| n.rsplit_once('.')).filter(|e| e.1.len() <= 8) {
            facts.push(e.to_uppercase());
        }
    } else {
        facts.push("Folder".into());
        if let Ok(d) = std::fs::read_dir(&a.path) {
            let n = d.take(10_000).count();
            facts.push(if n == 1 { "1 item".into() } else if n == 10_000 { "10000 items or more".into() } else { format!("{n} items") });
        }
    }
    if let Some(m) = &meta {
        if is_file {
            facts.push(amount(m.len()));
        }
        if let Some(t) = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            facts.push(format!("changed {}", crate::views::dated(t.as_secs() as i64)));
        }
    }
    if away {
        facts.push("in the cloud".into());
    }
    let mut content = None;
    if is_file && !away {
        let mut b = vec![];
        if std::fs::File::open(&a.path).and_then(|f| f.take(READ as u64).read_to_end(&mut b)).is_ok() && !b.is_empty() {
            let whole = b.len() < READ;
            content = text(&b, whole).map(|t| Content::Text(lines(&t), !whole));
        }
    }
    let content = content.unwrap_or_else(|| {
        let get = |size: SIZE, how: SIIGBF| unsafe {
            let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(a.path.as_str()), None).ok()?;
            let bmp = f.GetImage(size, how).ok()?;
            pixels(bmp)
        };
        let seen = if is_file { get(a.most, if away { SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY } else { SIIGBF_THUMBNAILONLY }) } else { None };
        match seen {
            Some(i) => Content::Picture(i),
            None => Content::Icon(get(SIZE { cx: 256, cy: 256 }, SIIGBF_ICONONLY)),
        }
    });
    Got { path: a.path.clone(), content, facts: facts.join(", ") }
}

/// Reads on a thread of its own; only the last wish counts.
fn worker(window: isize) -> (Sender<Ask>, Receiver<Got>) {
    let (ask, wishes) = channel::<Ask>();
    let (tell, answers) = channel();
    let _ = std::thread::Builder::new().name("peek".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        while let Ok(mut a) = wishes.recv() {
            while let Ok(later) = wishes.try_recv() {
                a = later;
            }
            if tell.send(read(&a)).is_err() {
                return;
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(window as _)), WAKE, WPARAM(0), LPARAM(0));
            }
        }
    });
    (ask, answers)
}

/// Where the parts of the head are.
fn close_at() -> Rect {
    rect(16.0, HEAD / 2.0 - 6.0, 12.0, 12.0)
}
fn open_at(w: f32) -> Rect {
    rect(w - 74.0, HEAD / 2.0 - 13.0, 60.0, 26.0)
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
        }
        WM_NCHITTEST => {
            let mut p = POINT { x, y };
            let _ = ScreenToClient(h, &mut p);
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            let (x, y) = (p.x as f32 / s, p.y as f32 / s);
            let button = close_at().inset(-8.0).has(x, y) || open_at(r.right as f32 / s).has(x, y);
            return LRESULT(if y < HEAD && !button { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_LBUTTONUP => {
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            let (x, y) = (x as f32 / s, y as f32 / s);
            if close_at().inset(-8.0).has(x, y) {
                close();
            } else if open_at(r.right as f32 / s).has(x, y) {
                open();
            }
        }
        WM_MOUSEWHEEL => with(|p| p.scroll((w.0 >> 16) as i16 as f32 / 120.0)),
        WM_TIMER => {
            let _ = KillTimer(Some(h), SLOW);
            with(|p| p.show());
        }
        WAKE => with(|p| p.receive()),
        TURN => with(|p| p.turn(w.0 != 0)),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

fn with(f: impl FnOnce(&mut Peek)) {
    PEEK.with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            if let Some(p) = p.as_mut() {
                f(p);
            }
        }
    });
}

/// The size of the window for a picture.
fn around(i: &Image, s: f32, (rw, rh): (f32, f32)) -> (f32, f32) {
    ((i.w as f32 / s + 2.0).clamp(420.0, rw * 0.8), (i.h as f32 / s).clamp(120.0, rh * 0.78) + HEAD + FOOT)
}

impl Peek {
    fn new(gfx: Rc<Gfx>, owner: HWND, theme: Theme, dark: bool) -> Result<Peek> {
        unsafe {
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            // The second time it is there already.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
            let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, CLASS, w!("Preview"), WS_POPUP, 0, 0, 400, 200, Some(owner), None, Some(module), None)?;
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
            let target = gfx.target(hwnd)?;
            let layer = Layer::new(&gfx)?;
            target.SetRoot(&layer.visual)?;
            let mono = gfx.mono(&["Cascadia Mono", "Consolas"], 12.5, false, false)?;
            let cell = gfx.cell(&mono);
            let (ask, answers) = worker(hwnd.0 as isize);
            Ok(Peek { hwnd, owner, gfx, theme, paper: Rgba::hex(if dark { 0x232325 } else { 0xf6f6f6 }), mono, cell, layer, path: String::new(), got: None, rows: vec![], from: 0, size: (420.0, 200.0), ask, answers, _target: target })
        }
    }

    fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.owner) }.max(96) as f32 / 96.0
    }

    /// The part of the screen the file window is on that is free.
    fn room(&self) -> RECT {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            let _ = GetMonitorInfoW(MonitorFromWindow(self.owner, MONITOR_DEFAULTTONEAREST), &mut i);
        }
        i.rcWork
    }

    fn look(&mut self, path: String) {
        let r = self.room();
        let most = SIZE { cx: ((r.right - r.left) as f32 * 0.7) as i32, cy: ((r.bottom - r.top) as f32 * 0.75) as i32 };
        let _ = self.ask.send(Ask { path: path.clone(), most });
        self.path = path;
        unsafe {
            SetTimer(Some(self.hwnd), SLOW, 250, None);
        }
    }

    fn receive(&mut self) {
        while let Ok(g) = self.answers.try_recv() {
            // Somebody has gone on to another file.
            if g.path != self.path {
                continue;
            }
            self.forget();
            let r = self.room();
            let s = self.scale();
            let (rw, rh) = ((r.right - r.left) as f32 / s, (r.bottom - r.top) as f32 / s);
            self.from = 0;
            self.rows.clear();
            self.size = match &g.content {
                Content::Text(lines, _) => {
                    let w = TEXT.0.min(rw * 0.8);
                    self.rows = broken(lines, ((w - 2.0 * MARGIN) / self.cell.0) as usize);
                    let h = (self.rows.len() as f32 * self.cell.1 + HEAD + FOOT + 2.0 * MARGIN).clamp(220.0, TEXT.1.min(rh * 0.85));
                    (w, h)
                }
                Content::Picture(i) => around(i, s, (rw, rh)),
                Content::Icon(_) => (420.0, 240.0),
            };
            self.got = Some(g);
            unsafe {
                let _ = KillTimer(Some(self.hwnd), SLOW);
            }
            self.show();
        }
    }

    fn turn(&mut self, clockwise: bool) {
        let Some(Got { content: Content::Picture(i), .. }) = &mut self.got else { return };
        let new = i.turned(clockwise);
        let old = std::mem::replace(i, new.clone());
        self.gfx.drop_image(&old);
        let (r, s) = (self.room(), self.scale());
        self.size = around(&new, s, ((r.right - r.left) as f32 / s, (r.bottom - r.top) as f32 / s));
        self.show();
    }

    /// Large pictures do not stay in memory.
    fn forget(&mut self) {
        if let Some(Got { content: Content::Picture(i) | Content::Icon(Some(i)), .. }) = self.got.take() {
            self.gfx.drop_image(&i);
        }
    }

    fn show(&mut self) {
        let (r, s) = (self.room(), self.scale());
        let (w, h) = ((self.size.0 * s).round() as i32, (self.size.1 * s).round() as i32);
        self.paint();
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, (r.left + r.right - w) / 2, (r.top + r.bottom - h) / 2, w, h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
        }
    }

    fn page(&self) -> usize {
        ((self.size.1 - HEAD - FOOT - MARGIN) / self.cell.1) as usize
    }

    fn scroll(&mut self, by: f32) {
        let last = self.rows.len().saturating_sub(self.page());
        let to = (self.from as f32 - by * 3.0).clamp(0.0, last as f32) as usize;
        if to != self.from {
            self.from = to;
            self.paint();
        }
    }

    fn paint(&mut self) {
        let Ok(new) = Layer::new(&self.gfx) else { return };
        let mut layer = std::mem::replace(&mut self.layer, new);
        let gfx = self.gfx.clone();
        let _ = layer.paint(&gfx, self.size, self.scale(), |p| self.draw(p));
        self.layer = layer;
    }

    fn draw(&self, p: &Painter) {
        let ((w, h), t) = (self.size, &self.theme);
        p.fill(rect(0.0, 0.0, w, h), 0.0, self.paper);
        let body = rect(0.0, HEAD, w, h - HEAD - FOOT);
        // What is still there from the file before is not shown under a new name.
        let got = self.got.as_ref().filter(|g| g.path == self.path);
        match got.map(|g| &g.content) {
            None => p.text("Loading…", body, 13.0, 400, Center, t.soft()),
            Some(Content::Text(..)) if self.rows.is_empty() => p.text("Empty", body, 13.0, 400, Center, t.soft()),
            Some(Content::Text(..)) => {
                for (i, l) in self.rows.iter().skip(self.from).take(self.page()).enumerate() {
                    p.run(l, MARGIN, HEAD + MARGIN / 2.0 + self.cell.1 * i as f32, &self.mono, t.text.a(0.9));
                }
                if self.rows.len() > self.page() {
                    let (all, track) = (self.rows.len() as f32, body.h - 8.0);
                    let long = (track * self.page() as f32 / all).max(24.0);
                    let at = (track - long) * self.from as f32 / (self.rows.len() - self.page()) as f32;
                    p.fill(rect(w - 9.0, body.y + 4.0 + at, 5.0, long), 2.5, t.text.a(0.25));
                }
            }
            Some(Content::Picture(i)) => {
                let s = self.scale();
                let k = (body.w / (i.w as f32 / s)).min(body.h / (i.h as f32 / s)).min(1.0);
                let (iw, ih) = (i.w as f32 / s * k, i.h as f32 / s * k);
                p.image(i, rect(body.x + (body.w - iw) / 2.0, body.y + (body.h - ih) / 2.0, iw, ih), 0.0, 1.0);
            }
            Some(Content::Icon(i)) => {
                if let Some(i) = i {
                    p.image(i, rect(w / 2.0 - 48.0, body.y + (body.h - 96.0) / 2.0, 96.0, 96.0), 0.0, 1.0);
                }
            }
        }
        p.fill(rect(0.0, 0.0, w, HEAD), 0.0, self.paper);
        p.fill(close_at(), 6.0, Rgba::hex(0xff5f57));
        let name = self.path.rsplit('\\').next().unwrap_or("");
        p.text(name, rect(84.0, 0.0, w - 168.0, HEAD), 13.5, 600, Center, t.text);
        p.fill(open_at(w), 7.0, t.text.a(0.10));
        p.text("Open", open_at(w), 12.0, 500, Center, t.text);
        p.fill(rect(0.0, h - FOOT, w, FOOT), 0.0, self.paper);
        if let Some(g) = got {
            let more = if matches!(g.content, Content::Text(_, true)) { ", the first 64 KB" } else { "" };
            p.text(&format!("{}{more}", g.facts), rect(MARGIN, h - FOOT, w - 2.0 * MARGIN, FOOT - 4.0), 12.0, 400, Center, t.text.a(0.55));
        }
    }
}

pub fn shown() -> bool {
    PEEK.with(|p| p.try_borrow().is_ok_and(|p| p.is_some()))
}

/// Shows a file; the window is made if there is none.
pub fn show(gfx: &Rc<Gfx>, owner: HWND, theme: Theme, dark: bool, path: String) {
    if !shown() {
        let Ok(new) = Peek::new(gfx.clone(), owner, theme, dark) else { return };
        PEEK.with(|p| *p.borrow_mut() = Some(new));
    }
    with(|p| {
        if p.path != path {
            p.look(path);
        }
    });
}

pub fn close() {
    // Taken out first: the window says a few things while it goes.
    if let Some(mut p) = PEEK.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        p.forget();
        unsafe {
            let _ = DestroyWindow(p.hwnd);
        }
    }
}

/// As a double click would, with the program that belongs to it.
fn open() {
    let mut path = None;
    with(|p| path = Some(p.path.clone()));
    close();
    if let Some(p) = path {
        crate::apps::run(&p, "", false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn knows_text_from_other_things() {
        assert_eq!(text("ආයුබෝවන්".as_bytes(), true).as_deref(), Some("ආයුබෝවන්"));
        assert_eq!(text(b"\xEF\xBB\xBFa", true).as_deref(), Some("a"));
        assert_eq!(text(b"\xFF\xFEa\0b\0", true).as_deref(), Some("ab"));
        assert_eq!(text(b"PK\x03\x04\0\0", true), None);
        assert_eq!(text(b"%PDF\xE2\xE3\xCF\xD3", true), None);
        // Cut within a letter: fine in the middle of a file, not at its end.
        assert_eq!(text(b"a\xE0\xB6", false).as_deref(), Some("a"));
        assert_eq!(text(b"a\xE0\xB6", true), None);
    }
    #[test]
    fn a_picture_turns() {
        let px: Vec<u8> = (0..6u8).flat_map(|i| [i; 4]).collect();
        let i = Image { w: 3, h: 2, px: std::sync::Arc::new(px), shape: crate::apps::Shape::Full };
        let see = |i: &Image| (i.w, i.h, i.px.chunks(4).map(|p| p[0]).collect::<Vec<_>>());
        // 0 1 2 / 3 4 5
        assert_eq!(see(&i.turned(true)), (2, 3, vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(see(&i.turned(false)), (2, 3, vec![2, 5, 1, 4, 0, 3]));
        assert_eq!(see(&i.turned(true).turned(false)), see(&i));
    }
    #[test]
    fn long_lines_are_broken() {
        let l = lines("ab\tc\r\n\nabcdefg");
        assert_eq!(l, ["ab    c", "", "abcdefg"]);
        assert_eq!(broken(&l, 4), ["ab  ", "  c", "", "abcd", "efg"]);
        assert_eq!((amount(900), amount(2048), amount(3 << 20)), ("900 bytes".into(), "2 KB".into(), "3.0 MB".into()));
    }
}
