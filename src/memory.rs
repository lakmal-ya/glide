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
    /// Part of the processor it uses.
    pub cpu: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Starter {
    pub name: String,
    pub on: bool,
    /// A program may be there more than once, as Teams is.
    at: Vec<At>,
}

#[cfg(test)]
pub fn invented(name: &str, on: bool) -> Starter {
    Starter { name: name.into(), on, at: vec![At::Task(String::new())] }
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
    /// Why it is slow; `None` until it was watched for a moment.
    pub why: Option<Vec<String>>,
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
    /// Bytes read and written since it began.
    pub moved: u64,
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
    // SYSTEM_PROCESS_INFORMATION: next entry, ..., own memory at 8, start and times at 32, name at 56, id at 80, session at 100, bytes read and written at 232.
    while at + 256 <= buf.len() * 8 {
        unsafe {
            let p = base.add(at);
            let own = *(p.add(8) as *const u64);
            let (len, text) = (*(p.add(56) as *const u16) as usize / 2, *(p.add(64) as *const *const u16));
            if len > 0 && !text.is_null() {
                let long = |o: usize| *(p.add(o) as *const u64);
                out.push(Process { name: String::from_utf16_lossy(std::slice::from_raw_parts(text, len)), own, pid: long(80) as u32, born: long(32), cpu: long(40) + long(48), session: *(p.add(100) as *const u32), moved: long(232) + long(240) });
            }
            match *(p as *const u32) {
                0 => break,
                n => at += n as usize,
            }
        }
    }
    out
}

/// The names that say more than those in the files.
pub fn known(exe: &str) -> Option<&'static str> {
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
    known.iter().find(|k| k.0 == low).map(|k| k.1)
}

pub fn words(exe: &str) -> String {
    match known(exe) {
        Some(k) => k.into(),
        None => {
            let low = exe.to_lowercase();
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
            None => out.push(User { name: words(&exe), exe: low, bytes, count: 1, cpu: 0.0 }),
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
    fn text(&self, name: &str) -> Option<String> {
        let mut b = [0u16; 256];
        let mut n = size_of_val(&b) as u32;
        unsafe { RegQueryValueExW(self.0, &HSTRING::from(name), None, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.is_ok().then(|| String::from_utf16_lossy(&b[..n as usize / 2]).trim_end_matches('\0').to_string())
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

/// One switch for one program, however often it is there: on if anything of it starts.
fn together(all: Vec<Starter>) -> Vec<Starter> {
    let mut out: Vec<Starter> = vec![];
    for s in all {
        match out.iter_mut().find(|o| o.name.eq_ignore_ascii_case(&s.name)) {
            Some(o) => {
                o.on |= s.on;
                o.at.extend(s.at);
            }
            None => out.push(s),
        }
    }
    out
}

fn starters() -> Vec<Starter> {
    let mut out = vec![];
    // Only what is there for this user alone; the rest would need an administrator.
    if let Some(run) = Key::open("Software\\Microsoft\\Windows\\CurrentVersion\\Run", KEY_READ) {
        let ok = Key::open(&format!("{APPROVED}\\Run"), KEY_READ);
        for n in run.names(false).into_iter().filter(|n| n != "Glide") {
            let on = ok.as_ref().and_then(|k| k.value(&n)).is_none_or(|v| v[0] & 1 == 0);
            out.push(Starter { name: plain(&n), on, at: vec![At::Run("Run", n)] });
        }
    }
    let folder = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
    let ok = Key::open(&format!("{APPROVED}\\StartupFolder"), KEY_READ);
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if !n.eq_ignore_ascii_case("desktop.ini") {
            let on = ok.as_ref().and_then(|k| k.value(&n)).is_none_or(|v| v[0] & 1 == 0);
            out.push(Starter { name: plain(&n), on, at: vec![At::Run("StartupFolder", n)] });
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
                    out.push(Starter { name, on: v[0] == 2, at: vec![At::Task(task)] });
                }
            }
        }
    }
    let mut out = together(out);
    out.sort_by_key(|s| (!s.on, s.name.to_lowercase()));
    out.truncate(11);
    out
}

pub fn read(why: &mut crate::why::Why, disk: f32) -> Memory {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
    }
    let all = raw();
    let work = why.look(&all);
    let (total, used) = (m.ullTotalPhys, m.ullTotalPhys - m.ullAvailPhys);
    let mut users = grouped(all.into_iter().map(|p| (p.name, p.own)).collect());
    for u in &mut users {
        u.cpu = work.iter().flatten().find(|w| w.exe == u.exe).map_or(0.0, |w| w.cpu);
    }
    let reasons = why.say(work.as_deref(), used as f32 / total.max(1) as f32, users.first().map(|u| (u.name.as_str(), u.bytes)), disk);
    let why = (work.is_some() || !reasons.is_empty()).then_some(reasons);
    Memory { total, used, users, starters: starters(), why }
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

/// Everything of it; false if Windows did not allow one.
pub fn set(s: &Starter, on: bool) -> bool {
    s.at.iter().fold(true, |ok, at| set_one(at, on) && ok)
}
fn set_one(at: &At, on: bool) -> bool {
    match at {
        At::Run(kind, name) => {
            let t = unsafe { GetSystemTimeAsFileTime() };
            let v = approval(on, (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64);
            Key::open(&format!("{APPROVED}\\{kind}"), KEY_WRITE).is_some_and(|k| k.set(name, REG_BINARY, &v))
        }
        At::Task(path) => Key::open(path, KEY_WRITE).is_some_and(|k| k.set("State", REG_DWORD, &(if on { 2u32 } else { 1 }).to_le_bytes())),
    }
}

const LINUXES: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
/// This one runs in the virtual machine; without it Windows itself answers its calls.
const IN_VM: u32 = 8;

/// The Linux systems of this computer, and whether each needs the virtual machine.
fn linuxes() -> Vec<(String, bool)> {
    let Some(all) = Key::open(LINUXES, KEY_READ) else { return vec![] };
    let one = |id: String| {
        let k = Key::open(&format!("{LINUXES}\\{id}"), KEY_READ)?;
        let v = k.value("Flags")?;
        Some((k.text("DistributionName")?, u32::from_le_bytes([v[0], v[1], v[2], v[3]]) & IN_VM != 0))
    };
    all.names(true).into_iter().filter_map(one).collect()
}

/// What to tell `wsl.exe`. With a light Linux there its terminals must live on, so only the others
/// are ended; the virtual machine then goes by itself, after about a minute.
fn endings(all: &[(String, bool)]) -> Vec<Vec<String>> {
    if all.iter().all(|l| l.1) {
        return vec![vec!["--shutdown".into()]];
    }
    all.iter().filter(|l| l.1).map(|l| vec!["--terminate".into(), l.0.clone()]).collect()
}

/// The virtual machine ends; it starts again by itself when somebody needs it.
pub fn stop_linux() {
    use std::os::windows::process::CommandExt;
    for args in endings(&linuxes()) {
        let _ = std::process::Command::new("wsl.exe").args(args).creation_flags(0x0800_0000).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 2027-01: Teams had two switches, and both had to be off.
    #[test]
    fn one_switch_for_one_program() {
        let s = |name: &str, on, at| Starter { name: name.into(), on, at: vec![at] };
        let (run, task) = (At::Run("Run", "Teams".into()), At::Task("a".into()));
        let all = together(vec![s("Teams", false, run.clone()), s("Firefox", false, At::Task("b".into())), s("teams", true, task.clone())]);
        assert_eq!(all.iter().map(|s| (s.name.as_str(), s.on)).collect::<Vec<_>>(), [("Teams", true), ("Firefox", false)]);
        assert_eq!(all[0].at, [run, task]);
    }
    #[test]
    #[ignore = "looks at this laptop"]
    fn no_name_twice_here() {
        let mut n: Vec<String> = starters().into_iter().map(|s| format!("{} {} ({})", s.name, s.on, s.at.len())).collect();
        println!("{}", n.join("\n"));
        n.iter_mut().for_each(|t| *t = t.split(" true").next().unwrap().split(" false").next().unwrap().to_lowercase());
        let all = n.len();
        n.sort();
        n.dedup();
        assert_eq!(all, n.len());
    }
    #[test]
    fn the_light_linux_lives_on() {
        let l = |n: &str, vm| (n.to_string(), vm);
        assert_eq!(endings(&[l("Ubuntu", true)]), [["--shutdown"]]);
        assert_eq!(endings(&[]), [["--shutdown"]]);
        assert_eq!(endings(&[l("GlideLight", false), l("Ubuntu", true), l("Debian", true)]), [["--terminate", "Ubuntu"], ["--terminate", "Debian"]]);
    }

    #[test]
    #[ignore = "shows the Linux systems of this computer"]
    fn linuxes_here() {
        println!("{:?} -> {:?}", linuxes(), endings(&linuxes()));
    }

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
