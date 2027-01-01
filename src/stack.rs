//! The downloads in the dock: the newest things in that folder, and what is still coming.
//!
//! Windows says when something in the folder changes; only while a download runs is it looked at
//! every second. Files are not opened: Windows makes the small pictures.
use crate::app::{post, Msg};
use crate::apps::{pixels, Image};
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;

/// So many of the newest are compared to see what has just come.
const NEWEST: usize = 12;
/// More than this nobody scrolls through.
const MOST: usize = 2000;
/// Pictures are made for so many at a time.
const PICTURES: usize = 32;
/// What browsers call a file they are not done with.
const COMING: [&str; 6] = ["crdownload", "part", "partial", "download", "opdownload", "!ut"];

#[derive(Clone)]
pub struct Item {
    pub path: String,
    pub folder: bool,
    pub pic: Option<Image>,
    at: SystemTime,
    changed: SystemTime,
}
impl Item {
    fn kind(&self) -> String {
        let name = self.name().to_lowercase();
        if self.folder { String::new() } else { name.rsplit_once('.').map_or(" ".into(), |n| n.1.into()) }
    }
    pub fn name(&self) -> &str {
        self.path.rsplit('\\').next().unwrap_or(&self.path)
    }
}

#[cfg(test)]
pub fn invented(names: &[&str]) -> Stack {
    let item = |n: &&str| Item { path: format!("C:\\Demo\\{n}"), folder: !n.contains('.'), pic: None, at: SystemTime::UNIX_EPOCH, changed: SystemTime::UNIX_EPOCH };
    Stack { dir: "C:\\Demo".into(), items: names.iter().map(item).collect(), coming: (0, 0) }
}

#[derive(Clone, Default)]
pub struct Stack {
    /// The folder that is looked at: the downloads, or one in them.
    pub dir: String,
    pub items: Vec<Item>,
    /// Downloads that run, and how much of them is there.
    pub coming: (usize, u64),
}

/// What somebody looks at: a folder in the downloads, its order, the first one that needs a picture.
#[derive(Clone, Default, PartialEq)]
pub struct Wish {
    pub dir: Option<String>,
    pub sort: u8,
    pub from: usize,
}
static WISH: Mutex<Option<Wish>> = Mutex::new(None);
static BELL: AtomicIsize = AtomicIsize::new(0);

/// The answer is a `Msg::Stack`.
pub fn look(w: Wish) {
    if let Ok(mut old) = WISH.lock() {
        if old.as_ref() == Some(&w) {
            return;
        }
        *old = Some(w);
    }
    let bell = BELL.load(Relaxed);
    if bell != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(bell as _));
        }
    }
}

fn sort(items: &mut [Item], how: u8) {
    let name = |i: &Item| i.name().to_lowercase();
    match how {
        1 => items.sort_by_cached_key(name),
        2 => items.sort_by_key(|i| std::cmp::Reverse(i.changed)),
        3 => items.sort_by_cached_key(|i| (i.kind(), name(i))),
        _ => items.sort_by_key(|i| std::cmp::Reverse(i.at)),
    }
}

pub fn folder() -> Option<String> {
    // A copy that is only tried out may have downloads of its own.
    if let Some(d) = std::env::var_os("GLIDE_HOME").map(|h| Path::new(&h).join("Downloads")).filter(|d| d.is_dir()) {
        return Some(d.to_string_lossy().into_owned());
    }
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn read(dir: &Path) -> Stack {
    let mut s = Stack { dir: dir.to_string_lossy().into_owned(), ..Default::default() };
    let mut empty = vec![];
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = f.metadata() else { continue };
        if m.file_attributes() & 6 != 0 {
            continue;
        }
        let path = f.path();
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !m.is_dir() && COMING.contains(&ext.as_str()) {
            s.coming = (s.coming.0 + 1, s.coming.1 + m.len());
            continue;
        }
        // A file keeps the day it was made elsewhere; what counts is when it came here.
        let at = m.created().ok().max(m.modified().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
        let item = Item { path: path.to_string_lossy().into_owned(), folder: m.is_dir(), pic: None, at, changed: m.modified().unwrap_or(at) };
        if m.is_dir() || m.len() > 0 { s.items.push(item) } else { empty.push(item) }
    }
    // Firefox puts an empty file there first, as long as the real one is coming.
    if s.coming.0 == 0 {
        s.items.append(&mut empty);
    }
    sort(&mut s.items, 0);
    s.items.truncate(MOST);
    s
}

/// How many of these were not there before and came just now.
fn arrived(before: &[Item], now: &[Item], clock: SystemTime) -> usize {
    let new = |i: &&Item| !before.iter().any(|b| b.path == i.path) && clock.duration_since(i.at).unwrap_or_default() < Duration::from_secs(120);
    now.iter().filter(new).count()
}

fn picture(path: &str) -> Option<Image> {
    // What lies only in the cloud is not fetched for a picture.
    let away = std::fs::metadata(path).is_ok_and(|m| m.file_attributes() & (0x1000 | 0x40000 | 0x40_0000) != 0);
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        pixels(f.GetImage(SIZE { cx: 176, cy: 176 }, if away { SIIGBF_ICONONLY } else { SIIGBF_RESIZETOFIT }).ok()?)
    }
}

fn run(dir: PathBuf) {
    let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
    let change = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, what)
    };
    let Ok(change) = change else { return };
    let bell = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
    BELL.store(bell.0 as isize, Relaxed);
    let mut pics: HashMap<(String, SystemTime), Option<Image>> = HashMap::new();
    let mut before: Option<Vec<Item>> = None;
    loop {
        let wish = WISH.lock().ok().and_then(|w| w.clone()).unwrap_or_default();
        let mut now = read(&dir);
        let newest = now.items[..now.items.len().min(NEWEST)].to_vec();
        let mut new = before.as_ref().map_or(0, |b| arrived(b, &newest, SystemTime::now()));
        before = Some(newest);
        if let Some(d) = &wish.dir {
            now = Stack { coming: now.coming, ..read(Path::new(d)) };
        }
        sort(&mut now.items, wish.sort);
        // Pictures only of what can be seen, or is about to be.
        let from = wish.from.min(now.items.len());
        let to = (from + PICTURES).min(now.items.len());
        let keys: Vec<_> = now.items[from..to].iter().map(|i| (i.path.clone(), i.at)).collect();
        pics.retain(|k, _| keys.contains(k));
        let give = |s: &mut Stack, pics: &HashMap<_, Option<Image>>| s.items[from..to].iter_mut().zip(&keys).for_each(|(i, k)| i.pic = pics.get(k).cloned().flatten());
        give(&mut now, &pics);
        post(Msg::Stack(Box::new(now.clone()), std::mem::take(&mut new)));
        let (mut shown, mut open) = (Instant::now(), false);
        for k in &keys {
            // Somebody has scrolled on, or opened another folder.
            if WISH.lock().is_ok_and(|w| w.as_ref().is_some_and(|w| *w != wish)) {
                break;
            }
            if !pics.contains_key(k) {
                pics.insert(k.clone(), picture(&k.0));
                open = true;
                if shown.elapsed() > Duration::from_millis(120) {
                    give(&mut now, &pics);
                    post(Msg::Stack(Box::new(now.clone()), 0));
                    (shown, open) = (Instant::now(), false);
                }
            }
        }
        if open {
            give(&mut now, &pics);
            post(Msg::Stack(Box::new(now.clone()), 0));
        }
        unsafe {
            if WaitForMultipleObjects(&[change, bell], false, if now.coming.0 > 0 { 1000 } else { INFINITE }) == WAIT_OBJECT_0 {
                // Several things happen when a download ends; look once.
                std::thread::sleep(Duration::from_millis(300));
                if FindNextChangeNotification(change).is_err() {
                    return;
                }
            }
        }
    }
}

pub fn start() {
    if let Some(d) = folder() {
        let _ = std::thread::Builder::new().name("downloads".into()).spawn(move || run(d.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_comes_and_what_is_there() {
        let d = std::env::temp_dir().join(format!("glide-stack-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("old.pdf"), "x").unwrap();
        let first = read(&d);
        assert_eq!((first.items.len(), first.coming), (1, (0, 0)));
        // Firefox: an empty file with the name, and the part beside it.
        std::fs::write(d.join("film.mp4"), "").unwrap();
        std::fs::write(d.join("film.x1.mp4.part"), "12345").unwrap();
        let on = read(&d);
        assert_eq!((on.items.len(), on.coming), (1, (1, 5)));
        assert_eq!(arrived(&first.items, &on.items, SystemTime::now()), 0);
        std::fs::remove_file(d.join("film.mp4")).unwrap();
        std::fs::rename(d.join("film.x1.mp4.part"), d.join("film.mp4")).unwrap();
        let done = read(&d);
        assert_eq!((done.items.len(), done.coming), (2, (0, 0)));
        assert_eq!(arrived(&on.items, &done.items, SystemTime::now()), 1);
        assert_eq!(arrived(&on.items, &done.items, SystemTime::now() + Duration::from_secs(999)), 0);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn orders() {
        let at = |n: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(n);
        let one = |name: &str, folder, a, c| Item { path: format!("C:\\x\\{name}"), folder, pic: None, at: at(a), changed: at(c) };
        let mut v = vec![one("b.pdf", false, 1, 9), one("A.zip", false, 3, 1), one("c", true, 2, 5)];
        let mut names = |how| {
            sort(&mut v, how);
            v.iter().map(|i| i.name().to_string()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(names(0), "A.zip c b.pdf");
        assert_eq!(names(1), "A.zip b.pdf c");
        assert_eq!(names(2), "b.pdf c A.zip");
        // Folders first.
        assert_eq!(names(3), "c b.pdf A.zip");
    }
}
