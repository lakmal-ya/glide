//! Hiding the Windows taskbar, and making sure it always comes back.
//!
//! What it was like is written down before it is touched. While `taskbar.txt` exists there is
//! something to put back: by us on the way out, by the guard process if we die, or by the next
//! start or `glide --restore` if both do.
use crate::config;
use std::os::windows::process::CommandExt;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn file() -> std::path::PathBuf {
    config::dir().join("taskbar.txt")
}

/// The original state and the process that hid it.
fn note() -> Option<(u32, u32)> {
    parse(&std::fs::read_to_string(file()).ok()?)
}

fn parse(text: &str) -> Option<(u32, u32)> {
    let mut l = text.lines().map(|l| l.trim().parse().ok());
    Some((l.next()??, l.next()??))
}

pub fn main_window() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok() }
}

fn windows() -> Vec<HWND> {
    let mut all: Vec<HWND> = main_window().into_iter().collect();
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), None) } {
        all.push(h);
        last = Some(h);
    }
    all
}

fn data() -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: main_window().unwrap_or_default(), ..Default::default() }
}

fn set_state(state: u32) {
    let mut d = data();
    d.lParam = LPARAM(state as isize);
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
}

pub fn hide() -> bool {
    if main_window().is_none() {
        return false;
    }
    // A note left by a copy that died has the true state; ours would say "hidden".
    let state = note().map(|n| n.0).unwrap_or_else(|| unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data()) as u32 });
    if config::write(&file(), &format!("{state}\n{}\n", std::process::id())).is_err() {
        return false;
    }
    set_state(ABS_AUTOHIDE);
    keep_hidden();
    true
}

/// Started right after sign-in there may be no taskbar yet. False: none came within a minute.
pub fn wait() -> bool {
    let since = std::time::Instant::now();
    let mut there = None;
    while since.elapsed().as_secs() < 60 {
        if let Some(h) = main_window() {
            // It exists a moment before it is ready.
            let from = *there.get_or_insert_with(std::time::Instant::now);
            if unsafe { IsWindowVisible(h) }.as_bool() || from.elapsed().as_secs() >= 3 {
                return true;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

/// Explorer shows it again now and then.
pub fn keep_hidden() {
    for h in windows() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
}

/// The icons on the desktop begin this many pixels below the top of the screen. They are a child
/// window of the desktop; Explorer puts it back when the screen changes, so this is repeated.
pub fn lower_icons(by: i32) {
    unsafe {
        let holder = |h: HWND| FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).ok();
        let mut view = FindWindowW(w!("Progman"), None).ok().and_then(holder);
        let mut last = None;
        while view.is_none() {
            let Ok(h) = FindWindowExW(None, last, w!("WorkerW"), None) else { return };
            view = holder(h);
            last = Some(h);
        }
        let Some(view) = view else { return };
        let Ok(list) = FindWindowExW(Some(view), None, w!("SysListView32"), None) else { return };
        let (mut v, mut l) = (RECT::default(), RECT::default());
        if GetWindowRect(view, &mut v).is_err() || GetWindowRect(list, &mut l).is_err() {
            return;
        }
        // With several screens the desktop can begin above the main one; that is left alone.
        if v.top != 0 || (l.top == by && l.bottom == v.bottom) {
            return;
        }
        let _ = SetWindowPos(list, None, 0, by, v.right - v.left, v.bottom - v.top - by, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

/// False if there was something to put back and Explorer is not there to take it.
pub fn restore() -> bool {
    let Some((state, _)) = note() else { return true };
    if main_window().is_none() {
        return false;
    }
    set_state(state);
    lower_icons(0);
    for h in windows() {
        unsafe {
            let _ = ShowWindowAsync(h, SW_SHOWNA);
        }
    }
    let _ = std::fs::remove_file(file());
    true
}

const DETACHED: u32 = 0x0800_0000; // CREATE_NO_WINDOW

/// Started through a process that ends at once, so "End process tree" does not reach the guard.
pub fn start_guard() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let id = std::process::id().to_string();
    std::process::Command::new(exe).args(["--spawn-guard", &id]).creation_flags(DETACHED).status().is_ok_and(|s| s.success())
}

pub fn spawn_guard(pid: &str) -> bool {
    std::env::current_exe().is_ok_and(|exe| std::process::Command::new(exe).args(["--guard", pid]).creation_flags(DETACHED).spawn().is_ok())
}

/// It broke; nobody ended it. Task Manager leaves 1 and scripts leave -1, and that is meant.
fn broke(code: u32) -> bool {
    // A panic, or an error of Windows other than Ctrl+C.
    code == 101 || (0xC000_0000..u32::MAX).contains(&code) && code != 0xC000_013A
}

pub fn guard(pid: u32) {
    let since = std::time::Instant::now();
    let mut code = 0;
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = GetExitCodeProcess(h, &mut code);
            let _ = CloseHandle(h);
        }
    }
    if unsafe { FindWindowW(crate::app::CLASS, None) }.is_err() {
        crate::term::dismiss();
    }
    // Explorer may be restarting as well: keep trying for ten minutes.
    for _ in 0..600 {
        // Another copy may have taken over, with a guard of its own.
        let taskbar = !note().is_some_and(|n| n.1 == pid) || restore();
        let touchpad = !crate::touch::noted_by(pid) || crate::touch::restore(true);
        if taskbar && touchpad {
            // Back again, unless it breaks as soon as it starts.
            if broke(code) && since.elapsed().as_secs() >= 60 {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// A strip along the top or bottom of the screen that maximised windows leave free.
pub struct Strip {
    hwnd: HWND,
    edge: u32,
}

pub const STRIP_MESSAGE: u32 = WM_APP + 7;

impl Strip {
    pub fn new(hwnd: HWND, edge: u32) -> Strip {
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, uCallbackMessage: STRIP_MESSAGE, ..Default::default() };
        unsafe { SHAppBarMessage(ABM_NEW, &mut d) };
        Strip { hwnd, edge }
    }
    pub fn place(&self, screen: RECT, height: i32) {
        let top = self.edge == ABE_TOP;
        let rc = if top { RECT { bottom: screen.top + height, ..screen } } else { RECT { top: screen.bottom - height, ..screen } };
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, uEdge: self.edge, rc, ..Default::default() };
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            if top {
                d.rc.bottom = d.rc.top + height;
            } else {
                d.rc.top = d.rc.bottom - height;
            }
            SHAppBarMessage(ABM_SETPOS, &mut d);
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, ..Default::default() };
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut d) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_what_broke_comes_back() {
        assert!([101, 0xC000_0005, 0xC000_0409].into_iter().all(super::broke));
        assert!(![0, 1, u32::MAX, 0xC000_013A, 0x4001_0004].into_iter().any(super::broke));
    }
    #[test]
    fn note_is_read_back_or_ignored() {
        assert_eq!(super::parse("2\n123\n"), Some((2, 123)));
        for bad in ["", "2", "x\n1", "2\n"] {
            assert_eq!(super::parse(bad), None);
        }
    }
}
