//! The names of all files, for the search box: read once, then Windows says what changes.
//!
//! Only names and folders are kept, in memory alone; nothing is written down or sent anywhere, and
//! no file is opened. Left out: Windows itself, installed programs, what is hidden, and folders
//! that tools fill by the thousand.
use crate::app::{post, Msg};
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::*;

const NONE: u32 = u32::MAX;
/// More than anybody can look through; keeps the memory small.
const MOST: usize = 500_000;
/// At the top of a drive.
const SYSTEM: [&str; 8] = ["windows", "windows.old", "program files", "program files (x86)", "programdata", "perflogs", "recovery", "system volume information"];
/// Anywhere.
const JUNK: [&str; 2] = ["node_modules", "__pycache__"];
/// These only next to a file that says what they are.
const MADE: [(&str, &str); 4] = [("target", "cargo.toml"), ("target", "pom.xml"), ("vendor", "composer.json"), ("vendor", "go.mod")];

#[derive(Clone, Copy)]
struct Entry {
    at: u32,
    parent: u32,
    len: u16,
    folder: bool,
    gone: bool,
}

#[derive(Default)]
struct Index {
    names: Vec<u8>,
    all: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub folder: bool,
}

impl File {
    pub fn name(&self) -> &str {
        self.path.rsplit('\\').next().unwrap_or(&self.path)
    }
    /// The folder it lies in, short: what comes last says the most.
    pub fn place(&self) -> String {
        let mut p: Vec<&str> = self.path.split('\\').collect();
        p.pop();
        match p.len() {
            0..=2 => p.join("\\"),
            n => p[n - 2..].join(" › "),
        }
    }
}

static INDEX: RwLock<Index> = RwLock::new(Index { names: vec![], all: vec![] });

/// Is `word` (in small letters) in the name, and where? ASCII letters match in either case;
/// other scripts are compared letter by letter only if the word has some.
fn position(name: &[u8], word: &[u8]) -> Option<usize> {
    let (&first, rest) = word.split_first()?;
    if name.len() < word.len() {
        return None;
    }
    (0..=name.len() - word.len()).find(|&i| name[i].to_ascii_lowercase() == first && name[i + 1..i + word.len()].eq_ignore_ascii_case(rest))
}
fn has(name: &[u8], word: &str) -> bool {
    position(name, word.as_bytes()).is_some() || !word.is_ascii() && String::from_utf8_lossy(name).to_lowercase().contains(word)
}

/// How well the name alone fits; `None` if the whole text is not in it.
fn fits(name: &[u8], text: &str) -> Option<i32> {
    let at = match position(name, text.as_bytes()) {
        Some(i) => i,
        None => return has(name, text).then_some(150),
    };
    let stem = name.iter().rposition(|b| *b == b'.').filter(|i| *i > 0).unwrap_or(name.len());
    Some(match at {
        0 if text.len() == name.len() || text.len() == stem => 400,
        0 => 300,
        i if !name[i - 1].is_ascii_alphanumeric() && name[i - 1] < 128 => 200,
        _ => 150,
    })
}

impl Index {
    fn name(&self, e: &Entry) -> &[u8] {
        &self.names[e.at as usize..e.at as usize + e.len as usize]
    }
    fn add(&mut self, name: &str, parent: u32, folder: bool) -> u32 {
        let e = Entry { at: self.names.len() as u32, parent, len: name.len() as u16, folder, gone: false };
        self.names.extend_from_slice(name.as_bytes());
        self.all.push(e);
        self.all.len() as u32 - 1
    }
    /// The folders above, the nearest first; `None` if one of them is gone.
    fn above(&self, e: &Entry) -> Option<Vec<u32>> {
        let (mut out, mut p) = (vec![], e.parent);
        while p != NONE {
            let f = &self.all[p as usize];
            if f.gone {
                return None;
            }
            out.push(p);
            p = f.parent;
        }
        Some(out)
    }
    fn path(&self, i: u32) -> Option<String> {
        let e = &self.all[i as usize];
        let mut parts: Vec<_> = self.above(e)?.into_iter().rev().map(|p| String::from_utf8_lossy(self.name(&self.all[p as usize]))).collect();
        parts.push(String::from_utf8_lossy(self.name(e)));
        Some(parts.join("\\"))
    }
    fn child(&self, parent: u32, name: &str) -> Option<u32> {
        self.all.iter().position(|e| e.parent == parent && !e.gone && e.folder && self.name(e).eq_ignore_ascii_case(name.as_bytes())).map(|i| i as u32)
    }

    fn find(&self, text: &str, most: usize) -> Vec<File> {
        let text = text.trim().to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        if text.chars().count() < 2 || words.is_empty() {
            return vec![];
        }
        let mut best: Vec<(i32, u32)> = vec![];
        for (i, e) in self.all.iter().enumerate() {
            // A drive is no file.
            if e.gone || e.parent == NONE {
                continue;
            }
            let name = self.name(e);
            let mut score = match fits(name, &text) {
                Some(s) => s,
                None if words.len() > 1 && words.iter().any(|w| has(name, w)) => 0,
                None => continue,
            };
            let Some(above) = self.above(e) else { continue };
            if score == 0 {
                // Each word in the name or in a folder above: "invoice march" finds March\invoice.pdf.
                let missing: Vec<&&str> = words.iter().filter(|w| !has(name, w)).collect();
                if !missing.iter().all(|w| above.iter().any(|p| has(self.name(&self.all[*p as usize]), w))) {
                    continue;
                }
                score = if missing.is_empty() { 120 } else { 100 };
            }
            score += 10 * e.folder as i32 - 3 * (above.len() as i32).min(10) - (name.len() as i32 / 4).min(25);
            if best.len() < most || score > best[best.len() - 1].0 {
                let at = best.partition_point(|b| b.0 >= score);
                best.insert(at, (score, i as u32));
                best.truncate(most);
            }
        }
        best.into_iter().filter_map(|(_, i)| Some(File { path: self.path(i)?, folder: self.all[i as usize].folder })).collect()
    }
}

/// The best files for what was typed. Fast enough for every key.
pub fn find(text: &str, most: usize) -> Vec<File> {
    INDEX.read().map(|x| x.find(text, most)).unwrap_or_default()
}

fn wide(path: &str) -> HSTRING {
    HSTRING::from(format!(r"\\?\{path}"))
}

/// What is in a folder and wanted: name, and whether it is a folder.
fn list(path: &str) -> Option<Vec<(String, bool)>> {
    let mut d = WIN32_FIND_DATAW::default();
    let mut out: Vec<(String, bool)> = vec![];
    unsafe {
        let h = FindFirstFileExW(&wide(&format!("{path}\\*")), FindExInfoBasic, &mut d as *mut _ as _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH).ok()?;
        loop {
            let a = d.dwFileAttributes;
            let n = d.cFileName.iter().position(|c| *c == 0).unwrap_or(d.cFileName.len());
            let name = String::from_utf16_lossy(&d.cFileName[..n]);
            let folder = a & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            // Links would lead round in circles; the folders of a cloud drive are no links.
            let link = a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && matches!(d.dwReserved0, 0xA000_0003 | 0xA000_000C);
            if a & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) == 0 && !(folder && link) && !junk(&name) {
                out.push((name, folder));
            }
            if FindNextFileW(h, &mut d).is_err() {
                break;
            }
        }
        let _ = FindClose(h);
    }
    let there: Vec<&str> = MADE.iter().filter(|m| out.iter().any(|o| !o.1 && o.0.eq_ignore_ascii_case(m.1))).map(|m| m.0).collect();
    out.retain(|o| !(o.1 && there.iter().any(|t| o.0.eq_ignore_ascii_case(t))));
    if path.len() == 2 {
        out.retain(|o| !(o.1 && SYSTEM.iter().any(|s| o.0.eq_ignore_ascii_case(s))));
    }
    Some(out)
}

fn junk(name: &str) -> bool {
    name.starts_with(['.', '$']) || JUNK.iter().any(|j| name.eq_ignore_ascii_case(j))
}

/// Everything below a folder that is in the index already.
fn scan(x: &mut Index, from: u32, path: String) {
    let mut open = vec![(from, path)];
    while let Some((id, path)) = open.pop() {
        for (name, folder) in list(&path).unwrap_or_default() {
            if x.all.len() >= MOST {
                return;
            }
            let i = x.add(&name, id, folder);
            if folder {
                open.push((i, format!("{path}\\{name}")));
            }
        }
    }
}

/// Built-in drives. One on USB is left alone: a watched drive cannot be taken out safely.
fn drives() -> Vec<String> {
    let bits = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| bits >> i & 1 == 1).map(|i| format!("{}:", (b'A' + i) as char)).filter(|d| unsafe { GetDriveTypeW(&HSTRING::from(format!("{d}\\"))) } == 3 && !usb(d)).collect()
}

fn usb(drive: &str) -> bool {
    unsafe {
        let Ok(h) = CreateFileW(&HSTRING::from(format!(r"\\.\{drive}")), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None) else { return false };
        // IOCTL_STORAGE_QUERY_PROPERTY, the plain question; the kind of the bus is at 28 of the answer.
        let (ask, mut out, mut n) = ([0u32; 3], [0u32; 256], 0);
        let ok = DeviceIoControl(h, 0x002D_1400, Some(ask.as_ptr() as _), 12, Some(out.as_mut_ptr() as _), size_of_val(&out) as u32, Some(&mut n), None).is_ok();
        let _ = CloseHandle(h);
        ok && n >= 32 && out[7] == 7
    }
}

/// One folder Windows tells us about.
struct Watch {
    folder: HANDLE,
    path: String,
    deep: bool,
    buf: Vec<u32>,
    state: OVERLAPPED,
}

impl Watch {
    /// The next changes, please. The box this lies in must not move until they came.
    fn ask(&mut self) -> bool {
        self.state = OVERLAPPED::default();
        unsafe { ReadDirectoryChangesW(self.folder, self.buf.as_mut_ptr() as _, (self.buf.len() * 4) as u32, self.deep, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME, None, Some(&mut self.state), None) }.is_ok()
    }
}

/// The names in an answer of so many bytes, relative to the folder.
fn changes(buf: &[u32], bytes: usize) -> Vec<String> {
    let (mut out, mut at) = (vec![], 0);
    while at + 12 <= bytes.min(buf.len() * 4) {
        let len = buf[at / 4 + 2] as usize;
        if at + 12 + len > buf.len() * 4 {
            break;
        }
        let name = unsafe { std::slice::from_raw_parts((buf.as_ptr() as *const u8).add(at + 12) as *const u16, len / 2) };
        out.push(String::from_utf16_lossy(name));
        match buf[at / 4] {
            0 => break,
            n => at += n as usize,
        }
    }
    out
}

struct Keeper {
    port: HANDLE,
    watches: Vec<Option<Box<Watch>>>,
    /// Folders that are watched without what is below; each folder in them is watched by itself.
    /// That keeps the noise of Windows and of hidden folders out.
    shallow: Vec<String>,
}

impl Keeper {
    fn watch(&mut self, x: &Index, id: u32) {
        let Some(path) = x.path(id) else { return };
        let deep = !self.shallow.iter().any(|s| s.eq_ignore_ascii_case(&path));
        if !self.watches.iter().flatten().any(|w| w.path.eq_ignore_ascii_case(&path)) {
            unsafe {
                let name = if path.len() == 2 { HSTRING::from(format!("{path}\\")) } else { wide(&path) };
                let Ok(folder) = CreateFileW(&name, FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, None) else { return };
                let mut w = Box::new(Watch { folder, path, deep, buf: vec![0; if deep { 16 << 10 } else { 2 << 10 }], state: Default::default() });
                if CreateIoCompletionPort(folder, Some(self.port), self.watches.len(), 0).is_err() || !w.ask() {
                    let _ = CloseHandle(folder);
                    return;
                }
                self.watches.push(Some(w));
            }
        }
        if !deep {
            let below: Vec<u32> = (0..x.all.len() as u32).filter(|i| x.all[*i as usize].parent == id && x.all[*i as usize].folder && !x.all[*i as usize].gone).collect();
            below.into_iter().for_each(|i| self.watch(x, i));
        }
    }
}

/// The nearest folder of a path that is known, and the path of it.
fn nearest(x: &Index, path: &str, seen: &mut HashMap<String, Option<u32>>) -> Option<u32> {
    let mut at = None;
    let mut so_far = String::new();
    for part in path.split('\\') {
        if !so_far.is_empty() {
            so_far.push('\\');
        }
        so_far.push_str(part);
        let next = *seen.entry(so_far.to_lowercase()).or_insert_with(|| x.child(at.unwrap_or(NONE), part));
        match next {
            Some(i) => at = Some(i),
            None => break,
        }
    }
    at
}

/// Reads one folder again: what went is marked, what came is added with all below it.
fn again(id: u32) {
    let Some(path) = INDEX.read().ok().and_then(|x| x.path(id)) else { return };
    // Not there any more: its own folder will tell.
    let Some(now) = list(&path) else { return };
    let Ok(x) = INDEX.read() else { return };
    let mut now: HashSet<(String, bool)> = now.into_iter().collect();
    let went: Vec<usize> = (0..x.all.len()).filter(|i| x.all[*i].parent == id && !x.all[*i].gone).filter(|i| !now.remove(&(String::from_utf8_lossy(x.name(&x.all[*i])).into_owned(), x.all[*i].folder))).collect();
    drop(x);
    // New folders are read before anybody has to wait for the lock.
    let mut fresh = Index::default();
    for (name, folder) in now {
        let i = fresh.add(&name, NONE, folder);
        if folder {
            scan(&mut fresh, i, format!("{path}\\{name}"));
        }
    }
    let Ok(mut x) = INDEX.write() else { return };
    went.into_iter().for_each(|i| x.all[i].gone = true);
    let (names, all) = (x.names.len() as u32, x.all.len() as u32);
    if x.all.len() + fresh.all.len() > MOST {
        return;
    }
    room(&mut x.names, fresh.names.len());
    room(&mut x.all, fresh.all.len());
    x.names.extend_from_slice(&fresh.names);
    x.all.extend(fresh.all.into_iter().map(|e| Entry { at: e.at + names, parent: if e.parent == NONE { id } else { e.parent + all }, ..e }));
}

/// Room for so many more and a few after them. Left to itself a full list becomes twice as
/// large, and with every file of the computer in it that is a lot for one new name.
fn room<T>(v: &mut Vec<T>, more: usize) {
    if v.capacity() - v.len() < more {
        v.reserve_exact(more + v.len() / 40 + 64);
    }
}

fn read(drives: &[String]) -> Index {
    let mut x = Index::default();
    for d in drives {
        let id = x.add(d, NONE, true);
        scan(&mut x, id, d.clone());
    }
    x.names.shrink_to_fit();
    x.all.shrink_to_fit();
    x
}

fn keep(drives: Vec<String>, home: String) {
    let Ok(port) = (unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }) else { return };
    let mut shallow = drives.clone();
    // C:\Users as well.
    shallow.extend(home.rsplit_once('\\').map(|h| h.0.to_string()));
    shallow.push(home);
    let mut k = Keeper { port, watches: vec![], shallow };
    // Watched first, then read: what changes in between waits in the port.
    let mut top = Index::default();
    for d in &drives {
        let mut open = vec![(top.add(d, NONE, true), d.clone())];
        while let Some((id, path)) = open.pop() {
            for (name, _) in list(&path).unwrap_or_default().into_iter().filter(|l| l.1) {
                let (i, path) = (top.add(&name, id, true), format!("{path}\\{name}"));
                if k.shallow.iter().any(|s| s.eq_ignore_ascii_case(&path)) {
                    open.push((i, path));
                }
            }
        }
    }
    (0..top.all.len() as u32).filter(|i| top.all[*i as usize].parent == NONE).for_each(|i| k.watch(&top, i));
    drop(top);
    let mut first = true;
    loop {
        let fresh = read(&drives);
        let size = fresh.all.len();
        if let Ok(mut x) = INDEX.write() {
            *x = fresh;
        }
        if std::mem::take(&mut first) {
            post(Msg::Files);
        }
        let read_at = Instant::now();
        follow(&mut k, size);
        // Too much changed at once. Not more often than every other minute.
        std::thread::sleep(Duration::from_secs(120).saturating_sub(read_at.elapsed()));
    }
}

/// Comes back when everything has to be read again.
fn follow(k: &mut Keeper, size: usize) {
    let mut dirty: HashSet<String> = HashSet::new();
    let mut since = Instant::now();
    loop {
        let (mut bytes, mut key, mut state) = (0u32, 0usize, std::ptr::null_mut());
        let wait = if dirty.is_empty() { INFINITE } else { 400 };
        let ok = unsafe { GetQueuedCompletionStatus(k.port, &mut bytes, &mut key, &mut state, wait) }.is_ok();
        if !state.is_null() {
            let Some(w) = k.watches.get_mut(key).and_then(|w| w.as_mut()) else { continue };
            let names = if ok { changes(&w.buf, bytes as usize) } else { vec![] };
            let (path, lost) = (w.path.clone(), ok && bytes == 0);
            if !w.ask() || !ok {
                // The folder itself is gone.
                if let Some(w) = k.watches[key].take() {
                    unsafe {
                        let _ = CancelIoEx(w.folder, Some(&w.state));
                        let _ = CloseHandle(w.folder);
                    }
                    // Windows may still write into it; a few KB are the price for being sure.
                    std::mem::forget(w);
                }
            }
            if lost {
                return;
            }
            if dirty.is_empty() {
                since = Instant::now();
            }
            for n in names.iter().filter(|n| !n.split('\\').any(junk)) {
                let full = format!("{path}\\{n}");
                dirty.extend(full.rsplit_once('\\').map(|p| p.0.to_string()));
            }
            // While more is coming, wait; but not forever.
            if since.elapsed() < Duration::from_secs(3) {
                continue;
            }
        }
        if dirty.is_empty() {
            continue;
        }
        let ids: HashSet<u32> = {
            let Ok(x) = INDEX.read() else { return };
            let mut seen = HashMap::new();
            dirty.drain().filter_map(|p| nearest(&x, &p, &mut seen)).collect()
        };
        ids.iter().for_each(|i| again(*i));
        let Ok(x) = INDEX.read() else { return };
        for i in ids {
            if x.path(i).is_some_and(|p| k.shallow.iter().any(|s| s.eq_ignore_ascii_case(&p))) {
                k.watch(&x, i);
            }
        }
        // What is gone still takes room.
        if x.all.len() > size + size / 4 + 20_000 {
            return;
        }
    }
}

pub fn start() {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let _ = std::thread::Builder::new().name("files".into()).spawn(move || {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        // Whatever starts together with Windows has the disk first.
        std::thread::sleep(Duration::from_secs(2));
        keep(drives(), home);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_more_name_does_not_double_the_list() {
        let mut v = vec![0u8; 100_000];
        room(&mut v, 1);
        assert!(v.capacity() > 100_000 && v.capacity() < 103_000);
        let c = v.capacity();
        room(&mut v, 10);
        assert_eq!(v.capacity(), c);
    }
    fn small() -> Index {
        let mut x = Index::default();
        let c = x.add("C:", NONE, true);
        let docs = x.add("Documents", c, true);
        let march = x.add("March", docs, true);
        x.add("Invoice.pdf", march, false);
        x.add("old invoice list.xlsx", docs, false);
        x.add("reinvoiced.txt", docs, false);
        x.add("නව ලිපිය.docx", docs, false);
        x.add("ÜBER uns.txt", docs, false);
        x
    }
    fn names(x: &Index, q: &str) -> Vec<String> {
        x.find(q, 9).iter().map(|f| f.name().to_string()).collect()
    }
    #[test]
    fn best_names_first() {
        let x = small();
        assert_eq!(names(&x, "invoice"), ["Invoice.pdf", "old invoice list.xlsx", "reinvoiced.txt"]);
        assert_eq!(x.find("INVOICE.PDF", 9)[0].path, r"C:\Documents\March\Invoice.pdf");
        assert_eq!(x.find("invoice", 1)[0].place(), "Documents › March");
        assert_eq!(names(&x, "list old"), ["old invoice list.xlsx"]);
        assert_eq!(names(&x, "invoice march"), ["Invoice.pdf"]);
        assert_eq!(names(&x, "ලිපිය"), ["නව ලිපිය.docx"]);
        assert_eq!(names(&x, "über"), ["ÜBER uns.txt"]);
        assert!(names(&x, "i").is_empty() && names(&x, "zz").is_empty() && names(&x, "c:").is_empty());
    }
    #[test]
    fn what_is_in_a_folder_that_went_is_gone() {
        let mut x = small();
        x.all[2].gone = true;
        assert_eq!(names(&x, "invoice"), ["old invoice list.xlsx", "reinvoiced.txt"]);
    }
    #[test]
    fn a_path_leads_to_the_nearest_known_folder() {
        let x = small();
        let mut seen = HashMap::new();
        assert_eq!(nearest(&x, r"c:\documents\MARCH", &mut seen), Some(2));
        assert_eq!(nearest(&x, r"C:\Documents\new\deep", &mut seen), Some(1));
        assert_eq!(nearest(&x, r"D:\x", &mut seen), None);
    }
    #[test]
    fn leaves_out_what_tools_make() {
        let d = std::env::temp_dir().join(format!("glide-index-{}", std::process::id()));
        for f in ["target", "node_modules", ".git", "src"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        let get = || {
            let mut l = list(d.to_str().unwrap()).unwrap();
            l.sort();
            l.into_iter().map(|l| l.0).collect::<Vec<_>>()
        };
        assert_eq!(get(), ["src", "target"]);
        std::fs::write(d.join("Cargo.toml"), "").unwrap();
        assert_eq!(get(), ["Cargo.toml", "src"]);
        let _ = std::fs::remove_dir_all(d);
    }
    /// The files of this laptop: how long, how many, how much; then one that comes, moves and goes.
    #[test]
    #[ignore]
    fn this_laptop() {
        let t = Instant::now();
        let d = drives();
        let x = read(&d);
        println!("{d:?} {} entries, {} KB, read in {:?}", x.all.len(), (x.names.capacity() + x.all.capacity() * size_of::<Entry>()) >> 10, t.elapsed());
        *INDEX.write().unwrap() = x;
        for q in ["re", "readme", "cargo toml", "e", "main rs glide", "qqqq", "package.json"] {
            let t = Instant::now();
            let n = find(q, 8).len();
            println!("{q:?}: {n} in {:?}", t.elapsed());
        }
        let home = std::env::var("USERPROFILE").unwrap();
        start();
        std::thread::sleep(Duration::from_secs(12));
        let name = format!("glide-probe-{}", std::process::id());
        let wait = |what: &str, want: usize| {
            let t = Instant::now();
            while find(what, 9).len() != want && t.elapsed() < Duration::from_secs(6) {
                std::thread::sleep(Duration::from_millis(20));
            }
            println!("{what}: {} after {:?}", find(what, 9).len(), t.elapsed());
            assert_eq!(find(what, 9).len(), want);
        };
        let dir = format!("{home}\\{name}");
        std::fs::create_dir_all(format!("{dir}\\below")).unwrap();
        std::fs::write(format!("{dir}\\below\\{name}-one.txt"), "").unwrap();
        wait(&format!("{name}-one"), 1);
        // The new folder is watched as well.
        std::fs::rename(format!("{dir}\\below\\{name}-one.txt"), format!("{dir}\\{name}-two.txt")).unwrap();
        wait(&format!("{name}-two"), 1);
        wait(&format!("{name}-one"), 0);
        std::fs::remove_dir_all(&dir).unwrap();
        wait(&name, 0);
    }
}
