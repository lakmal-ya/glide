//! What uses the memory, and what starts together with Windows.
//!
//! There is no button to "free" memory: that hits also what is in use, which then has to come back.
//! What helps is to end what is not needed, not to start it, and to let idle programs sleep (`nap.rs`).
use windows::core::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;

#[derive(Clone, Debug, PartialEq)]
pub struct User {
    /// Name of the program file, in small letters.
    pub exe: String,
    pub name: String,
    pub bytes: u64,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Starter {
    pub name: String,
    pub on: bool,
    at: At,
}

/// Where Windows keeps whether it may start; Task Manager writes the same.
#[derive(Clone, Debug, PartialEq)]
enum At {
    /// A value below StartupApproved.
    Run(&'static str, String),
    /// The key of a task of a packaged app.
    Task(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub total: u64,
    pub used: u64,
    pub users: Vec<User>,
    pub starters: Vec<Starter>,
}

pub const LINUX: &str = "vmmemwsl";
pub const SHOWN: usize = 9;
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
const PACKAGES: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";

windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class: u32, out: *mut u8, size: u32, need: *mut u32) -> i32);

pub struct Process {
    pub name: String,
    /// Memory that belongs to it alone.
    pub own: u64,
    pub pid: u32,
    pub born: u64,
    /// Time it has used, in 100 ns.
    pub cpu: u64,
    pub session: u32,
}

/// Every process, also those we may not open.
pub fn raw() -> Vec<Process> {
    let mut buf: Vec<u64> = vec![0; 128 * 1024];
    let mut need = 0;
    // The list may grow between two calls.
    for _ in 0..4 {
        let r = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut need) };
        if r >= 0 {
            break;
        }
        if r as u32 != 0xC0000004 {
            return vec![];
        }
        buf = vec![0; need as usize / 8 + 16 * 1024];
    }
    let base = buf.as_ptr() as *const u8;
    let (mut out, mut at) = (vec![], 0usize);
    // SYSTEM_PROCESS_INFORMATION: next entry, ..., own memory at 8, start and times at 32, name at 56, id at 80, session at 100.
    while at + 104 <= buf.len() * 8 {
        unsafe {
            let p = base.add(at);
            let own = *(p.add(8) as *const u64);
            let (len, text) = (*(p.add(56) as *const u16) as usize / 2, *(p.add(64) as *const *const u16));
            if len > 0 && !text.is_null() {
                let long = |o: usize| *(p.add(o) as *const u64);
                out.push(Process { name: String::from_utf16_lossy(std::slice::from_raw_parts(text, len)), own, pid: long(80) as u32, born: long(32), cpu: long(40) + long(48), session: *(p.add(100) as *const u32) });
            }
            match *(p as *const u32) {
                0 => break,
                n => at += n as usize,
            }
        }
    }
    out
}

pub fn words(exe: &str) -> String {
    let low = exe.to_lowercase();
    let known = [
        (LINUX, "Linux (WSL)"),
        ("memory compression", "Compressed memory"),
        ("msmpeng.exe", "Virus protection"),
        ("svchost.exe", "Windows services"),
        ("dwm.exe", "Windows on the screen"),
        ("explorer.exe", "Explorer"),
        ("code.exe", "Visual Studio Code"),
        ("msedge.exe", "Microsoft Edge"),
        ("msedgewebview2.exe", "Web parts of apps"),
        ("chrome.exe", "Google Chrome"),
        ("firefox.exe", "Firefox"),
        ("secure system", "Windows security core"),
        ("ms-teams.exe", "Teams"),
        ("glide.exe", "Glide"),
    ];
    match known.iter().find(|k| k.0 == low) {
        Some(k) => k.1.into(),
        None => {
            let s = low.strip_suffix(".exe").map_or(exe, |s| &exe[..s.len()]);
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// Together what belongs together, the largest first.
fn grouped(all: Vec<(String, u64)>) -> Vec<User> {
    let mut out: Vec<User> = vec![];
    for (exe, bytes) in all {
        let low = exe.to_lowercase();
        match out.iter_mut().find(|u| u.exe == low) {
            Some(u) => (u.bytes, u.count) = (u.bytes + bytes, u.count + 1),
            None => out.push(User { name: words(&exe), exe: low, bytes, count: 1 }),
        }
    }
    out.sort_by_key(|u| std::cmp::Reverse(u.bytes));
    out.truncate(SHOWN);
    out
}

struct Key(HKEY);
impl Key {
    fn open(path: &str, rights: REG_SAM_FLAGS) -> Option<Key> {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, rights, &mut k) }.is_ok().then_some(Key(k))
    }
    fn names(&self, keys: bool) -> Vec<String> {
        let mut out = vec![];
        loop {
            let mut buf = [0u16; 512];
            let mut n = buf.len() as u32;
            let (i, p) = (out.len() as u32, Some(PWSTR(buf.as_mut_ptr())));
            let r = unsafe { if keys { RegEnumKeyExW(self.0, i, p, &mut n, None, None, None, None) } else { RegEnumValueW(self.0, i, p, &mut n, None, None, None, None) } };
            if r.is_err() {
                return out;
            }
            out.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
    }
    /// The first bytes of a value.
    fn value(&self, name: &str) -> Option<[u8; 12]> {
        let mut b = [0u8; 12];
        let mut n = 12;
        unsafe { RegQueryValueExW(self.0, &HSTRING::from(name), None, None, Some(b.as_mut_ptr()), Some(&mut n)) }.is_ok().then_some(b)
    }
    fn set(&self, name: &str, kind: REG_VALUE_TYPE, v: &[u8]) -> bool {
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, kind, Some(v)) }.is_ok()
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Edge and Firefox add numbers to their names.
fn plain(name: &str) -> String {
    match name {
        n if n.starts_with("MicrosoftEdgeAutoLaunch") => "Microsoft Edge".into(),
        n if n.starts_with("Mozilla-Firefox") => "Firefox".into(),
        n => n.trim_end_matches(".lnk").into(),
    }
}

/// Of a package, "Microsoft.GamingApp_8wekyb3d8bbwe", the part one can read.
fn package(name: &str) -> String {
    match name {
        n if n.starts_with("MSTeams_") => "Teams".into(),
        n if n.starts_with("Microsoft.GamingApp_") => "Xbox".into(),
        n if n.starts_with("Microsoft.MicrosoftOfficeHub_") => "Microsoft 365".into(),
        n if n.starts_with("Microsoft.WindowsTerminal_") => "Windows Terminal".into(),
        n if n.contains("IntelGraphicsExperience") => "Intel Graphics".into(),
        n => {
            let n = n.split('_').next().unwrap_or(n);
            let n = n.rsplit('.').next().unwrap_or(n);
            // MSICenter: a gap before the last capital that starts a word.
            let mut s = String::new();
            let c: Vec<char> = n.chars().collect();
            for (i, x) in c.iter().enumerate() {
                if i > 0 && x.is_uppercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase()) {
                    s.push(' ');
                }
                s.push(*x);
            }
            s
        }
    }
}

fn starters() -> Vec<Starter> {
    let mut out = vec![];
    // Only what is there for this user alone; the rest would need an administrator.
    if let Some(run) = Key::open("Software\\Microsoft\\Windows\\CurrentVersion\\Run", KEY_READ) {
        let ok = Key::open(&format!("{APPROVED}\\Run"), KEY_READ);
        for n in run.names(false).into_iter().filter(|n| n != "Glide") {
            let on = ok.as_ref().and_then(|k| k.value(&n)).is_none_or(|v| v[0] & 1 == 0);
            out.push(Starter { name: plain(&n), on, at: At::Run("Run", n) });
        }
    }
    let folder = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
    let ok = Key::open(&format!("{APPROVED}\\StartupFolder"), KEY_READ);
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if !n.eq_ignore_ascii_case("desktop.ini") {
            let on = ok.as_ref().and_then(|k| k.value(&n)).is_none_or(|v| v[0] & 1 == 0);
            out.push(Starter { name: plain(&n), on, at: At::Run("StartupFolder", n) });
        }
    }
    if let Some(all) = Key::open(PACKAGES, KEY_READ) {
        for p in all.names(true) {
            let path = format!("{PACKAGES}\\{p}");
            for t in Key::open(&path, KEY_READ).map(|k| k.names(true)).unwrap_or_default() {
                let task = format!("{path}\\{t}");
                // 0 off, 1 off because the user said so, 2 on; higher is not for us to decide.
                if let Some(v) = Key::open(&task, KEY_READ).and_then(|k| k.value("State")).filter(|v| v[0] <= 2) {
                    let name = package(&p);
                    // Teams is there twice, and both have to be off.
                    out.push(Starter { name, on: v[0] == 2, at: At::Task(task) });
                }
            }
        }
    }
    out.sort_by_key(|s| (!s.on, s.name.to_lowercase()));
    out.truncate(11);
    out
}

pub fn read() -> Memory {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
    }
    Memory { total: m.ullTotalPhys, used: m.ullTotalPhys - m.ullAvailPhys, users: grouped(raw().into_iter().map(|p| (p.name, p.own)).collect()), starters: starters() }
}

/// What Task Manager writes: even is on; odd is off, and since when.
fn approval(on: bool, now: u64) -> [u8; 12] {
    let mut v = [0u8; 12];
    v[0] = if on { 2 } else { 3 };
    if !on {
        v[4..].copy_from_slice(&now.to_le_bytes());
    }
    v
}

pub fn set(s: &Starter, on: bool) -> bool {
    match &s.at {
        At::Run(kind, name) => {
            let t = unsafe { GetSystemTimeAsFileTime() };
            let v = approval(on, (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64);
            Key::open(&format!("{APPROVED}\\{kind}"), KEY_WRITE).is_some_and(|k| k.set(name, REG_BINARY, &v))
        }
        At::Task(path) => Key::open(path, KEY_WRITE).is_some_and(|k| k.set("State", REG_DWORD, &(if on { 2u32 } else { 1 }).to_le_bytes())),
    }
}

/// Everything in Linux ends; it starts again by itself when somebody needs it.
pub fn stop_linux() {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("wsl.exe").arg("--shutdown").creation_flags(0x0800_0000).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn processes_of_one_program_are_one() {
        let g = grouped(vec![("Code.exe".into(), 5), ("vmmemWSL".into(), 7), ("code.exe".into(), 6), ("tool.exe".into(), 1)]);
        let short: Vec<_> = g.iter().map(|u| (u.name.as_str(), u.bytes, u.count)).collect();
        assert_eq!(short, [("Visual Studio Code", 11, 2), ("Linux (WSL)", 7, 1), ("Tool", 1, 1)]);
    }
    #[test]
    fn this_process_is_in_the_list() {
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let all = raw();
        assert!(all.len() > 20 && all.iter().any(|p| p.name == me && p.own > 100_000 && p.pid == std::process::id() && p.cpu < 600_000_000), "{} processes", all.len());
    }
    #[test]
    fn names_one_can_read() {
        assert_eq!(package("9426MICRO-STARINTERNATION.MSICenter_kzh8wxbdkxb8p"), "MSI Center");
        assert_eq!(package("MSTeams_8wekyb3d8bbwe"), "Teams");
        assert_eq!(plain("MicrosoftEdgeAutoLaunch_28CC"), "Microsoft Edge");
    }
    #[test]
    fn approval_is_that_of_task_manager() {
        assert_eq!(approval(true, 9), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(approval(false, 0x0102), [3, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0]);
    }
}
