//! Glide: a menu bar and a dock for Windows 11 laptops, in the manner of macOS.
#![windows_subsystem = "windows"]
mod ai;
mod app;
mod apps;
mod audio;
mod config;
mod dock;
mod expose;
mod files;
mod lights;
mod geo;
mod gfx;
mod keys;
mod media;
mod memory;
mod menus;
mod nap;
mod net;
mod pack;
mod query;
mod slides;
mod spring;
mod sys;
mod taskbar;
mod term;
mod touch;
mod traffic;
mod views;
mod watch;
mod widgets;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HELP: &str = "
glide               replace the Windows taskbar
glide --try         run beside the taskbar; takes no keys
glide --terminal    a new terminal window
glide --files [folder]  a new file window
glide --quit        end the running copy
glide --restore     bring the Windows taskbar back, whatever happened
glide --install     copy to your programs and start with Windows
glide --uninstall   undo that (settings in %LOCALAPPDATA%\\Glide are kept)
";
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

fn home() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs").join("Glide").join("glide.exe")
}

/// Ask the running copy to end and wait until it has.
fn quit() -> bool {
    for _ in 0..50 {
        unsafe {
            let Ok(h) = FindWindowW(app::CLASS, None) else { return true };
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Start with Windows: the copy that runs now.
pub fn login() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Glide"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set_login(on: bool) {
    if !on {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Glide"));
        }
    } else if let Ok(exe) = std::env::current_exe() {
        let _ = start_with_windows(&exe);
    }
}

fn start_with_windows(exe: &std::path::Path) -> Result<()> {
    let line: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Glide"), REG_SZ.0, Some(line.as_ptr() as _), line.len() as u32 * 2) }.ok()
}

fn install() -> std::result::Result<String, String> {
    if !quit() {
        return Err("The running copy does not end.".into());
    }
    let (from, to) = (std::env::current_exe().map_err(|e| e.to_string())?, home());
    if from != to {
        // Open terminals run from the old file. It cannot be overwritten then, but renamed.
        let old = to.with_extension("old.exe");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&to, &old);
        std::fs::create_dir_all(to.parent().unwrap()).and_then(|_| std::fs::copy(&from, &to)).map_err(|e| format!("Could not copy to {}: {e}", to.display()))?;
    }
    start_with_windows(&to).map_err(|e| e.to_string())?;
    std::process::Command::new(&to).spawn().map_err(|e| e.to_string())?;
    Ok(format!("Installed: {}", to.display()))
}

fn uninstall() -> std::result::Result<String, String> {
    if !quit() {
        return Err("The running copy does not end.".into());
    }
    taskbar::restore();
    touch::restore(true);
    watch::unblock_all();
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Glide"));
    }
    match std::fs::remove_file(home()) {
        Ok(()) => Ok("Removed.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("Removed.".into()),
        Err(_) => Ok(format!("It no longer starts with Windows. Delete {} yourself.", home().display())),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    // Pipes given to us work without this; a console has to be asked for.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let replace = match (arg(0), arg(1)) {
        (None, _) => true,
        (Some("--try"), _) => false,
        (Some("--terminal"), Some("--wait")) => return term::main(true),
        // One with other rights must not show one without them.
        (Some("--terminal"), Some("--new")) => return term::main(false),
        (Some("--terminal"), _) => {
            if !term::call() {
                term::main(false);
            }
            return;
        }
        (Some("--pack"), Some(dir)) => std::process::exit(!pack::run(dir, arg(2) == Some("all")) as i32),
        (Some("--files"), path) => return files::main(path),
        (Some("--guard"), Some(pid)) => return pid.parse().map(taskbar::guard).unwrap_or(()),
        (Some("--spawn-guard"), Some(pid)) => std::process::exit(!taskbar::spawn_guard(pid) as i32),
        (Some("--quit"), _) => std::process::exit(!quit() as i32),
        (Some("--restore"), _) => {
            quit();
            let (a, b) = (touch::restore(true), taskbar::restore());
            std::process::exit(!(a && b) as i32)
        }
        (Some(c @ ("--install" | "--uninstall")), _) => match if c == "--install" { install() } else { uninstall() } {
            Ok(s) => return println!("{s}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        },
        (Some("--version"), _) => return println!("Glide {}", env!("CARGO_PKG_VERSION")),
        _ => return println!("{HELP}"),
    };
    unsafe {
        let _once = CreateMutexW(None, true, w!("Local\\GlideBar"));
        // With a data folder of its own it is a copy for tests.
        if GetLastError() == ERROR_ALREADY_EXISTS && std::env::var_os("GLIDE_HOME").is_none() {
            return println!("Glide is already running.");
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    std::panic::set_hook(Box::new(|p| {
        taskbar::restore();
        touch::restore(true);
        let _ = std::fs::write(config::dir().join("crash.txt"), format!("{p}\n{}", std::backtrace::Backtrace::force_capture()));
    }));
    // Left over from a copy that died together with its guard.
    if !replace {
        taskbar::restore();
        touch::restore(true);
    }
    match app::App::new(config::Config::load(), replace) {
        Ok(app) => app.run(),
        Err(e) => {
            taskbar::restore();
            touch::restore(true);
            let _ = std::fs::write(config::dir().join("crash.txt"), format!("Could not start: {e}"));
            eprintln!("Glide could not start: {e}");
            std::process::exit(1);
        }
    }
}
