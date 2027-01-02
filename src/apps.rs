//! Installed programs, open windows, which belongs to which, and their icons.
use crate::app::{post, Msg};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Premultiplied BGRA.
#[derive(Clone)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Arc<Vec<u8>>,
    pub shape: Shape,
}

impl Image {
    /// A quarter of a turn.
    pub fn turned(&self, clockwise: bool) -> Image {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..w {
            for x in 0..h {
                let (i, j) = if clockwise { (y, h - 1 - x) } else { (w - 1 - y, x) };
                px.extend_from_slice(&self.px[(j * w + i) * 4..][..4]);
            }
        }
        Image { w: self.h, h: self.w, px: Arc::new(px), shape: self.shape }
    }
    /// The colour it is remembered by, bright enough to stand on black.
    pub fn glow(&self) -> [f32; 3] {
        let (mut sum, mut all) = ([0.0f32; 3], 0.0f32);
        for p in self.px.chunks_exact(4).step_by(7) {
            let c = [p[2] as f32, p[1] as f32, p[0] as f32];
            // Grey says little.
            let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
            let much = (hi - lo) * hi + 1.0;
            (0..3).for_each(|i| sum[i] += c[i] * much);
            all += much * 255.0;
        }
        let c = sum.map(|s| s / all.max(1.0));
        let k = 0.95 / c[0].max(c[1]).max(c[2]).max(0.05);
        c.map(|v| (v * k * 0.8 + 0.2).min(1.0))
    }
}

/// How a picture sits on its rounded tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Fills it already.
    Full,
    /// Dark or colourful: wants a light tile.
    OnLight,
    /// Mostly white: wants a dark tile.
    OnDark,
}

/// Cut the empty edge away, to a square, and see what kind of picture it is.
fn fit(px: &[u8], side: usize) -> Option<Image> {
    let at = |x: usize, y: usize| &px[(y * side + x) * 4..][..4];
    let (mut l, mut t, mut r, mut b) = (side, side, 0, 0);
    let (mut solid, mut ink, mut white) = (0u32, 0u32, 0u32);
    for y in 0..side {
        for x in 0..side {
            let p = at(x, y);
            if p[3] > 24 {
                (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
            }
            if p[3] > 128 {
                ink += 1;
                solid += (p[3] > 230) as u32;
                white += (p[0].min(p[1]).min(p[2]) > 200) as u32;
            }
        }
    }
    if ink == 0 {
        return None;
    }
    let cut = (r - l).max(b - t);
    let (x0, y0) = (((l + r) / 2).saturating_sub(cut / 2).min(side - cut), ((t + b) / 2).saturating_sub(cut / 2).min(side - cut));
    let out: Vec<u8> = (y0..y0 + cut).flat_map(|y| px[(y * side + x0) * 4..][..cut * 4].iter().copied()).collect();
    let shape = if solid as f32 > 0.94 * (cut * cut) as f32 {
        Shape::Full
    } else if white as f32 > 0.75 * ink as f32 {
        Shape::OnDark
    } else {
        Shape::OnLight
    };
    Some(Image { w: cut as u32, h: cut as u32, px: Arc::new(out), shape })
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub id: String,
    /// Lower case path of the program behind it, if it is a plain one.
    pub exe: String,
}

#[derive(Clone, Debug)]
pub struct Win {
    pub hwnd: isize,
    /// The id of an entry, or the path of a program that has none.
    pub key: String,
    pub title: String,
}

pub fn is_path(key: &str) -> bool {
    key.as_bytes().get(1) == Some(&b':')
}

pub fn stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

unsafe fn take(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}

pub fn installed() -> Result<Vec<Entry>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = vec![];
        loop {
            let mut one = [None];
            let mut n = 0;
            if items.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let (Ok(name), Ok(id)) = (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)) else { continue };
            let (name, id) = (take(name), take(id));
            let exe = item.cast::<IShellItem2>().and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath)).map(|p| take(p).to_lowercase()).unwrap_or_default();
            let low = name.to_lowercase();
            if id.starts_with("http") || low.starts_with("uninstall ") || ["txt", "url", "html", "chm", "pdf"].iter().any(|e| exe.ends_with(&format!(".{e}"))) {
                continue;
            }
            out.push(Entry { name, id, exe });
        }
        for e in &mut out {
            if e.id.starts_with("Microsoft.WindowsTerminal_") && e.name == "Terminal" {
                e.name = "Windows Terminal".into();
            }
        }
        out.push(Entry { name: "Terminal".into(), id: TERMINAL.into(), exe: String::new() });
        out.push(Entry { name: "Files".into(), id: FILES.into(), exe: String::new() });
        out.push(Entry { name: crate::tasks::NAME.into(), id: TASKS.into(), exe: String::new() });
        out.sort_by_key(|e| e.name.to_lowercase());
        Ok(out)
    }
}

/// What is pinned to the Windows taskbar, by name.
fn taskbar_pins() -> Vec<String> {
    let dir = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Microsoft/Internet Explorer/Quick Launch/User Pinned/TaskBar");
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "lnk")).collect();
    all.sort_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    all.iter().map(|p| stem(&p.to_string_lossy())).collect()
}

pub fn default_pins(all: &[Entry]) -> Vec<String> {
    let mut pins: Vec<String> = vec![EXPLORER.into()];
    for name in taskbar_pins() {
        if let Some(e) = all.iter().find(|e| e.name.eq_ignore_ascii_case(&name)) {
            if !pins.contains(&e.id) {
                pins.push(e.id.clone());
            }
        }
    }
    pins.retain(|p| all.iter().any(|e| e.id == *p));
    pins.truncate(8);
    pins
}

unsafe fn process_path(hwnd: HWND) -> (String, String) {
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Default::default() };
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    let path = match QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n) {
        Ok(()) => String::from_utf16_lossy(&buf[..n as usize]),
        Err(_) => String::new(),
    };
    let mut n = buf.len() as u32;
    let id = if GetApplicationUserModelId(h, &mut n, Some(PWSTR(buf.as_mut_ptr()))) == ERROR_SUCCESS && n > 0 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { String::new() };
    let _ = CloseHandle(h);
    (path, id)
}

/// The file of the program a window belongs to.
pub fn program(h: HWND) -> String {
    unsafe { process_path(h) }.0
}

unsafe fn window_id(hwnd: HWND) -> String {
    let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) else { return String::new() };
    let Ok(v) = store.GetValue(&PKEY_AppUserModel_ID) else { return String::new() };
    PropVariantToStringAlloc(&v).map(|p| take(p)).unwrap_or_default()
}

/// Ours; see `term.rs`.
pub const TERMINAL: &str = crate::term::ID;

/// Once, after the first start with a version that knows of it. True if something changed.
pub fn add_terminal(pins: &mut Vec<String>, added: &mut bool, all: &[Entry]) -> bool {
    if *added || !all.iter().any(|e| e.id == TERMINAL) {
        return false;
    }
    *added = true;
    if !pins.iter().any(|p| p == TERMINAL) {
        pins.push(TERMINAL.into());
    }
    true
}

/// Ours; see `files.rs`.
pub const FILES: &str = crate::files::ID;
/// Ours; see `tasks.rs`.
pub const TASKS: &str = crate::tasks::ID;

/// The same for the file window, which comes first.
pub fn add_files(pins: &mut Vec<String>, added: &mut bool, all: &[Entry]) -> bool {
    if *added || !all.iter().any(|e| e.id == FILES) {
        return false;
    }
    *added = true;
    if !pins.iter().any(|p| p == FILES) {
        pins.insert(0, FILES.into());
    }
    true
}

const EXPLORER: &str = "Microsoft.Windows.Explorer";

/// Which app a window belongs to: by its own id, its program, or the package of its process.
pub fn owner(all: &[Entry], window_id: &str, exe: &str, process_id: &str) -> String {
    let by_id = |id: &str| all.iter().find(|e| !id.is_empty() && e.id.eq_ignore_ascii_case(id));
    let exe_low = exe.to_lowercase();
    // The entry of the file manager names no program.
    let process_id = match () {
        _ if exe_low.ends_with("\\windows\\explorer.exe") => EXPLORER,
        _ if exe_low.ends_with("\\glide.exe") => TERMINAL,
        _ => process_id,
    };
    by_id(window_id)
        .or_else(|| by_id(process_id))
        .or_else(|| all.iter().filter(|e| !exe.is_empty() && e.exe == exe_low).min_by_key(|e| e.name.len()))
        .map(|e| e.id.clone())
        .unwrap_or_else(|| if exe.is_empty() { window_id.into() } else { exe.into() })
}

pub fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn wanted(hwnd: HWND) -> bool {
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if !IsWindowVisible(hwnd).as_bool() || ex.contains(WS_EX_TOOLWINDOW) {
            return false;
        }
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|h| !h.is_invalid());
        if !ex.contains(WS_EX_APPWINDOW) && (owned || ex.contains(WS_EX_NOACTIVATE)) {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        cloaked == 0 && GetWindowTextLengthW(hwnd) > 0
    }
}

/// Open windows of programs, the one in front first.
pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    let mut found: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    found.retain(|h| wanted(*h));
    found
}

/// The same with names and owners. Those are remembered: they never change.
pub fn open(all: &[Entry], known: &mut HashMap<isize, String>) -> Vec<Win> {
    let found = windows();
    known.retain(|k, _| found.iter().any(|h| h.0 as isize == *k));
    found
        .into_iter()
        .map(|h| {
            let hwnd = h.0 as isize;
            let key = known
                .entry(hwnd)
                .or_insert_with(|| unsafe {
                    let (exe, id) = process_path(h);
                    owner(all, &window_id(h), &exe, &id)
                })
                .clone();
            Win { hwnd, key, title: title(h) }
        })
        .collect()
}

fn shell_item(key: &str) -> Result<IShellItem> {
    let name = if is_path(key) || key.starts_with("shell:") { key.to_string() } else { format!("shell:AppsFolder\\{key}") };
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }
}

pub fn icon(key: &str) -> Option<Image> {
    const S: i32 = 128;
    unsafe {
        let f: IShellItemImageFactory = shell_item(key).ok()?.cast().ok()?;
        let bmp = f.GetImage(SIZE { cx: S, cy: S }, SIIGBF_ICONONLY).ok()?;
        let i = pixels(bmp).filter(|i| (i.w, i.h) == (S as u32, S as u32))?;
        fit(&i.px, S as usize)
    }
}

/// What a bitmap of Windows shows; the bitmap is gone afterwards.
pub fn pixels(bmp: HBITMAP) -> Option<Image> {
    unsafe {
        let mut b = BITMAP::default();
        let known = GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) > 0;
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        if !known || w < 1 || h < 1 {
            let _ = DeleteObject(bmp.into());
            return None;
        }
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        if lines != h {
            return None;
        }
        // Old icons come without transparency at all, and some are not premultiplied.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        if px.chunks_exact(4).any(|p| p[0].max(p[1]).max(p[2]) > p[3]) {
            px.chunks_exact_mut(4).for_each(|p| {
                let a = p[3] as u32;
                p[..3].iter_mut().for_each(|c| *c = (*c as u32 * a / 255) as u8);
            });
        }
        Some(Image { w: w as u32, h: h as u32, px: Arc::new(px), shape: Shape::Full })
    }
}

/// Any picture file to a square of at most `side` pixels, cut from the middle.
pub fn decode(bytes: &[u8], side: u32) -> Option<Image> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL).ok()?;
        let s = wic.CreateStream().ok()?;
        s.InitializeFromMemory(bytes).ok()?;
        let frame = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let cut = w.min(h);
        if cut == 0 {
            return None;
        }
        let clip = wic.CreateBitmapClipper().ok()?;
        clip.Initialize(&frame, &WICRect { X: ((w - cut) / 2) as i32, Y: ((h - cut) / 2) as i32, Width: cut as i32, Height: cut as i32 }).ok()?;
        let side = side.min(cut);
        let scale = wic.CreateBitmapScaler().ok()?;
        scale.Initialize(&clip, side, side, WICBitmapInterpolationModeFant).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&scale, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut px = vec![0u8; (side * side * 4) as usize];
        conv.CopyPixels(std::ptr::null(), side * 4, &mut px).ok()?;
        Some(Image { w: side, h: side, px: Arc::new(px), shape: Shape::Full })
    }
}

pub enum Job {
    /// Read the list of installed programs again.
    List,
    Icon(String),
    Open { key: String, admin: bool },
    /// An address, a file or a page of the Windows settings.
    Web(String),
    /// Show the file of a program in its folder.
    Reveal(String),
    /// Ask, then empty the bin.
    EmptyBin,
    /// How many things are in it.
    CountBin,
    /// Start a terminal that waits.
    Terminal,
}

fn bin() -> i64 {
    let mut i = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    let _ = unsafe { SHQueryRecycleBinW(None, &mut i) };
    i.i64NumItems
}

pub fn run(what: &str, args: &str, admin: bool) -> bool {
    launch(what, args, admin, SW_SHOWNORMAL)
}

/// As an administrator, without a window; Windows asks first.
pub fn quietly(what: &str, args: &str) -> bool {
    launch(what, args, true, SW_HIDE)
}

fn launch(what: &str, args: &str, admin: bool, show: SHOW_WINDOW_CMD) -> bool {
    let (what, args) = (HSTRING::from(what), HSTRING::from(args));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
        lpFile: PCWSTR(what.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: show.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i).is_ok() }
}

/// Two threads: icons take their time and must not hold up what somebody clicked.
pub fn start() -> Sender<Job> {
    let (tx, rx) = channel::<Job>();
    let (icon_tx, icon_rx) = channel::<String>();
    let com = || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    };
    std::thread::spawn(move || {
        com();
        while let Ok(key) = icon_rx.recv() {
            post(Msg::Icon(icon(&key), key));
        }
    });
    std::thread::spawn(move || {
        com();
        while let Ok(job) = rx.recv() {
            match job {
                Job::List => post(Msg::Apps(installed().unwrap_or_default())),
                Job::Icon(key) => drop(icon_tx.send(key)),
                Job::Open { key, admin } => {
                    if key == TASKS && !admin {
                        crate::tasks::call();
                        continue;
                    }
                    let own = [TASKS, TERMINAL, FILES].contains(&key.as_str());
                    let start = match key.as_str() {
                        FILES => "--files",
                        TASKS => "--tasks",
                        _ => "--terminal --new",
                    };
                    if key == TERMINAL && !admin && crate::term::call() {
                        continue;
                    }
                    let what = match () {
                        _ if own => std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
                        _ if is_path(&key) => key,
                        _ => format!("shell:AppsFolder\\{key}"),
                    };
                    if !run(&what, if own { start } else { "" }, admin) && !admin {
                        post(Msg::Say("That did not open".into()));
                    }
                }
                Job::Web(url) => drop(run(&url, "", false)),
                Job::Reveal(path) => drop(run("explorer.exe", &format!("/select,\"{path}\""), false)),
                Job::EmptyBin => {
                    // Windows asks whether one is sure.
                    let _ = unsafe { SHEmptyRecycleBinW(None, None, 0) };
                    post(Msg::Bin(bin()));
                }
                Job::CountBin => post(Msg::Bin(bin())),
                Job::Terminal => {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).args(["--terminal", "--wait"]).spawn();
                    }
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_terminal_is_added_once() {
        let all = [Entry { name: "Terminal".into(), id: TERMINAL.into(), exe: String::new() }];
        let (mut pins, mut added) = (vec!["a".to_string()], false);
        assert!(!add_terminal(&mut pins, &mut added, &[]) && !added);
        assert!(add_terminal(&mut pins, &mut added, &all));
        assert_eq!(pins, ["a", TERMINAL]);
        pins.pop();
        assert!(!add_terminal(&mut pins, &mut added, &all));
        assert_eq!(pins, ["a"]);
    }
    #[test]
    fn icons_lose_their_empty_edge() {
        let pic = |c: [u8; 4], from: usize, to: usize| {
            let mut px = vec![0u8; 32 * 32 * 4];
            for y in from..to {
                for x in from..to {
                    px[(y * 32 + x) * 4..][..4].copy_from_slice(&c);
                }
            }
            fit(&px, 32)
        };
        let i = pic([10, 20, 200, 255], 8, 24).unwrap();
        assert_eq!((i.w, i.h, i.px.len(), i.shape), (16, 16, 16 * 16 * 4, Shape::Full));
        assert!(i.px.chunks(4).all(|p| p == [10, 20, 200, 255]));
        assert_eq!(pic([200, 200, 200, 200], 0, 32).unwrap().shape, Shape::OnLight);
        assert_eq!(pic([220, 220, 220, 220], 3, 9).unwrap().shape, Shape::OnDark);
        assert!(pic([0; 4], 0, 32).is_none());
    }
    #[test]
    fn windows_find_their_app() {
        let e = |name: &str, id: &str, exe: &str| Entry { name: name.into(), id: id.into(), exe: exe.into() };
        let all = [e("Chrome Apps", "x", "c:\\chrome.exe"), e("Chrome", "Chrome", "c:\\chrome.exe"), e("Mail", "Chrome._crx_1", ""), e("Calc", "Ms.Calc!App", ""), e("Files", EXPLORER, "")];
        assert_eq!(owner(&all, "", "C:\\Windows\\explorer.exe", ""), EXPLORER);
        assert_eq!(owner(&all, "", "C:\\Chrome.exe", ""), "Chrome");
        assert_eq!(owner(&all, "chrome._crx_1", "C:\\Chrome.exe", ""), "Chrome._crx_1");
        assert_eq!(owner(&all, "", "C:\\calc.exe", "Ms.Calc!App"), "Ms.Calc!App");
        assert_eq!(owner(&all, "odd.id", "C:\\Other.exe", ""), "C:\\Other.exe");
        assert!(is_path("C:\\x") && !is_path("Chrome") && !is_path(""));
    }
}
