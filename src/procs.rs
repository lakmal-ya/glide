//! What runs now, as the task window shows it: programs, their processes, and how to end them.
use crate::memory::Process;
use std::collections::{HashMap, HashSet};
use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Id = (u32, u64);

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: Id,
    /// Part of the whole processor.
    pub cpu: f32,
    pub own: u64,
    /// Bytes read and written in a second.
    pub data: f32,
    pub hung: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// The name of the file, in small letters.
    pub exe: String,
    pub cpu: f32,
    pub own: u64,
    pub data: f32,
    pub parts: Vec<Part>,
}

impl App {
    pub fn hung(&self) -> bool {
        self.parts.iter().any(|p| p.hung)
    }
}

/// What each had used the last time: work, bytes moved.
pub type Shot = HashMap<Id, (u64, u64)>;

pub fn gather(was: &Shot, all: &[Process], seconds: f32, cores: f32, hung: &HashSet<u32>) -> Vec<App> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<App> = vec![];
    for p in all.iter().filter(|p| p.pid != 0) {
        // One that is new since then: from its start on, but not what it did before we looked at all.
        let (cpu, moved) = was.get(&(p.pid, p.born)).copied().unwrap_or(if was.is_empty() { (p.cpu, p.moved) } else { (0, 0) });
        let s = seconds.max(0.05);
        let part = Part { id: (p.pid, p.born), cpu: (p.cpu.saturating_sub(cpu) as f32 / 1e7 / s / cores).min(1.0), own: p.own, data: p.moved.saturating_sub(moved) as f32 / s, hung: hung.contains(&p.pid) };
        let exe = p.name.to_lowercase();
        let i = *at.entry(exe).or_insert_with_key(|exe| {
            out.push(App { exe: exe.clone(), cpu: 0.0, own: 0, data: 0.0, parts: vec![] });
            out.len() - 1
        });
        let a = &mut out[i];
        (a.cpu, a.own, a.data) = ((a.cpu + part.cpu).min(1.0), a.own + part.own, a.data + part.data);
        a.parts.push(part);
    }
    out
}

pub fn shot(all: &[Process]) -> Shot {
    all.iter().map(|p| ((p.pid, p.born), (p.cpu, p.moved))).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Col {
    Name,
    Cpu,
    Memory,
    Data,
    Count,
}

/// A line of the list: which program, and which of its processes if it is one of those.
pub type Line = (usize, Option<usize>);

/// What is shown, in which order. `name`: how a program is called there.
pub fn lines(apps: &[App], query: &str, (col, down): (Col, bool), open: &HashSet<String>, name: impl Fn(&str) -> String) -> Vec<Line> {
    let q = query.trim().to_lowercase();
    let names: Vec<String> = apps.iter().map(|a| name(&a.exe).to_lowercase()).collect();
    let meant = |i: usize| q.is_empty() || names[i].contains(&q) || apps[i].exe.contains(&q) || apps[i].parts.iter().any(|p| p.id.0.to_string() == q);
    let mut order: Vec<usize> = (0..apps.len()).filter(|i| meant(*i)).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&apps[a], &apps[b]);
        let o = match col {
            Col::Name => names[b].cmp(&names[a]),
            Col::Cpu => x.cpu.total_cmp(&y.cpu),
            Col::Memory => x.own.cmp(&y.own),
            Col::Data => x.data.total_cmp(&y.data),
            Col::Count => x.parts.len().cmp(&y.parts.len()),
        };
        // The same place for those that are equal, or half the list would tremble.
        (if down { o.reverse() } else { o }).then_with(|| y.own.cmp(&x.own)).then_with(|| names[a].cmp(&names[b]))
    });
    let mut out = vec![];
    for i in order {
        out.push((i, None));
        if apps[i].parts.len() > 1 && open.contains(&apps[i].exe) {
            let mut parts: Vec<usize> = (0..apps[i].parts.len()).collect();
            parts.sort_by_key(|p| (std::cmp::Reverse(apps[i].parts[*p].own), apps[i].parts[*p].id));
            out.extend(parts.into_iter().map(|p| (i, Some(p))));
        }
    }
    out
}

/// Without these there is no Windows, or no way to see anything any more.
const NEVER: [&str; 17] = ["system", "registry", "secure system", "memory compression", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe", "svchost.exe", "dwm.exe", "fontdrvhost.exe", "sihost.exe", "vmmem", "msmpeng.exe"];

/// Why it may not be ended; `None`: it may.
pub fn never(exe: &str) -> Option<&'static str> {
    match exe {
        "glide.exe" => Some("This is Glide itself. Quit it from the menu at the top left."),
        e if NEVER.contains(&e) => Some("Windows needs this to run, so it cannot be ended here."),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ended {
    Yes,
    /// It was gone already, and somebody else may have its number now.
    Gone,
    Denied,
}

fn born(h: HANDLE) -> u64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, c, d] = &mut t;
    unsafe {
        let _ = GetProcessTimes(h, a, b, c, d);
    }
    (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64
}

/// At once, without asking it.
pub fn end(id: Id) -> Ended {
    unsafe {
        let h = match OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, id.0) {
            Ok(h) => h,
            Err(e) => return if e.code() == ERROR_INVALID_PARAMETER.to_hresult() { Ended::Gone } else { Ended::Denied },
        };
        let mut critical = windows::core::BOOL(0);
        let _ = IsProcessCritical(h, &mut critical);
        let r = match () {
            _ if born(h) != id.1 => Ended::Gone,
            // Windows would stop with a blue screen.
            _ if critical.as_bool() => Ended::Denied,
            _ if TerminateProcess(h, 1).is_ok() => Ended::Yes,
            _ => Ended::Denied,
        };
        let _ = CloseHandle(h);
        r
    }
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Windows one can close, of these processes. The desktop and the taskbar are none.
pub fn windows_of(pids: &[Id]) -> Vec<HWND> {
    let shell = |h: HWND| {
        let mut c = [0u16; 32];
        let n = unsafe { GetClassNameW(h, &mut c) }.max(0) as usize;
        ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&String::from_utf16_lossy(&c[..n]).as_str())
    };
    crate::apps::windows().into_iter().filter(|h| pids.iter().any(|p| p.0 == pid_of(*h)) && !shell(*h)).collect()
}

/// Processes with a window that does not answer any more.
pub fn hung() -> HashSet<u32> {
    crate::apps::windows().into_iter().filter(|h| unsafe { IsHungAppWindow(*h) }.as_bool()).map(pid_of).collect()
}

/// The file it runs from.
pub fn path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok().map(|_| String::from_utf16_lossy(&buf[..n as usize]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(name: &str, pid: u32, cpu: u64, own: u64, moved: u64) -> Process {
        Process { name: name.into(), own, pid, born: 1, cpu, session: 1, moved }
    }
    fn some() -> Vec<App> {
        let was = Shot::from([((1, 1), (0, 0)), ((2, 1), (10_000_000, 0)), ((3, 1), (0, 0)), ((4, 1), (0, 0))]);
        gather(&was, &[p("Web.exe", 1, 20_000_000, 500, 100), p("web.exe", 2, 30_000_000, 900, 100), p("Notes.exe", 3, 0, 800, 0), p("Audio.exe", 4, 8_000_000, 10, 9000), p("Idle", 0, 9, 9, 9)], 2.0, 4.0, &HashSet::from([2]))
    }

    #[test]
    fn processes_of_a_program_are_together() {
        let a = some();
        assert_eq!(a.iter().map(|a| (a.exe.as_str(), a.parts.len())).collect::<Vec<_>>(), [("web.exe", 2), ("notes.exe", 1), ("audio.exe", 1)]);
        assert_eq!((a[0].cpu, a[0].own, a[0].data, a[0].hung()), (0.5, 1400, 100.0, true));
        assert!(!a[1].hung());
        // The first look: what it did in all the time before is not its work of now.
        assert!(gather(&Shot::new(), &[p("a", 1, 1 << 40, 5, 1 << 40)], 1.0, 1.0, &HashSet::new())[0].cpu == 0.0);
    }

    #[test]
    fn order_search_and_open_programs() {
        let a = some();
        let by = |q: &str, s: (Col, bool), open: &[&str]| lines(&a, q, s, &open.iter().map(|o| o.to_string()).collect(), |e| e.replace(".exe", ""));
        let apps = |l: Vec<Line>| l.into_iter().map(|l| a[l.0].exe.as_str()).collect::<Vec<_>>();
        assert_eq!(apps(by("", (Col::Cpu, true), &[])), ["web.exe", "audio.exe", "notes.exe"]);
        assert_eq!(apps(by("", (Col::Memory, true), &[])), ["web.exe", "notes.exe", "audio.exe"]);
        assert_eq!(apps(by("", (Col::Memory, false), &[])), ["audio.exe", "notes.exe", "web.exe"]);
        assert_eq!(apps(by("", (Col::Data, true), &[])), ["audio.exe", "web.exe", "notes.exe"]);
        assert_eq!(apps(by("", (Col::Name, true), &[])), ["audio.exe", "notes.exe", "web.exe"]);
        assert_eq!(apps(by(" NOT", (Col::Cpu, true), &[])), ["notes.exe"]);
        // By its number, and only the whole number.
        assert_eq!(apps(by("2", (Col::Cpu, true), &[])), ["web.exe"]);
        assert!(by("nothing like it", (Col::Cpu, true), &[]).is_empty());
        // One with a single process has nothing to open.
        assert_eq!(by("", (Col::Cpu, true), &["web.exe", "notes.exe"]), [(0, None), (0, Some(1)), (0, Some(0)), (2, None), (1, None)]);
    }

    #[test]
    fn windows_itself_is_safe() {
        for e in ["csrss.exe", "winlogon.exe", "svchost.exe", "dwm.exe", "lsass.exe", "system", "glide.exe"] {
            assert!(never(e).is_some(), "{e}");
        }
        assert!(never("firefox.exe").is_none() && never("explorer.exe").is_none());
    }

    #[test]
    fn ends_the_right_one_and_only_that() {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("cmd.exe").args(["/d", "/q", "/c", "set /p x="]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).creation_flags(0x0800_0000).spawn().unwrap();
        let born = crate::memory::raw().iter().find(|p| p.pid == c.id()).unwrap().born;
        // The number was given to another one meanwhile.
        assert_eq!(end((c.id(), born + 1)), Ended::Gone);
        assert!(c.try_wait().unwrap().is_none());
        assert_eq!(end((c.id(), born)), Ended::Yes);
        assert_eq!(c.wait().unwrap().code(), Some(1));
        // The heart of Windows.
        assert_eq!(end((4, 0)), Ended::Denied);
    }
}
