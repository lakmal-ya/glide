//! The file window: a sidebar of glass, a toolbar and a path bar of ours around the view of files
//! that Windows gives to any program. So copying, dragging, menus, renaming and previews are the
//! ones of Explorer, and nothing here ever touches a file itself.
use crate::app::{registry, PERSONAL};
use crate::config::Config;
use crate::gfx::{Align::*, *};
use crate::views::Theme;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use windows::core::*;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionColorBrush, ContainerVisual, SpriteVisual};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("GlideFiles");
/// Its id in the dock.
pub const ID: &str = "Glide.Files";
const SIDE: f32 = 196.0;
const TOP: f32 = 52.0;
const PATH: f32 = 28.0;
const LINE: f32 = 30.0;
const COUNT: usize = 1;
const WAKE: u32 = WM_APP + 1;

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Close,
    Minimise,
    Zoom,
    Back,
    Forward,
    Icons,
    List,
    NewFolder,
    Search,
    Clear,
    Place(usize),
    Crumb(usize),
    /// Takes the click so that the window is not dragged by it.
    Nothing,
}

enum Ev {
    Move(f32, f32),
    Leave,
    Down(f32, f32),
    Up(f32, f32),
    Wheel(f32),
    Char(char),
    Key(VIRTUAL_KEY),
    Command(Hit),
    Up1,
    Size,
    Focus(bool),
    Theme,
    Went(String),
    Failed,
    Count,
}

struct Place {
    name: String,
    /// What `SHCreateItemFromParsingName` understands.
    path: String,
    symbol: u32,
    /// Starts a group of this name.
    group: Option<&'static str>,
}

struct Window {
    hwnd: HWND,
    gfx: Rc<Gfx>,
    theme: Theme,
    dark: bool,
    scale: f32,
    layer: Layer,
    back: SpriteVisual,
    tint: SpriteVisual,
    tint_brush: CompositionColorBrush,
    page: SpriteVisual,
    page_brush: CompositionColorBrush,
    view: IExplorerBrowser,
    places: Vec<Place>,
    scroll: f32,
    /// Where we were, and where in that we are now.
    past: Vec<String>,
    at: usize,
    here: String,
    title: String,
    crumbs: Vec<(String, String)>,
    icons: bool,
    count: (i32, i32),
    query: String,
    typing: bool,
    /// What is shown was found, it is no folder.
    found: bool,
    active: bool,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    tracking: bool,
    dirty: bool,
    _root: ContainerVisual,
    _target: DesktopWindowTarget,
    _queue: DispatcherQueueController,
}

thread_local! {
    static APP: RefCell<Option<Window>> = const { RefCell::new(None) };
    static EVENTS: RefCell<VecDeque<Ev>> = RefCell::default();
}

fn push(e: Ev) {
    EVENTS.with(|q| q.borrow_mut().push_back(e));
}

/// Hears where the view goes: a double click on a folder is its own business.
#[implement(IExplorerBrowserEvents)]
struct Ears(isize);

impl IExplorerBrowserEvents_Impl for Ears_Impl {
    fn OnNavigationPending(&self, _: *const ITEMIDLIST) -> Result<()> {
        Ok(())
    }
    fn OnViewCreated(&self, _: Ref<IShellView>) -> Result<()> {
        Ok(())
    }
    fn OnNavigationComplete(&self, folder: *const ITEMIDLIST) -> Result<()> {
        if let Some(path) = unsafe { SHCreateItemFromIDList::<IShellItem>(folder) }.ok().and_then(|i| name(&i, SIGDN_DESKTOPABSOLUTEPARSING)) {
            push(Ev::Went(path));
            self.wake();
        }
        Ok(())
    }
    fn OnNavigationFailed(&self, _: *const ITEMIDLIST) -> Result<()> {
        push(Ev::Failed);
        self.wake();
        Ok(())
    }
}
impl Ears {
    fn wake(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as _)), WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

fn name(i: &IShellItem, how: SIGDN) -> Option<String> {
    unsafe {
        let p = i.GetDisplayName(how).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn item(path: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

/// A folder that holds what a search in `folder` finds: these words anywhere in the name.
fn search(words: &str, folder: &str) -> Result<IShellItem> {
    use windows::Win32::System::Search::{Common::COP_VALUE_CONTAINS, ConditionFactory, IConditionFactory};
    unsafe {
        let made: ISearchFolderItemFactory = CoCreateInstance(&SearchFolderItemFactory, None, CLSCTX_INPROC_SERVER)?;
        made.SetDisplayName(&HSTRING::from(format!("“{words}”")))?;
        let scope: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item(folder)?)?;
        made.SetScope(&scope)?;
        let says: IConditionFactory = CoCreateInstance(&ConditionFactory, None, CLSCTX_INPROC_SERVER)?;
        let c = says.MakeLeaf(w!("System.ItemNameDisplay"), COP_VALUE_CONTAINS, PCWSTR::null(), &PROPVARIANT::from(words), None, None, None, false)?;
        made.SetCondition(&c)?;
        made.GetShellItem()
    }
}

/// Go somewhere: what was ahead is forgotten. Going back or forward changes nothing.
fn went(past: &mut Vec<String>, at: &mut usize, to: &str) {
    if past.get(*at).is_some_and(|p| p == to) {
        return;
    }
    if !past.is_empty() {
        past.truncate(*at + 1);
    }
    past.push(to.into());
    *at = past.len() - 1;
}

fn symbol_for(path: &str) -> u32 {
    let low = path.to_lowercase();
    let is = |id: &GUID| unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).is_ok_and(|p| {
            let same = p.to_string().is_ok_and(|p| p.to_lowercase() == low);
            CoTaskMemFree(Some(p.0 as _));
            same
        })
    };
    match () {
        _ if is(&FOLDERID_Desktop) => 0xE7F4,
        _ if is(&FOLDERID_Downloads) => 0xE896,
        _ if is(&FOLDERID_Documents) => 0xE8A5,
        _ if is(&FOLDERID_Pictures) => 0xE8B9,
        _ if is(&FOLDERID_Music) => 0xE8D6,
        _ if is(&FOLDERID_Videos) => 0xE714,
        _ => 0xE8B7,
    }
}

const RECENT: &str = "shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}";
const LINUX: &str = "shell:::{B2B4A4D1-2754-4140-A2EB-9A76D9D7CDC6}";
const BIN: &str = "shell:RecycleBinFolder";

/// What is pinned in Explorer, then the disks and the rest.
fn places() -> Vec<Place> {
    let mut all = vec![];
    let mut add = |name: String, path: String, symbol: u32, group: Option<&'static str>| all.push(Place { name, path, symbol, group });
    add("Recents".into(), RECENT.into(), 0xE823, Some("Favourites"));
    let pinned = || -> Result<Vec<(String, String)>> {
        let mut key = PROPERTYKEY::default();
        let mut out = vec![];
        unsafe {
            PSGetPropertyKeyFromName(w!("System.Home.IsPinned"), &mut key)?;
            let items: IEnumShellItems = item(RECENT)?.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut one = [None];
                if items.Next(&mut one, None).is_err() {
                    break;
                }
                let Some(i) = one[0].take() else { break };
                if i.cast::<IShellItem2>()?.GetBool(&key).is_ok_and(|b| b.as_bool()) {
                    if let (Some(n), Some(p)) = (name(&i, SIGDN_NORMALDISPLAY), name(&i, SIGDN_DESKTOPABSOLUTEPARSING)) {
                        out.push((n, p));
                    }
                }
            }
        }
        Ok(out)
    };
    let mut pinned = if crate::demo::on() { vec![] } else { pinned().unwrap_or_default() };
    if pinned.is_empty() {
        for id in [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures] {
            if let Ok(i) = unsafe { SHGetKnownFolderItem::<IShellItem>(&id, KF_FLAG_DEFAULT, None) } {
                if let (Some(n), Some(p)) = (name(&i, SIGDN_NORMALDISPLAY), name(&i, SIGDN_DESKTOPABSOLUTEPARSING)) {
                    pinned.push((n, p));
                }
            }
        }
    }
    for (n, p) in pinned {
        let s = symbol_for(&p);
        add(n, p, s, None);
    }
    let mut group = Some("Locations");
    if let Some(home) = std::env::var_os("USERPROFILE").map(|h| h.to_string_lossy().into_owned()) {
        let n = home.rsplit('\\').next().unwrap_or("Home").to_string();
        add(n, home, 0xE80F, group.take());
    }
    if let Some(p) = std::env::var_os("OneDrive").filter(|p| std::path::Path::new(p).is_dir()) {
        add("OneDrive".into(), p.to_string_lossy().into_owned(), 0xE753, group.take());
    }
    let disks = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    for d in (0..26).filter(|d| disks >> d & 1 == 1 && (*d == 2 || !crate::demo::on())) {
        let path = format!("{}:\\", (b'A' + d) as char);
        // A name costs nothing for a disk that is there; an empty drive has none.
        if let Some(n) = item(&path).ok().and_then(|i| name(&i, SIGDN_NORMALDISPLAY)) {
            add(n, path, 0xEDA2, group.take());
        }
    }
    if item(LINUX).is_ok() {
        add("Linux".into(), LINUX.into(), 0xE756, group.take());
    }
    add("Network".into(), "shell:NetworkPlacesFolder".into(), 0xE968, group.take());
    add("Bin".into(), BIN.into(), 0xE74D, group.take());
    all
}

/// Menus, scroll bars and the view follow the dark mode of Windows only if asked by number.
pub fn allow_dark(h: Option<HWND>) {
    unsafe {
        let Ok(m) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        let get = |n: usize| GetProcAddress(m, PCSTR(n as _));
        match h {
            None => {
                if let Some(f) = get(135) {
                    let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                    set(1);
                }
            }
            Some(h) => {
                if let Some(f) = get(133) {
                    let allow: extern "system" fn(HWND, BOOL) -> BOOL = std::mem::transmute(f);
                    let _ = allow(h, true.into());
                }
            }
        }
    }
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
    let p = (x as f32 / s, y as f32 / s);
    let mut answer = LRESULT(0);
    let ev = match m {
        // Only the title bar goes; the edges stay, to be pulled.
        WM_NCCALCSIZE if w.0 != 0 => {
            let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
            let top = r.top;
            DefWindowProcW(h, m, w, l);
            let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
            r.top = top;
            if IsZoomed(h).as_bool() {
                let dpi = GetDpiForWindow(h);
                r.top += GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let d = DefWindowProcW(h, m, w, l);
            if d.0 != HTCLIENT as isize {
                return d;
            }
            let mut p = POINT { x, y };
            let _ = ScreenToClient(h, &mut p);
            let (x, y) = (p.x as f32 / s, p.y as f32 / s);
            if !IsZoomed(h).as_bool() && y < 5.0 {
                return LRESULT(HTTOP as isize);
            }
            let free = APP.with(|a| a.try_borrow().is_ok_and(|a| a.as_ref().is_some_and(|a| !a.hits.iter().any(|i| i.0.has(x, y)))));
            return LRESULT(if y < TOP && free { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_GETMINMAXINFO => {
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (620.0 * s) as i32, y: (320.0 * s) as i32 };
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            return LRESULT(0);
        }
        WAKE => {
            pump();
            return LRESULT(0);
        }
        WM_TIMER => Ev::Count,
        WM_SIZE => Ev::Size,
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            Ev::Size
        }
        WM_ACTIVATE => {
            answer = DefWindowProcW(h, m, w, l);
            Ev::Focus(w.0 as u16 != 0)
        }
        WM_SETTINGCHANGE => Ev::Theme,
        WM_CHAR => match char::from_u32(w.0 as u32) {
            Some(c) => Ev::Char(c),
            None => return LRESULT(0),
        },
        WM_KEYDOWN => Ev::Key(VIRTUAL_KEY(w.0 as u16)),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Ev::Down(p.0, p.1),
        WM_LBUTTONUP => Ev::Up(p.0, p.1),
        WM_MOUSEMOVE => Ev::Move(p.0, p.1),
        WM_MOUSELEAVE => Ev::Leave,
        WM_MOUSEWHEEL => Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0),
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => return DefWindowProcW(h, m, w, l),
    };
    push(ev);
    pump();
    answer
}

/// Handles what has come in; what arrives during that waits for its turn.
fn pump() {
    APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return };
        let Some(w) = a.as_mut() else { return };
        while let Some(e) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
            w.event(e);
        }
        w.paint();
    });
}

impl Window {
    fn new() -> Result<Window> {
        unsafe {
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
            OleInitialize(None)?;
            allow_dark(None);
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            let hwnd = CreateWindowExW(Default::default(), CLASS, w!("Files"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, 980, 600, None, None, Some(module), None)?;
            allow_dark(Some(hwnd));
            // The dock tells it from the terminal by this.
            if let Ok(s) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
                let _ = s.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(ID));
            }
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let _ = SetWindowPos(hwnd, None, 0, 0, (980.0 * scale) as i32, (600.0 * scale) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED);
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);

            let gfx = Gfx::new()?;
            let c = &gfx.compositor;
            let target = gfx.target(hwnd)?;
            let root = c.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let (back, tint, page) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
            back.SetBrush(&c.CreateHostBackdropBrush()?)?;
            let (tint_brush, page_brush) = (c.CreateColorBrush()?, c.CreateColorBrush()?);
            tint.SetBrush(&tint_brush)?;
            page.SetBrush(&page_brush)?;
            let layer = Layer::new(&gfx)?;
            for v in [&back, &tint, &page, &layer.visual] {
                root.Children()?.InsertAtTop(v)?;
            }

            let view: IExplorerBrowser = CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER)?;
            let icons = Config::load().files_icons;
            view.SetOptions(EBO_NOBORDER | EBO_NOTRAVELLOG)?;
            let set = FOLDERSETTINGS { ViewMode: mode(icons).0 as u32, fFlags: (FWF_NOCLIENTEDGE.0 | if icons { FWF_NOCOLUMNHEADER.0 } else { 0 }) as u32 };
            view.Initialize(hwnd, &RECT { left: 200, top: 60, right: 700, bottom: 400 }, Some(&set))?;
            let ears: IExplorerBrowserEvents = Ears(hwnd.0 as isize).into();
            view.Advise(&ears)?;
            let mut w = Window {
                hwnd,
                gfx,
                theme: Theme::new(true, true, crate::views::ACCENTS[0]),
                dark: true,
                scale,
                layer,
                back,
                tint,
                tint_brush,
                page,
                page_brush,
                view,
                places: places(),
                scroll: 0.0,
                past: vec![],
                at: 0,
                here: String::new(),
                title: String::new(),
                crumbs: vec![],
                icons,
                count: (0, 0),
                query: String::new(),
                typing: false,
                found: false,
                active: true,
                hits: vec![],
                hover: None,
                pressed: None,
                tracking: false,
                dirty: true,
                _root: root,
                _target: target,
                _queue: queue,
            };
            w.read_theme();
            w.fit();
            SetTimer(Some(hwnd), COUNT, 500, None);
            Ok(w)
        }
    }

    fn read_theme(&mut self) {
        self.dark = registry(PERSONAL, w!("AppsUseLightTheme")) != Some(1);
        let clear = registry(PERSONAL, w!("EnableTransparency")) != Some(0);
        let c = Config::load();
        self.theme = Theme::of(&c, self.dark, clear);
        let _ = self.tint_brush.SetColor(self.theme.tint.ui());
        let _ = self.page_brush.SetColor(Rgba::hex(if self.dark { 0x191919 } else { 0xffffff }).ui());
        let on = BOOL(self.dark as i32);
        unsafe {
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
        }
        self.dirty = true;
    }

    fn client(&self) -> (f32, f32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right as f32 / self.scale, r.bottom as f32 / self.scale)
    }

    fn fit(&mut self) {
        self.scale = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0;
        let (w, h) = self.client();
        if w < 1.0 || h < 1.0 {
            return;
        }
        let px = |v: f32| (v * self.scale).round() as i32;
        unsafe {
            let _ = self.view.SetRect(None, RECT { left: px(SIDE), top: px(TOP), right: px(w), bottom: px(h - PATH) });
        }
        let v2 = |x: f32, y: f32| windows_numerics::Vector2 { X: x * self.scale, Y: y * self.scale };
        let _ = self.back.SetSize(v2(SIDE, h));
        let _ = self.tint.SetSize(v2(SIDE, h));
        let _ = self.page.SetSize(v2(w - SIDE, h));
        let _ = self.page.SetOffset(windows_numerics::Vector3 { X: px(SIDE) as f32, Y: 0.0, Z: 0.0 });
        self.dirty = true;
    }

    fn go(&mut self, path: &str) {
        self.found = false;
        let done = item(path).and_then(|i| unsafe { self.view.BrowseToObject(&i, SBSP_ABSOLUTE) });
        if done.is_err() {
            unsafe {
                let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONWARNING);
            }
        }
    }

    fn folder_view(&self) -> Option<IFolderView2> {
        unsafe { self.view.GetCurrentView().ok() }
    }

    /// The view is somewhere else now.
    fn went(&mut self, path: String) {
        if self.found && item(&path).is_ok_and(|i| unsafe { i.GetParent() }.is_ok()) && !path.contains("search") {
            // A folder that was found, and opened.
            self.found = false;
        }
        if self.found {
            self.title = format!("“{}”", self.query.trim());
            self.look();
            self.counted();
            self.dirty = true;
            return;
        }
        went(&mut self.past, &mut self.at, &path);
        self.crumbs.clear();
        let mut i = item(&path).ok();
        self.title = i.as_ref().and_then(|i| name(i, SIGDN_NORMALDISPLAY)).unwrap_or_else(|| "Files".into());
        while let Some(x) = i {
            if let (Some(n), Some(p)) = (name(&x, SIGDN_NORMALDISPLAY), name(&x, SIGDN_DESKTOPABSOLUTEPARSING)) {
                self.crumbs.insert(0, (n, p));
            }
            i = unsafe { x.GetParent() }.ok();
        }
        // Everything is on the desktop; nobody needs to be told.
        if self.crumbs.len() > 1 {
            self.crumbs.remove(0);
        }
        self.here = path;
        self.query.clear();
        self.typing = false;
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(self.title.as_str()));
        }
        self.look();
        self.counted();
        self.dirty = true;
    }

    /// Every folder in the way that was chosen here.
    fn look(&self) {
        if let Some(v) = self.folder_view() {
            unsafe {
                // Headings above icons are of no use.
                let _ = v.SetCurrentFolderFlags(FWF_NOCOLUMNHEADER.0 as u32, if self.icons { FWF_NOCOLUMNHEADER.0 as u32 } else { 0 });
                let _ = v.SetViewModeAndIconSize(mode(self.icons), if self.icons { 72 } else { 16 });
            }
        }
    }

    /// The path of what is selected, the first if there are more. Things that are no files have none.
    fn selected(&self) -> Option<String> {
        unsafe {
            let all = self.folder_view()?.GetSelection(false).ok()?;
            name(&all.GetItemAt(0).ok()?, SIGDN_FILESYSPATH)
        }
    }

    fn counted(&mut self) {
        if let Some(v) = self.folder_view() {
            let n = |w| unsafe { v.ItemCount(w) }.unwrap_or(0);
            let new = (n(SVGIO_ALLVIEW), n(SVGIO_SELECTION));
            self.dirty |= new != self.count;
            self.count = new;
        }
    }

    fn new_folder(&self) {
        // The same command as in the menu of an empty place; the new one can be named at once.
        let _ = (|| -> Result<()> {
            unsafe {
                let v: IShellView = self.view.GetCurrentView()?;
                let menu: IContextMenu = v.GetItemObject(SVGIO_BACKGROUND)?;
                let own = CreatePopupMenu()?;
                let _ = menu.QueryContextMenu(own, 0, 1, 0x7fff, CMF_NORMAL);
                let what = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: self.hwnd, lpVerb: s!("NewFolder"), nShow: SW_SHOWNORMAL.0, ..Default::default() };
                let done = menu.InvokeCommand(&what);
                let _ = DestroyMenu(own);
                done
            }
        })();
    }

    fn act(&mut self, h: Hit) {
        match h {
            Hit::Close => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Minimise => {
                if !crate::genie::ask(self.hwnd) {
                    crate::genie::minimise(self.hwnd);
                }
            }
            Hit::Zoom => unsafe {
                let _ = ShowWindowAsync(self.hwnd, if IsZoomed(self.hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::Back if self.found => self.end_search(),
            Hit::Back | Hit::Forward => {
                let to = if h == Hit::Back { self.at.checked_sub(1) } else { Some(self.at + 1) };
                if let Some(p) = to.and_then(|t| self.past.get(t).cloned()) {
                    self.at = to.unwrap_or(0);
                    self.go(&p);
                }
            }
            Hit::Icons | Hit::List => {
                self.icons = h == Hit::Icons;
                self.look();
                let mut c = Config::load();
                c.files_icons = self.icons;
                c.save();
            }
            Hit::NewFolder => self.new_folder(),
            Hit::Search => {
                self.typing = true;
                unsafe {
                    let _ = SetFocus(Some(self.hwnd));
                }
            }
            Hit::Clear => self.end_search(),
            Hit::Place(i) => {
                if let Some(p) = self.places.get(i).map(|p| p.path.clone()) {
                    self.go(&p);
                }
            }
            Hit::Crumb(i) => {
                if let Some(p) = self.crumbs.get(i).map(|c| c.1.clone()) {
                    self.go(&p);
                }
            }
            Hit::Nothing => {}
        }
        self.dirty = true;
    }

    fn end_search(&mut self) {
        self.query.clear();
        self.typing = false;
        if self.found {
            let here = self.here.clone();
            self.go(&here);
        }
        self.give_keys();
    }

    /// The keyboard to the files.
    fn give_keys(&self) {
        unsafe {
            if let Ok(v) = self.view.GetCurrentView::<IShellView>() {
                let _ = v.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32);
            }
        }
    }

    fn under(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| h.1.clone())
    }

    fn event(&mut self, e: Ev) {
        match e {
            Ev::Move(x, y) => {
                if !self.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    self.tracking = unsafe { TrackMouseEvent(&mut t) }.is_ok();
                }
                let to = self.under(x, y);
                self.dirty |= to != self.hover;
                self.hover = to;
            }
            Ev::Leave => {
                (self.tracking, self.hover) = (false, None);
                self.dirty = true;
            }
            Ev::Down(x, y) => self.pressed = self.under(x, y),
            Ev::Up(x, y) => {
                if let Some(h) = self.pressed.take().filter(|p| self.under(x, y).as_ref() == Some(p)) {
                    self.act(h);
                }
            }
            Ev::Wheel(d) => {
                let all = TOP + 10.0 + self.places.iter().map(|p| LINE + if p.group.is_some() { 26.0 } else { 0.0 }).sum::<f32>();
                self.scroll = (self.scroll - d * 60.0).clamp(0.0, (all - self.client().1).max(0.0));
                self.dirty = true;
            }
            Ev::Char(c) if self.typing => {
                match c {
                    '\u{8}' => drop(self.query.pop()),
                    c if !c.is_control() => self.query.push(c),
                    _ => {}
                }
                self.dirty = true;
            }
            Ev::Key(VK_RETURN) if self.typing => {
                let words = self.query.trim().to_string();
                if !words.is_empty() {
                    self.found = true;
                    if search(&words, &self.here).and_then(|i| unsafe { self.view.BrowseToObject(&i, SBSP_ABSOLUTE) }).is_err() {
                        self.found = false;
                    }
                    self.typing = false;
                    self.give_keys();
                }
            }
            Ev::Key(VK_ESCAPE) if self.typing => self.end_search(),
            Ev::Char(_) | Ev::Key(_) => {}
            Ev::Command(h) => self.act(h),
            Ev::Up1 => {
                if let Some(p) = self.crumbs.len().checked_sub(2).map(|i| self.crumbs[i].1.clone()) {
                    self.go(&p);
                }
            }
            Ev::Size => self.fit(),
            Ev::Focus(on) => {
                self.active = on;
                self.dirty = true;
                // Windows gives them to the frame, where Space and the arrows do nothing.
                if on && !self.typing {
                    self.give_keys();
                }
            }
            Ev::Theme => self.read_theme(),
            Ev::Went(p) => self.went(p),
            Ev::Failed => self.dirty = true,
            Ev::Count => {
                if self.active {
                    self.counted();
                }
            }
        }
    }

    fn paint(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let (w, h) = self.client();
        if w < 1.0 || h < 1.0 {
            return;
        }
        let gfx = self.gfx.clone();
        let Ok(new) = Layer::new(&gfx) else { return };
        // The layer is lent to itself: the picture reads everything else.
        let mut layer = std::mem::replace(&mut self.layer, new);
        let mut hits = vec![];
        let _ = layer.paint(&gfx, (w, h), self.scale, |p| self.draw(p, w, h, &mut hits));
        self.layer = layer;
        self.hits = hits;
    }

    fn draw(&self, p: &Painter, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let ink = t.text.a(if self.active { 1.0 } else { 0.55 });
        // ── sidebar
        let mut y = TOP + 2.0 - self.scroll;
        let now = self.past.get(self.at).map(|s| s.to_lowercase()).unwrap_or_default();
        for (i, e) in self.places.iter().enumerate() {
            let seen = |y: f32| y > TOP - 14.0;
            if let Some(g) = e.group {
                y += if i > 0 { 8.0 } else { 0.0 };
                if seen(y) {
                    p.text(g, rect(18.0, y, SIDE - 30.0, 18.0), 11.0, 600, Left, t.text.a(0.45));
                }
                y += 20.0;
            }
            let r = rect(10.0, y, SIDE - 20.0, LINE - 2.0);
            y += LINE;
            if !seen(r.y) {
                continue;
            }
            let on = e.path.to_lowercase() == now || (e.path.starts_with("shell:") && e.name == self.title);
            let hot = self.hover == Some(Hit::Place(i));
            if on || hot {
                p.fill(r, 6.0, t.text.a(if on { 0.14 } else { 0.06 }));
            }
            p.symbol(e.symbol, rect(r.x + 6.0, r.y, 22.0, r.h), 14.0, t.accent);
            p.text(&e.name, rect(r.x + 34.0, r.y, r.w - 38.0, r.h), 13.0, 400, Left, ink);
            hits.push((r, Hit::Place(i)));
        }
        // ── the three buttons
        let near = matches!(self.hover, Some(Hit::Close | Hit::Minimise | Hit::Zoom));
        for (i, (c, a)) in [(0xff5f57, Hit::Close), (0xfebc2e, Hit::Minimise), (0x28c840, Hit::Zoom)].into_iter().enumerate() {
            let r = rect(18.0 + 20.0 * i as f32, TOP / 2.0 - 6.0, 12.0, 12.0);
            p.fill(r, 6.0, if self.active || near { Rgba::hex(c) } else { t.text.a(0.22) });
            if near {
                let (dark, (x, y)) = (Rgba::hex(0).a(0.6), r.mid());
                if a == Hit::Close {
                    p.symbol(0xE8BB, r, 6.0, dark);
                } else {
                    p.fill(rect(x - 3.5, y - 0.6, 7.0, 1.2), 0.0, dark);
                    if a == Hit::Zoom {
                        p.fill(rect(x - 0.6, y - 3.5, 1.2, 7.0), 0.0, dark);
                    }
                }
            }
            hits.push((rect(r.x - 4.0, 8.0, 20.0, TOP - 16.0), a));
        }
        p.fill(rect(SIDE - 1.0, 0.0, 1.0, h), 0.0, Rgba::hex(0).a(if self.dark { 0.45 } else { 0.12 }));
        // ── toolbar
        let mut tool = |x: f32, code: u32, can: bool, on: bool, a: Hit| {
            let r = rect(x, TOP / 2.0 - 14.0, 32.0, 28.0);
            if on || can && self.hover.as_ref() == Some(&a) {
                p.fill(r, 6.0, t.text.a(if on { 0.14 } else { 0.08 }));
            }
            p.symbol(code, r, 14.0, if can { ink } else { t.text.a(0.25) });
            hits.push((r, if can { a } else { Hit::Nothing }));
        };
        let x = SIDE + 12.0;
        tool(x, 0xE76B, self.at > 0 || self.found, false, Hit::Back);
        tool(x + 34.0, 0xE76C, self.at + 1 < self.past.len(), false, Hit::Forward);
        let field = (w * 0.22).clamp(130.0, 220.0);
        let end = w - 14.0 - field - 10.0;
        tool(end - 34.0, 0xE8F4, true, false, Hit::NewFolder);
        tool(end - 84.0, 0xE8FD, true, !self.icons, Hit::List);
        tool(end - 118.0, 0xF0E2, true, self.icons, Hit::Icons);
        p.text(&self.title, rect(x + 78.0, 0.0, (end - 130.0 - x - 78.0).max(0.0), TOP), 15.0, 600, Left, ink);
        // ── search
        let r = rect(w - 14.0 - field, TOP / 2.0 - 14.0, field, 28.0);
        p.fill(r, 7.0, t.text.a(0.07));
        if self.typing {
            p.stroke(r, 7.0, t.accent.a(0.8), 1.6);
        }
        p.symbol(0xE721, rect(r.x + 4.0, r.y, 24.0, r.h), 12.0, t.text.a(0.6));
        let words = rect(r.x + 30.0, r.y, r.w - 56.0, r.h);
        if self.query.is_empty() && !self.typing {
            p.text("Search", words, 13.0, 400, Left, t.text.a(0.45));
        } else {
            let long = p.width(&self.query, 13.0, 400);
            p.text(&self.query, words, 13.0, 400, if long > words.w { Right } else { Left }, t.text);
            if self.typing {
                p.fill(rect((words.x + long + 1.0).min(words.right()), r.y + 6.0, 1.4, 16.0), 0.0, t.accent);
            }
        }
        hits.push((r, Hit::Search));
        if !self.query.is_empty() {
            let c = rect(r.right() - 25.0, r.y + 4.0, 20.0, 20.0);
            p.symbol(0xE8BB, c, 8.0, t.text.a(0.7));
            hits.push((c, Hit::Clear));
        }
        // ── path
        let y = h - PATH;
        p.fill(rect(SIDE, y, w - SIDE, 1.0), 0.0, t.text.a(0.08));
        let count = match self.count {
            (1, 0) => "1 item".to_string(),
            (n, 0) => format!("{n} items"),
            (n, s) => format!("{s} of {n} selected"),
        };
        let cw = p.width(&count, 12.0, 400) + 2.0;
        p.text(&count, rect(w - 14.0 - cw, y, cw, PATH), 12.0, 400, Left, t.text.a(0.55));
        // If there is no room for all, the last ones count.
        let room = w - 14.0 - cw - 20.0 - SIDE - 12.0;
        let wide: Vec<f32> = self.crumbs.iter().map(|c| p.width(&c.0, 12.0, 400) + 12.0).collect();
        let mut first = 0;
        while first + 1 < wide.len() && wide[first..].iter().map(|w| w + 12.0).sum::<f32>() > room {
            first += 1;
        }
        let mut x = SIDE + 10.0;
        for (i, c) in self.crumbs.iter().enumerate().skip(first) {
            let r = rect(x, y + 4.0, wide[i].min(room.max(20.0)), PATH - 7.0);
            if self.hover == Some(Hit::Crumb(i)) {
                p.fill(r, 5.0, t.text.a(0.08));
            }
            let last = i + 1 == self.crumbs.len();
            p.text(&c.0, r, 12.0, 400, Center, t.text.a(if last { 0.9 } else { 0.6 }));
            hits.push((r, Hit::Crumb(i)));
            x += r.w;
            if !last {
                p.symbol(0xE76C, rect(x, y, 12.0, PATH), 7.0, t.text.a(0.4));
                x += 12.0;
            }
        }
    }
}

fn mode(icons: bool) -> FOLDERVIEWMODE {
    if icons { FVM_ICON } else { FVM_DETAILS }
}

/// Space shows what is in the selected file, space or Esc ends that. True: it was meant for us.
fn peek_key(m: &MSG, own: HWND) -> bool {
    let k = VIRTUAL_KEY(m.wParam.0 as u16);
    if m.message != WM_KEYDOWN || ![VK_SPACE, VK_ESCAPE].contains(&k) || m.hwnd == own {
        return false;
    }
    let held = [VK_CONTROL, VK_SHIFT, VK_MENU].iter().any(|k| unsafe { GetKeyState(k.0 as i32) } < 0);
    // A name is being typed.
    let mut class = [0u16; 16];
    let n = unsafe { GetClassNameW(m.hwnd, &mut class) } as usize;
    if held || String::from_utf16_lossy(&class[..n]).eq_ignore_ascii_case("edit") {
        return false;
    }
    if crate::peek::shown() {
        // Not again and again while the key is held.
        if m.lParam.0 >> 30 & 1 == 0 {
            crate::peek::close();
        }
        return true;
    }
    k == VK_SPACE && peek()
}

/// Shows what is selected now. False: nothing is.
fn peek() -> bool {
    APP.with(|a| {
        let Ok(a) = a.try_borrow() else { return false };
        let Some((w, path)) = a.as_ref().and_then(|w| Some((w, w.selected()?))) else { return false };
        crate::peek::show(&w.gfx, w.hwnd, Theme::of(&Config::load(), w.dark, false), w.dark, path);
        true
    })
}

/// Keys that are ours wherever the keyboard is. True: it was one.
fn shortcut(m: &MSG) -> bool {
    if ![WM_KEYDOWN, WM_SYSKEYDOWN].contains(&m.message) {
        return false;
    }
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    let (ctrl, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
    let e = match (VIRTUAL_KEY(m.wParam.0 as u16), ctrl, shift, alt) {
        (VK_F, true, false, false) => Ev::Command(Hit::Search),
        (VK_W, true, false, false) => Ev::Command(Hit::Close),
        (VK_1, true, false, false) => Ev::Command(Hit::Icons),
        (VK_2, true, false, false) => Ev::Command(Hit::List),
        (VK_LEFT, false, false, true) => Ev::Command(Hit::Back),
        (VK_RIGHT, false, false, true) => Ev::Command(Hit::Forward),
        (VK_UP, false, false, true) => Ev::Up1,
        (VK_N, true, true, false) => Ev::Command(Hit::NewFolder),
        (VK_N, true, false, false) => {
            new_window();
            return true;
        }
        _ => return false,
    };
    push(e);
    pump();
    true
}

fn new_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--files").spawn();
    }
}

/// `path`: what to show first; the home folder if nothing is said.
pub fn main(path: Option<&str>) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Glide.Files"));
        let w = match Window::new() {
            Ok(w) => w,
            Err(e) => {
                MessageBoxW(None, &HSTRING::from(format!("The file window could not start: {e}")), w!("Files"), MB_ICONERROR);
                return;
            }
        };
        let (h, view) = (w.hwnd, w.view.clone());
        APP.with(|a| *a.borrow_mut() = Some(w));
        let first = path.map(String::from).or_else(|| std::env::var("USERPROFILE").ok()).unwrap_or_else(|| RECENT.into());
        APP.with(|a| {
            if let Some(w) = a.borrow_mut().as_mut() {
                w.go(&first);
            }
        });
        pump();
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(h);
        APP.with(|a| {
            if let Ok(a) = a.try_borrow() {
                a.iter().for_each(|w| w.give_keys());
            }
        });
        let keys: Option<IInputObject> = view.cast().ok();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if peek_key(&m, h) || shortcut(&m) {
                continue;
            }
            // Copy, paste, rename and so on, unless something is typed into the search field.
            let key = (WM_KEYFIRST..=WM_KEYLAST).contains(&m.message);
            if key && m.hwnd != h && keys.as_ref().is_some_and(|k| (Interface::vtable(k).TranslateAcceleratorIO)(Interface::as_raw(k), &m) == S_OK) {
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            // The preview goes along with the arrows and the mouse.
            if crate::peek::shown() && [WM_KEYDOWN, WM_KEYUP, WM_LBUTTONUP, WM_TIMER].contains(&m.message) {
                peek();
            }
        }
        crate::peek::close();
        let _ = view.Destroy();
        // Taken apart by the end of the process: what it is made of is in the hands of Windows by then,
        // and to let go of it that late ended in a crash.
        std::mem::forget(APP.with(|a| a.borrow_mut().take()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn back_and_forward() {
        let (mut past, mut at) = (vec![], 0);
        for p in ["a", "b", "c"] {
            went(&mut past, &mut at, p);
        }
        assert_eq!((past.len(), at), (3, 2));
        // Back to b: the view says it is there, and c is still ahead.
        at = 1;
        went(&mut past, &mut at, "b");
        assert_eq!((past.len(), at), (3, 1));
        // From there somewhere else: c is forgotten.
        went(&mut past, &mut at, "d");
        assert_eq!((past, at), (vec!["a".to_string(), "b".into(), "d".into()], 2));
    }
}
