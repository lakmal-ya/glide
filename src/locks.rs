//! Who is using this file? Asked for a file or everything in a folder.
//!
//! Two ways, because neither is enough. Windows can be asked file by file who has it open: that
//! knows everything, also programs that run from it, but takes some hundredths of a second for each.
//! And the open files of every program can be gone through: that is quick however large the folder
//! is, but works only for programs of the same user. A handle that is made for it may read nothing
//! but the name, so nobody else is disturbed.
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;

windows::core::link!("ntdll.dll" "system" fn NtQuerySystemInformation(class: u32, out: *mut u8, size: u32, need: *mut u32) -> i32);
windows::core::link!("ntdll.dll" "system" fn NtQueryInformationFile(file: HANDLE, status: *mut [usize; 2], out: *mut u8, size: u32, class: u32) -> i32);
/// FileProcessIdsUsingFileInformation
const USERS: u32 = 47;
/// A folder may hold a million things; so many are asked, and no longer than this.
const MOST: usize = 50_000;
const TIME: Duration = Duration::from_secs(3);
/// Paths told for each program.
const PATHS: usize = 3;
/// Windows answers about some pipes only when somebody writes into them. So long is waited, then the next is asked.
const STUCK: Duration = Duration::from_millis(20);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Process, how many of the files it has open, and the first few of them.
    pub who: Vec<(u32, usize, Vec<String>)>,
    pub looked: usize,
    /// Windows did not let us ask about so many.
    pub denied: usize,
    /// There was more than there was time for.
    pub cut: bool,
}

fn open(path: &Path) -> Option<HANDLE> {
    // Longer paths than 260 letters need the other way to write them.
    let text = path.as_os_str();
    let long = text.len() > 240 && !text.to_string_lossy().starts_with(r"\\");
    let wide: Vec<u16> = if long { r"\\?\".encode_utf16().collect() } else { vec![] }.into_iter().chain(text.encode_wide()).chain([0]).collect();
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    unsafe { CreateFileW(PCWSTR(wide.as_ptr()), FILE_READ_ATTRIBUTES.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None).ok() }
}

/// The real path, whatever links or letters led there.
fn path_of(h: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, Default::default()) } as usize;
    if n > buf.len() {
        buf = vec![0; n + 1];
        n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, Default::default()) } as usize;
    }
    (n > 0 && n <= buf.len()).then(|| String::from_utf16_lossy(&buf[..n]).trim_start_matches(r"\\?\").to_string())
}

/// `p` itself or something in it.
fn within(p: &str, folder: &str) -> bool {
    let (p, folder) = (p.to_lowercase(), folder.to_lowercase());
    let folder = folder.trim_end_matches('\\');
    p.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The processes that have it open, from Windows itself.
fn users(path: &Path) -> Option<Vec<u32>> {
    unsafe {
        let h = open(path)?;
        let mut buf = vec![0usize; 128];
        let mut out = None;
        for _ in 0..4 {
            let mut status = [0usize; 2];
            let r = NtQueryInformationFile(h, &mut status, buf.as_mut_ptr() as _, (buf.len() * size_of::<usize>()) as u32, USERS);
            if r >= 0 {
                let n = (*(buf.as_ptr() as *const u32) as usize).min(buf.len() - 1);
                let me = std::process::id();
                out = Some(buf[1..=n].iter().map(|p| *p as u32).filter(|p| *p != me).collect());
                break;
            }
            // Too small, in one of the ways Windows says so.
            if ![0xC0000004u32, 0x80000005, 0xC0000023].contains(&(r as u32)) {
                break;
            }
            buf = vec![0; buf.len() * 8];
        }
        let _ = CloseHandle(h);
        out
    }
}

/// SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    object: usize,
    pid: usize,
    handle: usize,
    access: u32,
    trace: u16,
    kind: u16,
    attributes: u32,
    reserved: u32,
}

/// Every open file of the other programs: process and handle.
fn handles() -> Vec<(u32, usize)> {
    const ALL: u32 = 64;
    let Some(own) = open(&std::env::temp_dir()) else { return vec![] };
    let mut buf: Vec<usize> = vec![0; 1 << 20];
    let mut out = vec![];
    for _ in 0..4 {
        let mut need = 0;
        let r = unsafe { NtQuerySystemInformation(ALL, buf.as_mut_ptr() as _, (buf.len() * size_of::<usize>()) as u32, &mut need) };
        if r as u32 == 0xC0000004 {
            // More are opened all the time.
            buf = vec![0; need as usize / size_of::<usize>() + (1 << 17)];
            continue;
        }
        if r >= 0 {
            let n = buf[0].min((buf.len() - 2) * size_of::<usize>() / size_of::<Entry>());
            let all = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(2) as *const Entry, n) };
            let me = std::process::id() as usize;
            // Which number means "file" is different in each Windows: it is that of ours.
            if let Some(kind) = all.iter().find(|e| e.pid == me && e.handle == own.0 as usize).map(|e| e.kind) {
                out = all.iter().filter(|e| e.kind == kind && e.pid != me).map(|e| (e.pid as u32, e.handle)).collect();
            }
        }
        break;
    }
    unsafe {
        let _ = CloseHandle(own);
    }
    out
}

struct Scan {
    all: Vec<(u32, usize)>,
    next: AtomicUsize,
    hits: Mutex<Vec<(u32, String)>>,
}

fn go_through(scan: Arc<Scan>, folder: String) {
    let mut last: Option<(u32, Option<HANDLE>)> = None;
    let close = |h: Option<HANDLE>| {
        if let Some(h) = h {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    };
    while let Some(&(pid, handle)) = scan.all.get(scan.next.fetch_add(1, SeqCst)) {
        unsafe {
            if last.is_none_or(|l| l.0 != pid) {
                close(last.take().and_then(|l| l.1));
                last = Some((pid, OpenProcess(PROCESS_DUP_HANDLE, false, pid).ok()));
            }
            let Some((_, Some(from))) = last else { continue };
            let mut h = HANDLE::default();
            // Without any rights: it can be asked for its name, and that is all.
            if DuplicateHandle(from, HANDLE(handle as _), GetCurrentProcess(), &mut h, 0, false, Default::default()).is_ok() {
                if let Some(p) = (GetFileType(h) == FILE_TYPE_DISK).then(|| path_of(h)).flatten().filter(|p| within(p, &folder)) {
                    scan.hits.lock().unwrap().push((pid, p));
                }
                let _ = CloseHandle(h);
            }
        }
    }
    close(last.and_then(|l| l.1));
}

/// Open files below `folder`, of the programs of this user.
fn scan(folder: &str) -> Vec<(u32, String)> {
    let scan = Arc::new(Scan { all: handles(), next: AtomicUsize::new(0), hits: Mutex::default() });
    let start = || {
        let (s, f) = (scan.clone(), folder.to_string());
        std::thread::Builder::new().stack_size(256 << 10).spawn(move || go_through(s, f)).ok()
    };
    let end = Instant::now() + TIME;
    let mut now = start();
    let (mut at, mut since) = (0, Instant::now());
    while now.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(3));
        let n = scan.next.load(SeqCst);
        if n != at {
            (at, since) = (n, Instant::now());
        } else if since.elapsed() > STUCK {
            // That thread waits for a pipe. Another goes on behind it; the first ends when the pipe does.
            now = start();
            since = Instant::now();
        }
    }
    // Whoever still waits must not go on.
    scan.next.store(usize::MAX / 2, SeqCst);
    let hits = std::mem::take(&mut *scan.hits.lock().unwrap());
    hits
}

#[derive(Default)]
struct Shared {
    todo: VecDeque<PathBuf>,
    /// Taken out and not finished: a folder may bring more.
    busy: usize,
    found: Found,
    who: HashMap<u32, BTreeSet<String>>,
}

/// Each question takes Windows some hundredths of a second, as it goes through all programs;
/// so several are asked at a time.
pub fn find(path: &Path) -> Found {
    // The real name, so that both ways tell the same.
    let real = open(path).and_then(|h| {
        let p = path_of(h);
        unsafe {
            let _ = CloseHandle(h);
        }
        p
    });
    let path = &real.as_ref().map_or(path.to_path_buf(), PathBuf::from);
    let end = Instant::now() + TIME;
    let all = Mutex::new(Shared { todo: [path.to_path_buf()].into(), ..Default::default() });
    let work = || {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        loop {
            let mut s = all.lock().unwrap();
            if Instant::now() > end || s.found.looked >= MOST {
                s.found.cut |= !s.todo.is_empty();
                return;
            }
            let Some(p) = s.todo.pop_front() else {
                if s.busy == 0 {
                    return;
                }
                drop(s);
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            s.busy += 1;
            s.found.looked += 1;
            drop(s);
            let pids = users(&p);
            // Not through a link: that is somewhere else, and may lead back here.
            let more: Vec<PathBuf> = if p.symlink_metadata().is_ok_and(|m| m.is_dir()) { std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).collect() } else { vec![] };
            let mut s = all.lock().unwrap();
            s.busy -= 1;
            s.found.denied += pids.is_none() as usize;
            for pid in pids.unwrap_or_default() {
                s.who.entry(pid).or_default().insert(p.to_string_lossy().into_owned());
            }
            s.todo.extend(more);
        }
    };
    // A file needs no company.
    let threads = if path.is_dir() { std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8) } else { 1 };
    let quick = std::thread::scope(|s| {
        (0..threads).for_each(|_| drop(s.spawn(work)));
        if threads > 1 { scan(&path.to_string_lossy()) } else { vec![] }
    });
    let s = all.into_inner().unwrap();
    let (mut found, mut who) = (s.found, s.who);
    for (pid, p) in quick {
        who.entry(pid).or_default().insert(p);
    }
    // In order, or the list would jump from one look to the next.
    let who: BTreeMap<u32, BTreeSet<String>> = who.into_iter().collect();
    found.who = who.into_iter().map(|(pid, all)| (pid, all.len(), all.into_iter().take(PATHS).collect())).collect();
    found.who.sort_by_key(|w| std::cmp::Reverse(w.1));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("glide-unit-tests").join(format!("locks-{name}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("deep")).unwrap();
        d
    }
    /// A program that waits until its input is closed. Its output goes to `to`, its folder is `at`.
    fn holder(to: Option<&Path>, at: &Path) -> std::process::Child {
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/q", "/c", "set /p x="]).current_dir(at).stdin(Stdio::piped()).stdout(Stdio::null()).creation_flags(0x0800_0000);
        if let Some(t) = to {
            c.stdout(std::fs::File::create(t).unwrap());
        }
        c.spawn().unwrap()
    }

    #[test]
    fn finds_who_has_a_file_open() {
        let d = folder("file");
        let (open, free) = (d.join("deep").join("open.txt"), d.join("free.txt"));
        std::fs::write(&free, "x").unwrap();
        let mut c = holder(Some(&open), &std::env::temp_dir());
        let has = |f: &Found| f.who.iter().any(|w| w.0 == c.id());
        let (one, all, other) = (find(&open), find(&d), find(&free));
        let named = one.who.iter().any(|w| w.2.len() == 1 && w.2[0].ends_with(r"\deep\open.txt"));
        let (a, b, x) = (has(&one), has(&all), has(&other));
        drop(c.stdin.take());
        c.wait().unwrap();
        let after = find(&open);
        std::fs::remove_dir_all(&d).unwrap();
        assert!(a && named, "the file: {one:?}");
        assert!(b && all.looked == 4, "its folder: {all:?}");
        assert!(!x, "a file nobody uses: {other:?}");
        assert!(after.who.is_empty(), "after it was closed: {after:?}");
    }

    /// The usual reason why a folder cannot be deleted: a terminal is in it.
    #[test]
    fn finds_who_is_in_a_folder() {
        let d = folder("in");
        let mut c = holder(None, &d.join("deep"));
        let f = find(&d);
        let ok = f.who.iter().any(|w| w.0 == c.id());
        drop(c.stdin.take());
        c.wait().unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        assert!(ok, "{f:?}");
    }

    /// Larger than there is time for: the quick way has to find it.
    #[test]
    fn finds_an_open_file_by_its_program() {
        let d = folder("quick");
        let mut c = holder(Some(&d.join("deep").join("open.txt")), &std::env::temp_dir());
        let t = Instant::now();
        let hits = scan(&path_of(open(&d).unwrap()).unwrap());
        let took = t.elapsed();
        let ok = hits.iter().any(|h| h.0 == c.id() && h.1.ends_with("open.txt"));
        drop(c.stdin.take());
        c.wait().unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        println!("{} open files in {took:?}", handles().len());
        assert!(ok, "{hits:?}");
    }

    #[test]
    fn a_folder_with_a_similar_name_is_another_one() {
        assert!(within(r"C:\Work\a.txt", r"c:\work") && within(r"C:\Work", r"C:\Work\") && within(r"C:\x", r"C:\"));
        assert!(!within(r"C:\Workshop\a.txt", r"C:\Work") && !within(r"D:\Work", r"C:\Work"));
    }

    #[test]
    fn finds_a_running_program_and_survives_nothing() {
        let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        println!("{:?}", find(&shell));
        let none = find(Path::new(r"C:\there is no such file"));
        assert_eq!((none.who.len(), none.denied), (0, 1));
    }

    #[test]
    #[ignore = "only to see how long it takes"]
    fn pace() {
        let t = Instant::now();
        let f = find(Path::new(env!("CARGO_MANIFEST_DIR")));
        println!("{} things in {:?}, {} denied, {} programs", f.looked, t.elapsed(), f.denied, f.who.len());
    }
}
