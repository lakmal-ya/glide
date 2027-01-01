//! Installing and taking away. One file does it all: called "Glide-Setup.exe" it asks and installs itself.
//! Everything is for this user only, so no administrator is needed.
use crate::{app, taskbar, touch, watch};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{IShellLinkW, ShellExecuteExW, ShellLink, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::*;

type Answer = std::result::Result<String, String>;
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// The list of installed apps in the settings of Windows.
const APPS: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Glide");
const HIDDEN: u32 = 0x0800_0000;
const GDOCKER: &str = include_str!("../linux/gdocker");

fn folder(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_default())
}
fn home() -> PathBuf {
    folder("LOCALAPPDATA").join("Programs").join("Glide").join("glide.exe")
}
fn shortcut() -> PathBuf {
    folder("APPDATA").join("Microsoft\\Windows\\Start Menu\\Programs\\Glide.lnk")
}

/// Ask the running copy to end and wait until it has.
pub fn quit() -> bool {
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
    // A copy for tests would write its own path there.
    if crate::rules::testing() {
        return;
    }
    if !on {
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Glide"));
        }
    } else if let Ok(exe) = std::env::current_exe() {
        let _ = text(RUN, "Glide", &format!("\"{}\"", exe.display()));
    }
}

/// Does the user want Glide to start with Windows? Also asked by the task, which stays when the
/// switch is turned off, here or in Task Manager.
pub fn wanted() -> bool {
    let (mut v, mut n) = ([0u8; 12], 12u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
    let off = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("Glide"), RRF_RT_REG_BINARY, None, Some(v.as_mut_ptr() as _), Some(&mut n)) }.is_ok() && v[0] & 1 == 1;
    login() && !off
}

const TASK: &str = "Glide";

/// Windows starts what is in its list one after the other, half a minute late. A task starts at once.
fn task(user: &str, exe: &str) -> String {
    let x = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (user, exe) = (x(user), x(exe));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Glide right after sign-in.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--login</Arguments></Exec></Actions>
</Task>
"#
    )
}

/// Ask Windows to start Glide first. Only making the task needs an administrator; Glide itself never
/// gets more rights.
pub fn early() -> Answer {
    let exe = home();
    if !exe.exists() {
        return Err("Install Glide first.".into());
    }
    let of = |v: &str| std::env::var(v).unwrap_or_default();
    let file = std::env::temp_dir().join(format!("glide-task-{}.xml", std::process::id()));
    let words: Vec<u8> = "\u{feff}".encode_utf16().chain(task(&format!("{}\\{}", of("USERDOMAIN"), of("USERNAME")), &exe.display().to_string()).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&file, words).map_err(|e| e.to_string())?;
    let tool = HSTRING::from(folder("SystemRoot").join("System32\\schtasks.exe").as_os_str());
    let args = HSTRING::from(format!("/create /tn {TASK} /xml \"{}\" /f", file.display()));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(tool.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let mut code = 1;
    let asked = unsafe { ShellExecuteExW(&mut i) };
    if asked.is_ok() && !i.hProcess.is_invalid() {
        unsafe {
            WaitForSingleObject(i.hProcess, 30_000);
            let _ = GetExitCodeProcess(i.hProcess, &mut code);
            let _ = CloseHandle(i.hProcess);
        }
    }
    let _ = std::fs::remove_file(&file);
    match (asked, code) {
        (Err(e), _) if e.code() == ERROR_CANCELLED.to_hresult() => Err("Windows was not allowed to do it. Glide starts as before.".into()),
        (Err(e), _) => Err(e.message()),
        (_, 0) => Ok("From now on Glide starts right after sign-in.".into()),
        (_, n) => Err(format!("Windows did not make the task (error {n}). Glide starts as before.")),
    }
}

fn text(key: PCWSTR, name: &str, value: &str) -> Result<()> {
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2) }.ok()
}
fn number(key: PCWSTR, name: &str, value: u32) -> Result<()> {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, &HSTRING::from(name), REG_DWORD.0, Some(&value as *const u32 as _), 4) }.ok()
}

fn make_shortcut(exe: &Path) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe.as_os_str()))?;
        l.SetDescription(w!("Menu bar, dock, widgets and terminal"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut().as_os_str()), true)
    }
}

fn list(exe: &Path) -> Result<()> {
    let size = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    text(APPS, "DisplayName", "Glide")?;
    text(APPS, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    text(APPS, "Publisher", "Glide")?;
    text(APPS, "InstallLocation", &exe.parent().unwrap_or(exe).display().to_string())?;
    text(APPS, "UninstallString", &format!("\"{}\" --uninstall window", exe.display()))?;
    text(APPS, "QuietUninstallString", &format!("\"{}\" --uninstall", exe.display()))?;
    number(APPS, "EstimatedSize", size)?;
    number(APPS, "NoModify", 1)?;
    number(APPS, "NoRepair", 1)
}

/// The faster `docker build`, into the default Linux, if there is one with Docker.
fn linux() -> bool {
    use std::io::Write;
    let line = "command -v docker >/dev/null || exit 3; mkdir -p ~/.local/bin && cat > ~/.local/bin/gdocker.new && chmod +x ~/.local/bin/gdocker.new && mv ~/.local/bin/gdocker.new ~/.local/bin/gdocker";
    let there = Command::new("wsl.exe").args(["-l", "-q"]).creation_flags(HIDDEN).output().is_ok_and(|o| o.status.success());
    if !there {
        return false;
    }
    let child = Command::new("wsl.exe").args(["--exec", "sh", "-c", line]).creation_flags(HIDDEN).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    let Ok(mut c) = child else { return false };
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(GDOCKER.replace('\r', "").as_bytes());
    }
    c.wait().is_ok_and(|s| s.success())
}

pub fn install() -> Answer {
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
    text(RUN, "Glide", &format!("\"{}\"", to.display())).map_err(|e| e.to_string())?;
    // Without these it runs as well.
    let _ = make_shortcut(&to);
    let _ = list(&to);
    Command::new(&to).spawn().map_err(|e| e.to_string())?;
    let more = if linux() { "\nLinux has the command gdocker." } else { "" };
    Ok(format!("Installed: {}{more}", to.display()))
}

pub fn uninstall() -> Answer {
    if !quit() {
        return Err("The running copy does not end.".into());
    }
    taskbar::restore();
    touch::restore(true);
    watch::unblock_all();
    set_login(false);
    // Without rights for that it stays, and finds nothing to start.
    let _ = Command::new("schtasks.exe").args(["/delete", "/tn", TASK, "/f"]).creation_flags(HIDDEN).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    let _ = std::fs::remove_file(shortcut());
    unsafe {
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, APPS);
    }
    crate::brain::forget();
    crate::hear::forget();
    let exe = home();
    let _ = std::fs::remove_file(exe.with_extension("old.exe"));
    match std::fs::remove_file(&exe) {
        Ok(()) => drop(std::fs::remove_dir(exe.parent().unwrap())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // It is this one: a program cannot delete itself while it runs, so somebody else does it a moment later.
        Err(_) => {
            let line = "/d /c for /l %i in (1,1,20) do @if exist Glide\\glide.exe (ping -n 2 127.0.0.1 >nul & del /q Glide\\glide.exe Glide\\glide.old.exe 2>nul & rmdir Glide 2>nul)";
            let _ = Command::new("cmd.exe").raw_arg(line).current_dir(folder("LOCALAPPDATA").join("Programs")).creation_flags(HIDDEN).spawn();
        }
    }
    Ok("Glide is removed. Your settings are still in %LOCALAPPDATA%\\Glide.".into())
}

fn ask(words: &str, kind: MESSAGEBOX_STYLE) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(words), w!("Glide"), kind | MB_SETFOREGROUND) == IDYES }
}

pub fn show(a: Answer) {
    match a {
        Ok(s) => ask(&s, MB_OK | MB_ICONINFORMATION),
        Err(s) => ask(&format!("That did not work.\n\n{s}"), MB_OK | MB_ICONERROR),
    };
}

/// Whether this copy is the one to hand out: "Glide-Setup.exe", also "Glide-Setup (1).exe".
pub fn is_setup() -> bool {
    std::env::current_exe().is_ok_and(|e| e.file_stem().is_some_and(|s| named(&s.to_string_lossy())))
}
fn named(stem: &str) -> bool {
    stem.to_lowercase().starts_with("glide-setup")
}

pub fn run() {
    let new = if home().exists() { "Update Glide on this computer?" } else { "Install Glide on this computer?" };
    if ask(&format!("{new}\n\nIt puts a menu bar and a dock in place of the Windows taskbar, and starts with Windows. It is only for you and needs no administrator.\n\nYou can remove it under Installed apps in the settings of Windows. The taskbar comes back then."), MB_YESNO | MB_ICONQUESTION) {
        show(install());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_setup_installs_itself() {
        assert!(named("Glide-Setup") && named("glide-setup (1)") && !named("glide") && !named("glide.old"));
    }
    #[test]
    fn the_task_starts_the_right_thing_and_gets_no_more_rights() {
        let t = task("PC\\A & B", "C:\\A & B\\glide.exe");
        assert!(t.contains("<Command>C:\\A &amp; B\\glide.exe</Command><Arguments>--login</Arguments>"));
        assert_eq!(t.matches("<UserId>PC\\A &amp; B</UserId>").count(), 2);
        assert!(t.contains("LeastPrivilege") && !t.contains("Highest"));
    }
    #[test]
    fn the_linux_part_starts_as_a_script() {
        assert!(GDOCKER.starts_with("#!"));
    }
}
