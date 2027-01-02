//! Glide: a menu bar and a dock for Windows 11 laptops, in the manner of macOS.
#![windows_subsystem = "windows"]
mod again;
mod ai;
mod app;
mod apps;
mod audio;
mod brain;
mod calm;
mod chat;
mod config;
mod demo;
mod dock;
mod expose;
mod field;
mod files;
mod lens;
mod lights;
mod live;
mod locks;
mod genie;
mod geo;
mod gfx;
mod hear;
mod hint;
mod index;
mod keys;
mod media;
mod memory;
mod menus;
mod nap;
mod net;
mod notify;
mod pack;
mod past;
mod peek;
mod procs;
mod query;
mod remove;
mod rules;
mod setup;
#[cfg(test)]
mod shots;
mod slides;
mod spring;
mod stack;
mod sys;
mod taskbar;
mod tasks;
mod term;
mod todo;
mod touch;
mod traffic;
mod views;
mod voice;
mod watch;
mod why;
mod widgets;
mod weather;
mod zoom;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "
glide               replace the Windows taskbar
glide --try         run beside the taskbar; takes no keys
glide --terminal    a new terminal window
glide --files [folder]  a new file window
glide --tasks [path]    what is running; who is using that file or folder
glide --tasks --apps    installed programs, to remove them
glide --early       start at once after sign-in, by a task of Windows (it asks for your Yes)
glide --quit        end the running copy
glide --restore     bring the Windows taskbar back, whatever happened
glide --install     copy to your programs and start with Windows
glide --uninstall   undo that (settings in %LOCALAPPDATA%\\Glide are kept)
";
pub use setup::{login, set_login};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    // Pipes given to us work without this; a console has to be asked for.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let any = rules::TEST_VARS.iter().any(|v| std::env::var_os(v).is_some());
    let home = std::env::var_os("GLIDE_HOME").map(std::path::PathBuf::from);
    match rules::start(arg(0), home.as_deref(), any, &rules::real_home()) {
        rules::Start::Go => {}
        rules::Start::Forget => rules::TEST_VARS.iter().for_each(|v| std::env::remove_var(v)),
        rules::Start::Refuse(why) => {
            eprintln!("{why}");
            std::process::exit(2)
        }
    }
    let replace = match (arg(0), arg(1)) {
        (None, _) if setup::is_setup() => return setup::run(),
        (None, _) => true,
        // From the task of Windows, before anything else starts.
        (Some("--login"), _) => {
            if !setup::wanted() || !taskbar::wait() {
                return;
            }
            true
        }
        (Some("--early"), _) => return setup::show(setup::early()),
        (Some("--try"), _) => false,
        (Some("--terminal"), Some("--wait")) => return term::main(true),
        // One with other rights must not show one without them.
        (Some("--terminal"), Some("--again")) => return arg(2).map(term::again).unwrap_or(()),
        (Some("--terminal"), Some("--new")) => return term::main(false),
        (Some("--terminal"), _) => {
            if !term::call() {
                term::main(false);
            }
            return;
        }
        (Some("--pack"), Some(dir)) => std::process::exit(!pack::run(dir, arg(2) == Some("all")) as i32),
        (Some("--files"), path) => return files::main(path),
        (Some("--tasks"), path) => return tasks::main(path),
        (Some("--guard"), Some(pid)) => return pid.parse().map(taskbar::guard).unwrap_or(()),
        (Some("--spawn-guard"), Some(pid)) => std::process::exit(!taskbar::spawn_guard(pid) as i32),
        (Some("--quit"), _) => std::process::exit(!setup::quit() as i32),
        (Some("--restore"), _) => {
            setup::quit();
            let (a, b) = (touch::restore(true), taskbar::restore());
            std::process::exit(!(a && b) as i32)
        }
        (Some("--uninstall"), Some("window")) => return setup::show(setup::uninstall()),
        (Some(c @ ("--install" | "--uninstall")), _) => match if c == "--install" { setup::install() } else { setup::uninstall() } {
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
