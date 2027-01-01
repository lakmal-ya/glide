//! The menus of the program in front, for the menu bar.
//!
//! Older programs have menus that Windows can read and that take a command. The others draw
//! their own and tell nobody; for the ones known here there is a table, and choosing something
//! presses its keys. Only combinations are in the tables, never a plain letter: should a program
//! not listen, nothing gets typed into somebody's text.
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Keys(String),
    /// Of a real menu.
    Command(u32),
    /// Minimise, maximise and so on.
    System(u32),
    /// All windows of the program.
    Windows,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: String,
    pub keys: String,
    pub checked: bool,
    /// `None` and no `sub`: it cannot be chosen now.
    pub run: Option<Do>,
    pub sub: Vec<Option<Line>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub name: String,
    /// `None` is a rule.
    pub lines: Vec<Option<Line>>,
    /// The real one, to be read again before it is shown.
    real: isize,
}

const EDIT: &str = "Edit|Undo=Ctrl+Z|Redo=Ctrl+Y|-|Cut=Ctrl+X|Copy=Ctrl+C|Paste=Ctrl+V|-|Select All=Ctrl+A|Find…=Ctrl+F";

const CODE: &[&str] = &[
    "File|New Text File=Ctrl+N|New Window=Ctrl+Shift+N|-|Open File…=Ctrl+O|Open Folder…=Ctrl+K Ctrl+O|Open Recent…=Ctrl+R|-|Save=Ctrl+S|Save As…=Ctrl+Shift+S|-|Settings=Ctrl+,|Keyboard Shortcuts=Ctrl+K Ctrl+S|Colour Theme=Ctrl+K Ctrl+T|-|Close Editor=Ctrl+F4|Close Window=Alt+F4",
    "Edit|Undo=Ctrl+Z|Redo=Ctrl+Y|-|Cut=Ctrl+X|Copy=Ctrl+C|Paste=Ctrl+V|-|Find=Ctrl+F|Replace=Ctrl+H|-|Find in Files=Ctrl+Shift+F|Replace in Files=Ctrl+Shift+H|-|Toggle Line Comment=Ctrl+/|Toggle Block Comment=Shift+Alt+A",
    "Selection|Select All=Ctrl+A|Expand Selection=Shift+Alt+Right|Shrink Selection=Shift+Alt+Left|-|Copy Line Up=Shift+Alt+Up|Copy Line Down=Shift+Alt+Down|Move Line Up=Alt+Up|Move Line Down=Alt+Down|-|Add Cursor Above=Ctrl+Alt+Up|Add Cursor Below=Ctrl+Alt+Down|Add Cursors to Line Ends=Shift+Alt+I|Add Next Occurrence=Ctrl+D|Select All Occurrences=Ctrl+Shift+L",
    "View|Command Palette…=Ctrl+Shift+P|-|Appearance>Full Screen=F11;Primary Side Bar=Ctrl+B;Secondary Side Bar=Ctrl+Alt+B;Panel=Ctrl+J;Zoom In=Ctrl+=;Zoom Out=Ctrl+-|Split Editor=Ctrl+\\|-|Explorer=Ctrl+Shift+E|Search=Ctrl+Shift+F|Source Control=Ctrl+Shift+G|Run=Ctrl+Shift+D|Extensions=Ctrl+Shift+X|-|Problems=Ctrl+Shift+M|Output=Ctrl+Shift+U|Debug Console=Ctrl+Shift+Y|Terminal=Ctrl+`|-|Word Wrap=Alt+Z",
    "Go|Back=Alt+Left|Forward=Alt+Right|Last Edit Location=Ctrl+K Ctrl+Q|-|Go to File…=Ctrl+P|Go to Symbol in Workspace…=Ctrl+T|-|Go to Symbol in Editor…=Ctrl+Shift+O|Go to Definition=F12|Go to Implementations=Ctrl+F12|Go to References=Shift+F12|-|Go to Line/Column…=Ctrl+G|Go to Bracket=Ctrl+Shift+\\|-|Next Problem=F8|Previous Problem=Shift+F8",
    "Run|Start Debugging=F5|Run Without Debugging=Ctrl+F5|Stop Debugging=Shift+F5|Restart Debugging=Ctrl+Shift+F5|-|Step Over=F10|Step Into=F11|Step Out=Shift+F11|-|Toggle Breakpoint=F9",
    "Terminal|New Terminal=Ctrl+Shift+`|Split Terminal=Ctrl+Shift+5|-|Run Build Task…=Ctrl+Shift+B",
];

const FIREFOX: &[&str] = &[
    "File|New Tab=Ctrl+T|New Window=Ctrl+N|New Private Window=Ctrl+Shift+P|-|Open File…=Ctrl+O|Save Page As…=Ctrl+S|Print…=Ctrl+P|-|Close Tab=Ctrl+W|Close Window=Ctrl+Shift+W",
    EDIT,
    "View|Reload=Ctrl+R|-|Zoom In=Ctrl+=|Zoom Out=Ctrl+-|Actual Size=Ctrl+0|-|Full Screen=F11|Developer Tools=Ctrl+Shift+I",
    "History|Back=Alt+Left|Forward=Alt+Right|Home=Alt+Home|-|Show History=Ctrl+H|Reopen Closed Tab=Ctrl+Shift+T",
    "Bookmarks|Bookmark This Page…=Ctrl+D|Show Bookmarks=Ctrl+B",
    "Tools|Downloads=Ctrl+Shift+Y|Add-ons=Ctrl+Shift+A",
];

const CHROME: &[&str] = &[
    "File|New Tab=Ctrl+T|New Window=Ctrl+N|New Private Window=Ctrl+Shift+N|-|Open File…=Ctrl+O|Save Page As…=Ctrl+S|Print…=Ctrl+P|-|Close Tab=Ctrl+W|Close Window=Ctrl+Shift+W",
    EDIT,
    "View|Reload=Ctrl+R|-|Zoom In=Ctrl+=|Zoom Out=Ctrl+-|Actual Size=Ctrl+0|-|Full Screen=F11|Developer Tools=Ctrl+Shift+I",
    "History|Back=Alt+Left|Forward=Alt+Right|Home=Alt+Home|-|Show History=Ctrl+H|Reopen Closed Tab=Ctrl+Shift+T",
    "Bookmarks|Bookmark This Page…=Ctrl+D|Show Bookmarks=Ctrl+Shift+O",
    "Tools|Downloads=Ctrl+J",
];

const EXPLORER: &[&str] = &[
    "File|New Window=Ctrl+N|New Tab=Ctrl+T|New Folder=Ctrl+Shift+N|-|Rename=F2|Properties=Alt+Enter|-|Close Tab=Ctrl+W",
    EDIT,
    "View|Icons=Ctrl+Shift+2|List=Ctrl+Shift+6|-|Refresh=F5|Full Screen=F11",
    "Go|Back=Alt+Left|Forward=Alt+Right|Enclosing Folder=Alt+Up",
];

const FILES: &[&str] = &[
    "File|New Window=Ctrl+N|New Folder=Ctrl+Shift+N|-|Rename=F2|Properties=Alt+Enter|-|Close Window=Ctrl+W",
    EDIT,
    "View|as Icons=Ctrl+1|as List=Ctrl+2|-|Refresh=F5",
    "Go|Back=Alt+Left|Forward=Alt+Right|Enclosing Folder=Alt+Up",
];

const TASKS: &[&str] = &[
    "File|Close Window=Ctrl+W",
    "View|Processes=Ctrl+1|History=Ctrl+2|Files in Use=Ctrl+3|Apps=Ctrl+4|-|Search=Ctrl+F",
];

const TERMINAL: &[&str] = &[
    "Shell|New Tab=Ctrl+Shift+T|New Window=Ctrl+Shift+N|-|Close Tab=Ctrl+Shift+W",
    "Edit|Copy=Ctrl+Shift+C|Paste=Ctrl+Shift+V|-|Clear=Alt+K",
    "View|Bigger=Ctrl+=|Smaller=Ctrl+-|Default Size=Ctrl+0|-|Next Tab=Ctrl+Tab",
];

/// Ctrl+C and Ctrl+Z would end or stop what runs in it.
const WINDOWS_TERMINAL: &[&str] = &[
    "Shell|New Tab=Ctrl+Shift+T|New Window=Ctrl+Shift+N|-|Close Tab=Ctrl+Shift+W|Close Window=Alt+F4",
    "Edit|Copy=Ctrl+Shift+C|Paste=Ctrl+Shift+V|-|Select All=Ctrl+Shift+A|Find…=Ctrl+Shift+F",
    "View|Bigger=Ctrl+=|Smaller=Ctrl+-|Default Size=Ctrl+0|-|Next Tab=Ctrl+Tab|Full Screen=F11",
];

const OTHER: &[&str] = &["File|Close Window=Alt+F4", EDIT];

fn line(name: &str, keys: &str) -> Line {
    Line { name: name.into(), keys: keys.into(), checked: false, run: Some(Do::Keys(keys.into())), sub: vec![] }
}

fn table(t: &str) -> Menu {
    let mut parts = t.split('|');
    let name = parts.next().unwrap_or_default().to_string();
    let one = |s: &str| s.split_once('=').map(|(n, k)| line(n, k));
    let lines = parts
        .map(|s| match s.split_once('>') {
            Some((n, sub)) => Some(Line { name: n.into(), keys: String::new(), checked: false, run: None, sub: sub.split(';').map(one).collect() }),
            None => one(s),
        })
        .collect();
    Menu { name, lines, real: 0 }
}

fn window_menu() -> Menu {
    let l = |n: &str, d: Do, k: &str| Some(Line { name: n.into(), keys: k.into(), checked: false, run: Some(d), sub: vec![] });
    let lines = vec![
        l("Minimise", Do::System(SC_MINIMIZE), ""),
        l("Maximise", Do::System(SC_MAXIMIZE), ""),
        l("Normal Size", Do::System(SC_RESTORE), ""),
        None,
        l("Left Half", Do::Keys("Win+Left".into()), "Win+Left"),
        l("Right Half", Do::Keys("Win+Right".into()), "Win+Right"),
        None,
        l("Show All Windows", Do::Windows, ""),
    ];
    Menu { name: "Window".into(), lines, real: 0 }
}

/// "&Save\tCtrl+S" is a name with an underlined letter and its keys.
fn label(s: &str) -> (String, String) {
    let (n, k) = s.split_once('\t').unwrap_or((s, ""));
    (n.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&"), k.trim().into())
}

fn read(m: HMENU, deep: u8) -> Vec<Option<Line>> {
    let mut out = vec![];
    for i in 0..unsafe { GetMenuItemCount(Some(m)) }.clamp(0, 60) as u32 {
        let mut text = [0u16; 200];
        let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING, dwTypeData: PWSTR(text.as_mut_ptr()), cch: 200, ..Default::default() };
        if unsafe { GetMenuItemInfoW(m, i, true, &mut info) }.is_err() {
            continue;
        }
        let (name, keys) = label(&String::from_utf16_lossy(&text[..(info.cch as usize).min(200)]));
        if info.fType.contains(MFT_SEPARATOR) {
            if out.last().is_some_and(|l: &Option<Line>| l.is_some()) {
                out.push(None);
            }
        } else if !name.trim().is_empty() {
            let can = info.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) == 0;
            let sub = if !info.hSubMenu.is_invalid() && deep > 0 { read(info.hSubMenu, deep - 1) } else { vec![] };
            let run = (can && info.hSubMenu.is_invalid()).then_some(Do::Command(info.wID));
            out.push(Some(Line { name, keys, checked: info.fState.contains(MFS_CHECKED), run, sub }));
        }
    }
    if out.last().is_some_and(|l| l.is_none()) {
        out.pop();
    }
    out
}

fn real(h: HWND) -> Vec<Menu> {
    let m = unsafe { GetMenu(h) };
    if m.is_invalid() {
        return vec![];
    }
    read(m, 2).into_iter().flatten().filter(|l| !l.sub.is_empty()).enumerate().map(|(i, l)| Menu { name: l.name, lines: l.sub, real: i as isize + 1 }).collect()
}

/// The menus of a program that has none Windows knows of.
fn known(exe: &str, class: &str) -> &'static [&'static str] {
    match exe {
        _ if class == "GlideFiles" => FILES,
        _ if class == "GlideTerminal" => TERMINAL,
        _ if class == "GlideTasks" => TASKS,
        "code.exe" | "code - insiders.exe" | "vscodium.exe" | "cursor.exe" | "windsurf.exe" => CODE,
        "windowsterminal.exe" => WINDOWS_TERMINAL,
        "firefox.exe" => FIREFOX,
        "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe" => CHROME,
        "explorer.exe" if class == "CabinetWClass" => EXPLORER,
        _ => OTHER,
    }
}

/// `exe`: the file name of the program in small letters; `class`: of its window.
pub fn of(h: HWND, exe: &str, class: &str) -> Vec<Menu> {
    let mut all = real(h);
    if all.len() < 2 {
        all = known(exe, class).iter().map(|t| table(t)).collect();
    }
    all.truncate(12);
    if !all.iter().any(|m| m.name == "Window") {
        // Help stays the last one.
        let at = all.iter().position(|m| m.name == "Help" || m.name == "?").unwrap_or(all.len());
        all.insert(at, window_menu());
    }
    all
}

/// What can be chosen changes; ask the program to bring its menu up to date, and read it again.
pub fn again(h: HWND, m: &mut Menu) {
    if m.real == 0 {
        return;
    }
    unsafe {
        let bar = GetMenu(h);
        let at = (0..GetMenuItemCount(Some(bar))).filter(|i| !GetSubMenu(bar, *i).is_invalid()).nth(m.real as usize - 1);
        let Some(at) = at else { return };
        let sub = GetSubMenu(bar, at);
        SendMessageTimeoutW(h, WM_INITMENUPOPUP, WPARAM(sub.0 as usize), LPARAM(at as isize), SMTO_ABORTIFHUNG, 100, None);
        let lines = read(sub, 1);
        if !lines.is_empty() {
            m.lines = lines;
        }
    }
}

fn key(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name {
        "Ctrl" => VK_CONTROL,
        "Shift" => VK_SHIFT,
        "Alt" => VK_MENU,
        "Win" => VK_LWIN,
        "Left" => VK_LEFT,
        "Right" => VK_RIGHT,
        "Up" => VK_UP,
        "Down" => VK_DOWN,
        "Home" => VK_HOME,
        "Tab" => VK_TAB,
        "Enter" => VK_RETURN,
        "`" => VK_OEM_3,
        "=" => VK_OEM_PLUS,
        "-" => VK_OEM_MINUS,
        "," => VK_OEM_COMMA,
        "/" => VK_OEM_2,
        "\\" => VK_OEM_5,
        n if n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric() => VIRTUAL_KEY(n.as_bytes()[0].to_ascii_uppercase() as u16),
        n => VIRTUAL_KEY(VK_F1.0 + n.strip_prefix('F')?.parse::<u16>().ok().filter(|n| (1..=12).contains(n))? - 1),
    })
}

/// "Ctrl+K Ctrl+O": one after the other. `None` if there is a key nobody knows.
fn strokes(s: &str) -> Option<Vec<Vec<VIRTUAL_KEY>>> {
    s.split(' ').map(|c| c.split('+').map(key).collect()).collect()
}

fn send(keys: &[VIRTUAL_KEY]) {
    let one = |k: &VIRTUAL_KEY, up: bool| {
        let far = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_LWIN].contains(k);
        let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) } | if far { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        let scan = unsafe { MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: *k, wScan: scan, dwFlags: flags, dwExtraInfo: crate::keys::OURS, ..Default::default() } } }
    };
    let all: Vec<INPUT> = keys.iter().map(|k| one(k, false)).chain(keys.iter().rev().map(|k| one(k, true))).collect();
    unsafe {
        SendInput(&all, size_of::<INPUT>() as i32);
    }
}

pub fn run(h: isize, what: Do) {
    let w = HWND(h as _);
    unsafe {
        match what {
            Do::Command(id) => drop(PostMessageW(Some(w), WM_COMMAND, WPARAM(id as usize), LPARAM(0))),
            Do::System(SC_MINIMIZE) if crate::genie::ask(w) => {}
            Do::System(c) => drop(PostMessageW(Some(w), WM_SYSCOMMAND, WPARAM(c as usize), LPARAM(0))),
            Do::Keys(k) => {
                let Some(all) = strokes(&k) else { return };
                std::thread::spawn(move || {
                    let w = HWND(h as _);
                    // The keyboard is on its way back to the window. If it does not arrive, the
                    // keys would go to somebody else, so then there are none.
                    for _ in 0..40 {
                        if GetForegroundWindow() == w {
                            std::thread::sleep(Duration::from_millis(40));
                            for (i, s) in all.iter().enumerate() {
                                if i > 0 {
                                    std::thread::sleep(Duration::from_millis(60));
                                }
                                if GetForegroundWindow() == w {
                                    send(s);
                                }
                            }
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                });
            }
            Do::Windows => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all() -> Vec<Menu> {
        [CODE, FIREFOX, CHROME, EXPLORER, FILES, TASKS, TERMINAL, WINDOWS_TERMINAL, OTHER].iter().flat_map(|t| t.iter().map(|m| table(m))).collect()
    }
    #[test]
    fn every_line_has_keys_that_type_nothing() {
        let safe = |k: &VIRTUAL_KEY| [VK_CONTROL, VK_MENU, VK_LWIN].contains(k) || (VK_F1.0..=VK_F12.0).contains(&k.0);
        for m in all() {
            assert!(!m.name.is_empty() && m.lines.len() > 0);
            for l in m.lines.iter().flatten().flat_map(|l| if l.sub.is_empty() { vec![l.clone()] } else { l.sub.iter().flatten().cloned().collect() }) {
                let Some(Do::Keys(k)) = &l.run else { panic!("{} does nothing", l.name) };
                let s = strokes(k).unwrap_or_else(|| panic!("{}: {k}", l.name));
                assert!(s.iter().all(|s| s.iter().any(safe)), "{} would type something", l.name);
            }
        }
    }
    /// 2026-12: Copy in the menu of the terminal sent Ctrl+C, which ends what runs in it.
    #[test]
    fn a_terminal_gets_no_key_that_ends_its_program() {
        for t in [known("windowsterminal.exe", "CASCADIA_HOSTING_WINDOW_CLASS"), known("glide.exe", "GlideTerminal")] {
            let lines: Vec<Line> = t.iter().flat_map(|m| table(m).lines).flatten().collect();
            assert!(["Copy", "Paste"].iter().all(|n| lines.iter().any(|l| l.name == *n)));
            for l in lines {
                assert!(!["Ctrl+C", "Ctrl+Z", "Ctrl+D", "Ctrl+S", "Ctrl+X", "Ctrl+\\", "Ctrl+W", "Ctrl+A", "Ctrl+V"].contains(&l.keys.as_str()), "{}: {}", l.name, l.keys);
            }
        }
    }
    #[test]
    fn each_program_gets_its_own_menus() {
        for (exe, class, first) in [("code.exe", "", CODE), ("firefox.exe", "", FIREFOX), ("msedge.exe", "", CHROME), ("explorer.exe", "CabinetWClass", EXPLORER), ("explorer.exe", "Progman", OTHER), ("glide.exe", "GlideFiles", FILES), ("glide.exe", "GlideTasks", TASKS), ("game.exe", "", OTHER)] {
            assert_eq!(known(exe, class), first, "{exe}");
        }
    }
    #[test]
    fn rules_and_submenus() {
        let m = table("View|A=Ctrl+A|-|More>B=F1;C=Ctrl+-");
        assert_eq!((m.name.as_str(), m.lines.len()), ("View", 3));
        assert!(m.lines[1].is_none());
        let more = m.lines[2].as_ref().unwrap();
        assert_eq!(more.sub[1].as_ref().unwrap().run, Some(Do::Keys("Ctrl+-".into())));
    }
    #[test]
    fn labels_of_real_menus() {
        assert_eq!(label("&Save\tCtrl+S"), ("Save".into(), "Ctrl+S".into()));
        assert_eq!(label("Find && &Replace"), ("Find & Replace".into(), String::new()));
    }
}
