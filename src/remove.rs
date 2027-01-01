//! Which programs are installed, which of them nobody needs, and how one is taken away.
//!
//! Nothing here goes by itself: a program is removed only after somebody chose it and said yes.
//! Programs from the Store go without an administrator. For the others their own uninstaller is
//! started, and Windows asks for the permission. Glide never has those rights itself.
use crate::apps::{Entry, Image};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::{PackageManager, PackageTypes};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// Nothing else needs it, and it can be had again.
    Safe,
    /// Only its owner can know.
    Yours,
    /// Windows, the hardware or files of the user depend on it: no button.
    Keep,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    /// The full name of a package.
    Store(String),
    /// The line that starts its uninstaller, and whether it is there for all users.
    Program { line: String, machine: bool },
}

#[derive(Clone)]
pub struct Program {
    /// The family of a package, or the place in the registry.
    pub id: String,
    pub name: String,
    pub by: String,
    /// 0: not known (yet).
    pub size: u64,
    /// When it was last opened, as far as Windows wrote it down.
    pub used: Option<i64>,
    /// Something of it runs now.
    pub runs: bool,
    pub way: Way,
    pub verdict: Verdict,
    /// What it is for, or why it stays.
    pub about: &'static str,
    /// It was removed here before and is there again.
    pub back: bool,
    pub icon: Option<Image>,
    /// Where it lies, if that is known.
    pub place: Option<PathBuf>,
    /// What its icon can be had from: a file or the id of an entry.
    pub face: Option<String>,
}

// ───── what is known about them ─────

use Verdict::*;
/// Packages by the name before the "_".
const PACKAGES: &[(&str, Verdict, &str)] = &[
    ("Clipchamp.Clipchamp", Safe, "A simple video editor."),
    ("Microsoft.Copilot", Safe, "The AI chat of Microsoft."),
    ("Microsoft.Windows.Ai.Copilot.Provider", Safe, "The AI chat of Microsoft."),
    ("Microsoft.BingSearch", Safe, "Adds results from the internet to the search of Windows."),
    ("Microsoft.BingNews", Safe, "News from Microsoft."),
    ("Microsoft.BingWeather", Safe, "The weather. Glide shows it too."),
    ("Microsoft.MicrosoftSolitaireCollection", Safe, "Card games with adverts."),
    ("Microsoft.PowerAutomateDesktop", Safe, "Repeats office tasks by itself."),
    ("Microsoft.Todos", Safe, "The task list of Microsoft. Glide has its own."),
    ("Microsoft.Windows.DevHome", Safe, "A page for programmers that is no longer developed."),
    ("MicrosoftCorporationII.QuickAssist", Safe, "Lets somebody else see this screen to help. Swindlers use it too."),
    ("Microsoft.WindowsFeedbackHub", Safe, "Sends opinions about Windows to Microsoft."),
    ("Microsoft.GetHelp", Safe, "Help pages of Microsoft."),
    ("Microsoft.Getstarted", Safe, "Tips for beginners."),
    ("Microsoft.MicrosoftOfficeHub", Safe, "A start page for Microsoft 365. Word and Excel work without it."),
    ("Microsoft.YourPhone", Safe, "Phone Link: calls and messages of your phone on this screen."),
    ("MicrosoftWindows.Client.WebExperience", Safe, "Widgets and news of Windows. Glide has its own widgets."),
    ("Microsoft.WidgetsPlatformRuntime", Safe, "Belongs to the widgets of Windows."),
    ("Microsoft.StartExperiencesApp", Safe, "News for the widgets of Windows."),
    ("Microsoft.People", Safe, "An old address book."),
    ("Microsoft.SkypeApp", Safe, "Skype, which has ended."),
    ("Microsoft.WindowsMaps", Safe, "Maps of Microsoft."),
    ("Microsoft.ZuneVideo", Safe, "A shop for films."),
    ("Microsoft.Microsoft3DViewer", Safe, "Shows 3D models."),
    ("Microsoft.MixedReality.Portal", Safe, "For headsets that are no longer made."),
    ("7EE7776C.LinkedInforWindows", Safe, "LinkedIn, which also works in the browser."),
    ("Microsoft.GamingApp", Yours, "Shop and launcher for Xbox games. Only for games that come from there."),
    ("MSTeams", Yours, "Calls and meetings, mostly at work or school."),
    ("Microsoft.OutlookForWindows", Yours, "Mail and calendar."),
    ("Microsoft.MicrosoftStickyNotes", Yours, "Notes. What you wrote may be lost with it."),
    ("Microsoft.ZuneMusic", Yours, "Plays music and films."),
    ("Microsoft.Windows.Photos", Yours, "Opens pictures."),
    ("Microsoft.WindowsCamera", Yours, "The camera."),
    ("Microsoft.WindowsCalculator", Yours, "The calculator."),
    ("Microsoft.WindowsNotepad", Yours, "Opens text files."),
    ("Microsoft.Paint", Yours, "Draws and cuts pictures."),
    ("Microsoft.WindowsAlarms", Yours, "Alarms and timers."),
    ("Microsoft.WindowsSoundRecorder", Yours, "Records sound. Your recordings may be lost with it."),
    ("Microsoft.ScreenSketch", Yours, "Snipping Tool: pictures of the screen."),
    ("Microsoft.WindowsTerminal", Yours, "The terminal of Windows."),
    ("MicrosoftWindows.CrossDevice", Yours, "Connects Windows with your phone."),
    ("Microsoft.WindowsStore", Keep, "Without it no app could be had again."),
    ("Microsoft.StorePurchaseApp", Keep, "The Microsoft Store needs it."),
    ("Microsoft.DesktopAppInstaller", Keep, "Windows needs it to install programs."),
    ("Microsoft.SecHealthUI", Keep, "The protection against viruses."),
    ("Microsoft.XboxIdentityProvider", Keep, "Some games need it to sign in."),
    ("Microsoft.XboxGamingOverlay", Keep, "Some games need it."),
    ("Microsoft.Xbox.TCUI", Keep, "Some games need it."),
    ("Microsoft.XboxSpeechToTextOverlay", Keep, "Some games need it."),
    ("Microsoft.ApplicationCompatibilityEnhancements", Keep, "Helps older programs to run."),
    ("Microsoft.OneDriveSync", Keep, "Belongs to OneDrive, where your files may be."),
    ("Microsoft.OneDrive.Photos", Keep, "Belongs to OneDrive, where your files may be."),
    ("Microsoft.MicrosoftEdge.Stable", Keep, "Windows and other programs use parts of it."),
    ("MicrosoftCorporationII.WindowsSubsystemForLinux", Keep, "The Linux terminal needs it."),
];
/// Who makes parts of the computer, as words in the name of the maker or the package.
const MAKERS: [&str; 17] = ["nvidia", "intel", "realtek", "msi", "micro", "amd", "advanced", "dts", "dtsinc", "dolby", "synaptics", "elan", "qualcomm", "mediatek", "waves", "nahimic", "broadcom"];
/// Programs others are written with or run on.
const TOOLS: [&str; 4] = ["git", "node.js", "python", "java"];

/// What Glide thinks of a program. `name` is that of the package when it comes from the Store.
pub fn judge(store: bool, name: &str, by: &str) -> (Verdict, &'static str) {
    let low = name.to_lowercase();
    let maker = by.to_lowercase();
    let has = |s: &str, word: &str| s.split(|c: char| !c.is_alphanumeric()).any(|w| w == word);
    if store {
        if let Some(k) = PACKAGES.iter().find(|k| k.0.eq_ignore_ascii_case(name)) {
            return (k.1, k.2);
        }
        if ["extension", "extensions"].iter().any(|e| low.ends_with(e)) && low.starts_with("microsoft.") {
            return (Keep, "Windows needs it to show some pictures and films.");
        }
        if ["canonical", "debian", "kalilinux", "suse", "fedora", "alpine", "whitewater", "linux"].iter().any(|l| low.contains(l)) {
            return (Keep, "Linux. All your files in it would be deleted.");
        }
    } else {
        let microsoft = maker.starts_with("microsoft");
        match () {
            _ if low == "glide" => return (Keep, "This is Glide itself."),
            _ if microsoft && low.contains("onedrive") => return (Keep, "Your files may be in it."),
            _ if microsoft && low == "photos" => return (Keep, "Belongs to OneDrive, where your files may be."),
            _ if microsoft && low.contains("edge") => return (Keep, "Windows and other programs use parts of it."),
            _ if low.contains("visual c++") || low.contains(".net ") || low.starts_with("microsoft windows desktop runtime") => return (Keep, "Other programs need it to run."),
            _ if low.contains("compatibility fix") => return (Keep, "Helps older programs to run."),
            _ if microsoft && (low == "copilot" || low == "microsoft copilot") => return (Safe, "The AI chat of Microsoft."),
            _ => {}
        }
        if base(&low) == "docker desktop" {
            return (Yours, "Your containers and images may be deleted with it.");
        }
        if TOOLS.contains(&base(&low).as_str()) {
            return (Yours, "Other programs may use it.");
        }
    }
    // "Microsoft" is one word, "Micro-Star" two.
    let first = |s: &str| s.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).is_some_and(|w| MAKERS.contains(&w));
    let part = first(&maker) || store && (["nvidiacorp.", "realteksemi", "dtsinc.", "appup.intel"].iter().any(|p| low.starts_with(p)) || low.contains("micro-star") || has(&low, "intel"));
    if part {
        return (Keep, "For the parts of this computer: sound, graphics, keys, fans.");
    }
    (Yours, "")
}

/// A name without version and brackets: "Oracle VirtualBox 7.2.14" and its link are the same.
fn base(name: &str) -> String {
    let words = name.split(" (").next().unwrap_or(name).split_whitespace();
    words.filter(|w| !w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit())).collect::<Vec<_>>().join(" ").to_lowercase()
}

// ───── the registry ─────

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}
impl Key {
    fn open(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Option<Key> {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ | view, &mut k) }.ok().ok()?;
        Some(Key(k))
    }
    fn keys(&self) -> Vec<String> {
        let mut out = vec![];
        loop {
            let (mut buf, mut n) = ([0u16; 256], 256u32);
            if unsafe { RegEnumKeyExW(self.0, out.len() as u32, Some(PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None) }.is_err() {
                return out;
            }
            out.push(String::from_utf16_lossy(&buf[..n as usize]));
        }
    }
    fn text(&self, sub: &str, name: &str) -> Option<String> {
        let (sub, name) = (HSTRING::from(sub), HSTRING::from(name));
        let mut n = 0u32;
        unsafe { RegGetValueW(self.0, &sub, &name, RRF_RT_REG_SZ, None, None, Some(&mut n)) }.ok().ok()?;
        let mut buf = vec![0u16; n as usize / 2 + 1];
        n = buf.len() as u32 * 2;
        unsafe { RegGetValueW(self.0, &sub, &name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) }.ok().ok()?;
        let s = String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())]);
        Some(s.trim().to_string()).filter(|s| !s.is_empty())
    }
    fn number(&self, sub: &str, name: &str) -> u32 {
        let (mut v, mut n) = (0u32, 4u32);
        let r = unsafe { RegGetValueW(self.0, &HSTRING::from(sub), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) };
        if r.is_ok() { v } else { 0 }
    }
    fn values(&self) -> Vec<(String, Vec<u8>)> {
        let mut out = vec![];
        for i in 0.. {
            let (mut name, mut n) = (vec![0u16; 2048], 2048u32);
            let (mut data, mut d) = (vec![0u8; 4096], 4096u32);
            let r = unsafe { RegEnumValueW(self.0, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr()), Some(&mut d)) };
            if r == ERROR_MORE_DATA {
                continue;
            }
            if r.is_err() {
                break;
            }
            data.truncate(d as usize);
            out.push((String::from_utf16_lossy(&name[..n as usize]), data));
        }
        out
    }
}

const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// The three lists of Windows: letter, for all users or one, 64 or 32 bit.
const LISTS: [(char, bool, REG_SAM_FLAGS); 3] = [('M', true, KEY_WOW64_64KEY), ('W', true, KEY_WOW64_32KEY), ('U', false, REG_SAM_FLAGS(0))];

fn root(machine: bool) -> HKEY {
    if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

/// "C:\a b\c.exe,0" and the same in quotes.
fn icon_file(s: &str) -> Option<String> {
    let s = s.trim();
    let s = match s.strip_prefix('"') {
        Some(r) => r.split('"').next()?,
        None => match s.rsplit_once(',') {
            Some((a, n)) if n.trim().parse::<i32>().is_ok() => a,
            _ => s,
        },
    };
    let low = s.to_lowercase();
    (crate::apps::is_path(s) && [".exe", ".ico"].iter().any(|e| low.ends_with(e)) && Path::new(s).is_file()).then(|| s.into())
}

/// The folder of a program; many lie in a "bin" inside of it.
fn home(exe: &Path) -> Option<&Path> {
    let d = exe.parent()?;
    let bin = d.file_name().is_some_and(|n| ["bin", "bin64", "x64"].iter().any(|b| n.eq_ignore_ascii_case(b)));
    if bin { d.parent() } else { Some(d) }
}

/// A folder that belongs to one program alone.
fn own(p: &str) -> Option<PathBuf> {
    let p = p.trim().trim_matches('"').trim_end_matches('\\');
    let p = Path::new(p);
    let shared = ["program files", "program files (x86)", "programs", "windows", "system32", "users", "desktop", "downloads", "documents", "package cache"];
    let last = p.file_name()?.to_string_lossy().to_lowercase();
    (p.is_absolute() && !shared.contains(&last.as_str()) && p.is_dir()).then(|| p.into())
}

fn desktop() -> Vec<Program> {
    let mut out: Vec<Program> = vec![];
    for (letter, machine, view) in LISTS {
        let Some(k) = Key::open(root(machine), LIST, view) else { continue };
        for sub in k.keys() {
            let Some(name) = k.text(&sub, "DisplayName") else { continue };
            let Some(line) = k.text(&sub, "UninstallString") else { continue };
            // Parts of others, and updates of Windows.
            if k.number(&sub, "SystemComponent") == 1 || k.text(&sub, "ParentKeyName").is_some() {
                continue;
            }
            let by = k.text(&sub, "Publisher").unwrap_or_default();
            let (mut verdict, mut about) = judge(false, &name, &by);
            if k.number(&sub, "NoRemove") == 1 && verdict != Keep {
                (verdict, about) = (Keep, "Its maker does not let it be removed.");
            }
            let face = k.text(&sub, "DisplayIcon").and_then(|i| icon_file(&i));
            let beside = || face.as_ref().filter(|f| f.to_lowercase().ends_with(".exe")).and_then(|f| own(&home(Path::new(f))?.to_string_lossy()));
            let place = k.text(&sub, "InstallLocation").and_then(|p| own(&p)).or_else(beside);
            let size = k.number(&sub, "EstimatedSize") as u64 * 1024;
            out.push(Program { id: format!("{letter}:{sub}"), name, by, size, used: None, runs: false, way: Way::Program { line, machine }, verdict, about, back: false, icon: None, place, face });
        }
    }
    out
}

fn store() -> Result<Vec<Program>> {
    let all = PackageManager::new()?.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::new(), PackageTypes::Main)?;
    let one = |p: windows::ApplicationModel::Package| -> Result<Option<Program>> {
        let id = p.Id()?;
        // Parts of Windows itself, and mere shadows of programs that are in the other list.
        if p.SignatureKind()? == PackageSignatureKind::System || p.EffectiveExternalPath().is_ok_and(|e| !e.is_empty() && p.InstalledPath().is_ok_and(|i| i != e)) {
            return Ok(None);
        }
        let short = id.Name()?.to_string();
        let name = p.DisplayName().map(|n| n.to_string()).ok().filter(|n| !n.is_empty() && !n.starts_with("ms-resource")).unwrap_or_else(|| short.clone());
        let by = p.PublisherDisplayName().map(|n| n.to_string()).unwrap_or_default();
        let (verdict, about) = judge(true, &short, &by);
        Ok(Some(Program { id: id.FamilyName()?.to_string(), name, by, size: 0, used: None, runs: false, way: Way::Store(id.FullName()?.to_string()), verdict, about, back: false, icon: None, place: p.InstalledPath().ok().map(|p| p.to_string().into()), face: None }))
    };
    Ok(all.into_iter().filter_map(|p| one(p).ok().flatten()).filter(|p| !p.id.starts_with("Microsoft.Winget.Source")).collect())
}

// ───── when it was last used ─────

fn rot13(s: &str) -> String {
    let turn = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    s.chars().map(|c| if c.is_ascii_uppercase() { turn(c, b'A') } else if c.is_ascii_lowercase() { turn(c, b'a') } else { c }).collect()
}

/// "{folder}\a.exe" with the real folder, in small letters.
fn unfold(s: &str) -> String {
    let real = || -> Option<String> {
        let (g, rest) = s.strip_prefix('{')?.split_once('}')?;
        let id = u128::from_str_radix(&g.replace('-', ""), 16).ok()?;
        unsafe {
            let p = SHGetKnownFolderPath(&GUID::from_u128(id), KF_FLAG_DEFAULT, None).ok()?;
            let folder = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            Some(folder? + rest)
        }
    };
    real().unwrap_or_else(|| s.into()).to_lowercase()
}

/// What the Start menu of Windows remembers: a program or a link, and the time.
fn uses() -> Vec<(String, i64)> {
    const AT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
    let Some(k) = Key::open(HKEY_CURRENT_USER, AT, REG_SAM_FLAGS(0)) else { return vec![] };
    let all = k.keys().into_iter().filter_map(|g| Key::open(HKEY_CURRENT_USER, &format!(r"{AT}\{g}\Count"), REG_SAM_FLAGS(0))).flat_map(|k| k.values());
    all.filter_map(|(name, d)| {
        let t = i64::from_le_bytes(d.get(60..68)?.try_into().ok()?);
        (t > 0).then(|| (unfold(&rot13(&name)), t / 10_000_000 - 11_644_473_600))
    })
    .collect()
}

fn inside(file: &str, folder: &Path) -> bool {
    file.strip_prefix(&folder.to_string_lossy().to_lowercase()).is_some_and(|r| r.starts_with('\\'))
}

/// Whether a line of that memory means this program.
fn means(p: &Program, line: &str, entries: &[&Entry]) -> bool {
    let file = line.rsplit('\\').next().unwrap_or(line);
    if ["unins", "setup", "install"].iter().any(|w| file.contains(w)) {
        return false;
    }
    match &p.way {
        Way::Store(full) => line.starts_with(&(p.id.to_lowercase() + "!")) || line.contains(&format!(r"\windowsapps\{}_", full.split('_').next().unwrap_or_default().to_lowercase())),
        _ => p.place.as_ref().is_some_and(|d| inside(line, d)) || file.strip_suffix(".lnk").is_some_and(|n| base(n) == base(&p.name)) || entries.iter().any(|e| e.id.to_lowercase() == line),
    }
}

/// All that can be removed, and what has to stay. Icons and some sizes come later.
pub fn list() -> Vec<Program> {
    let entries = crate::apps::installed().unwrap_or_default();
    let uses = uses();
    let old = Old::load();
    let running: Vec<String> = crate::memory::raw().iter().filter_map(|p| crate::procs::path(p.pid)).map(|p| p.to_lowercase()).collect();
    let mut all = store().unwrap_or_default();
    all.extend(desktop());
    for p in &mut all {
        let mine: Vec<&Entry> = match &p.way {
            Way::Store(_) => entries.iter().filter(|e| e.id.starts_with(&(p.id.clone() + "!"))).collect(),
            _ => entries.iter().filter(|e| base(&e.name) == base(&p.name) || p.place.as_ref().is_some_and(|d| inside(&e.exe, d))).collect(),
        };
        p.used = uses.iter().filter(|u| means(p, &u.0, &mine)).map(|u| u.1).max();
        p.runs = p.place.as_ref().is_some_and(|d| running.iter().any(|r| inside(r, d)));
        // The link knows the better icon; that of an uninstaller is often a box.
        if let Some(e) = mine.iter().min_by_key(|e| (base(&e.name) != base(&p.name), e.name.len())) {
            p.face = Some(e.id.clone());
        }
        p.back = old.gone.iter().any(|g| g.back.is_some() && g.is(p));
    }
    all
}

/// How much a folder holds; what lies elsewhere and is only linked does not count.
pub fn weigh(folder: &Path) -> u64 {
    let (mut sum, mut todo) = (0, vec![folder.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() => todo.push(e.path()),
                Ok(m) if m.is_file() => sum += m.len(),
                _ => {}
            }
        }
    }
    sum
}

// ───── taking one away ─────

#[derive(Clone, Debug, PartialEq)]
pub enum Gone {
    Removed,
    /// Its uninstaller ended or still waits for somebody, and it is still there.
    Still,
    /// The question of Windows was answered with No.
    Refused,
    Failed(String),
}

/// The program and what it is told.
fn split(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let low = line.to_ascii_lowercase();
    // Many of these lines would open a window for repairs instead ("/I").
    if low.trim_start_matches('"').rsplit('\\').next().is_some_and(|f| f.starts_with("msiexec")) || low.starts_with("msiexec") {
        let (a, b) = (line.find('{')?, line.find('}')?);
        return (b == a + 37).then(|| ("msiexec.exe".into(), format!("/X{}", &line[a..=b])));
    }
    if let Some(r) = line.strip_prefix('"') {
        let (exe, args) = r.split_once('"')?;
        return Some((exe.into(), args.trim().into()));
    }
    // Without quotes a name may have spaces in it.
    let ends = low.match_indices(".exe").map(|(i, _)| i + 4).find(|i| line[*i..].is_empty() || line[*i..].starts_with(' '));
    let at = ends.or_else(|| line.find(' ')).unwrap_or(line.len());
    Some((line[..at].into(), line[at..].trim().into()))
}

/// Is it still there?
fn there(p: &Program) -> bool {
    match &p.way {
        Way::Store(full) => PackageManager::new().and_then(|m| m.FindPackageByUserSecurityIdPackageFullName(&HSTRING::new(), &HSTRING::from(full))).is_ok(),
        Way::Program { .. } => LISTS.iter().any(|(l, machine, view)| p.id.strip_prefix(&format!("{l}:")).is_some_and(|sub| Key::open(root(*machine), &format!(r"{LIST}\{sub}"), *view).is_some())),
    }
}

/// Only after somebody said yes. A copy for tests may only take away what was made for a test.
pub fn remove(p: &Program) -> Gone {
    if p.verdict == Keep {
        return Gone::Failed("This one has to stay.".into());
    }
    if crate::rules::testing() && !p.name.starts_with("Glide Test") {
        return Gone::Failed("A copy for tests removes nothing.".into());
    }
    match &p.way {
        Way::Store(full) => {
            let r = PackageManager::new().and_then(|m| m.RemovePackageAsync(&HSTRING::from(full))?.join());
            match r {
                _ if !there(p) => Gone::Removed,
                Ok(r) => Gone::Failed(r.ErrorText().map(|t| t.to_string()).unwrap_or_default()),
                Err(e) => Gone::Failed(e.message()),
            }
        }
        Way::Program { line, machine } => {
            let Some((exe, args)) = split(line) else { return Gone::Failed("It does not say how it can be removed.".into()) };
            if crate::apps::is_path(&exe) && !Path::new(&exe).is_file() {
                return Gone::Failed("Its uninstaller is missing.".into());
            }
            // The installer of Windows asks by itself. What belongs to one user never gets more rights.
            let admin = *machine && exe != "msiexec.exe";
            let (what, args) = (HSTRING::from(exe), HSTRING::from(args));
            let mut i = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
                lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
                lpFile: PCWSTR(what.as_ptr()),
                lpParameters: PCWSTR(args.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            if let Err(e) = unsafe { ShellExecuteExW(&mut i) } {
                return if e.code() == ERROR_CANCELLED.to_hresult() { Gone::Refused } else { Gone::Failed(e.message()) };
            }
            // Many start a copy of themselves and end at once, so the list of Windows decides.
            let mut ended: Option<Instant> = None;
            let r = loop {
                std::thread::sleep(Duration::from_millis(400));
                if !there(p) {
                    break Gone::Removed;
                }
                if ended.is_none() && (i.hProcess.is_invalid() || unsafe { WaitForSingleObject(i.hProcess, 0) } == WAIT_OBJECT_0) {
                    ended = Some(Instant::now());
                }
                if ended.is_some_and(|e| e.elapsed() > Duration::from_secs(8)) {
                    break Gone::Still;
                }
            };
            unsafe {
                let _ = CloseHandle(i.hProcess);
            }
            r
        }
    }
}

// ───── what was removed, and came back ─────

const DAY: i64 = 86_400;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Past {
    id: String,
    name: String,
    at: i64,
    /// When it was seen again.
    #[serde(skip_serializing_if = "Option::is_none")]
    back: Option<i64>,
}
impl Past {
    fn is(&self, p: &Program) -> bool {
        self.id == p.id || self.name.eq_ignore_ascii_case(&p.name)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Old {
    #[serde(default)]
    gone: Vec<Past>,
}
impl Old {
    fn file() -> PathBuf {
        crate::config::dir().join("removed.toml")
    }
    fn load() -> Old {
        std::fs::read_to_string(Old::file()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }
    fn save(&self) {
        if let Ok(t) = toml::to_string_pretty(self) {
            let _ = crate::config::write(&Old::file(), &t);
        }
    }
    fn add(&mut self, id: &str, name: &str, now: i64) {
        self.gone.retain(|g| g.id != id && !g.name.eq_ignore_ascii_case(name));
        self.gone.push(Past { id: id.into(), name: name.into(), at: now, back: None });
    }
    /// The names that are there again since the last look. After two weeks nobody is reminded:
    /// whoever kept it so long wants it.
    fn look(&mut self, all: &[Program], now: i64) -> Vec<String> {
        self.gone.retain(|g| g.back.is_none_or(|b| now - b < 14 * DAY));
        let new = self.gone.iter_mut().filter(|g| g.back.is_none() && all.iter().any(|p| g.is(p)));
        new.map(|g| {
            g.back = Some(now);
            g.name.clone()
        })
        .collect()
    }
}

pub fn remember(id: &str, name: &str) {
    let mut o = Old::load();
    o.add(id, name, crate::ai::now());
    o.save();
}

/// "Copilot is", "Copilot and News are", "Copilot and 3 more are" back.
fn tell(names: &[String]) -> String {
    match names {
        [a] => format!("{a} is on this computer again."),
        [a, b] => format!("{a} and {b} are on this computer again."),
        [a, r @ ..] => format!("{a} and {} more are on this computer again.", r.len()),
        [] => String::new(),
    }
}

/// Looks now and then whether something came back, and says so once.
pub fn watch(say: impl Fn(String) + Send + 'static) {
    std::thread::spawn(move || {
        // Not while everything starts.
        std::thread::sleep(Duration::from_secs(120));
        loop {
            let mut old = Old::load();
            if !old.gone.is_empty() {
                // If Windows does not answer nothing has come back, and nothing is lost.
                let mut all = store().unwrap_or_default();
                all.extend(desktop());
                let (n, new) = (old.gone.len(), old.look(&all, crate::ai::now()));
                if !new.is_empty() || n != old.gone.len() {
                    old.save();
                }
                if !new.is_empty() {
                    say(tell(&new));
                }
            }
            std::thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}

#[cfg(test)]
pub fn made(name: &str, verdict: Verdict, line: &str) -> Program {
    Program { id: format!("U:{name}"), name: name.into(), by: "Somebody".into(), size: 0, used: None, runs: false, way: Way::Program { line: line.into(), machine: false }, verdict, about: "", back: false, icon: None, place: None, face: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_computer_needs_stays() {
        let keep = [
            (true, "Microsoft.WindowsStore", "Microsoft Corporation"),
            (true, "Microsoft.SecHealthUI", "Microsoft Corporation"),
            (true, "Microsoft.HEIFImageExtension", "Microsoft Corporation"),
            (true, "Microsoft.VP9VideoExtensions", "Microsoft Corporation"),
            (true, "CanonicalGroupLimited.Ubuntu", "Canonical Group Limited"),
            (true, "RealtekSemiconductorCorp.RealtekAudioControl", "Realtek Semiconductor Corp"),
            (true, "9426MICRO-STARINTERNATION.MSICenter", "MICRO-STAR INTERNATIONAL CO., LTD"),
            (true, "AppUp.IntelGraphicsExperience", "INTEL CORP"),
            (true, "DTSInc.DTSAudioProcessing", "DTS, Inc."),
            (true, "NVIDIACorp.NVIDIAControlPanel", "NVIDIA Corp."),
            (false, "Microsoft OneDrive", "Microsoft Corporation"),
            (false, "Microsoft Edge", "Microsoft Corporation"),
            (false, "Microsoft Edge WebView2 Runtime", "Microsoft Corporation"),
            (false, "Photos", "Microsoft Corporation"),
            (false, "Microsoft Visual C++ v14 Redistributable (x64) - 14.51.36247", "Microsoft Corporation"),
            (false, "NVIDIA Graphics Driver 610.78", "NVIDIA Corporation"),
            (false, "Realtek Audio Driver", "Realtek Semiconductor Corp."),
            (false, "MSI Center SDK", "MSI"),
            (false, "Intel(R) Wireless", "Intel Corporation"),
            (false, "Glide", "Glide"),
        ];
        for (store, name, by) in keep {
            assert_eq!(judge(store, name, by).0, Keep, "{name}");
        }
        for (store, name, by) in [(false, "Copilot", "Microsoft Corporation"), (true, "Clipchamp.Clipchamp", "Microsoft Corp."), (true, "microsoft.bingnews", "Microsoft Corporation")] {
            assert_eq!(judge(store, name, by).0, Safe, "{name}");
        }
        // Nobody calls the work of others useless, nor something that only has a similar name.
        for (store, name, by) in [(false, "Copilot", "Somebody Else"), (false, "Android Studio", "Google LLC"), (false, "Microsoft Visual Studio Code (User)", "Microsoft Corporation"), (true, "Somebody.Notes", "Somebody"), (true, "Microsoft.MicrosoftStickyNotes", "Microsoft Corporation")] {
            assert_eq!(judge(store, name, by).0, Yours, "{name}");
        }
        for (i, k) in PACKAGES.iter().enumerate() {
            assert!(k.2.ends_with('.') && !PACKAGES[..i].iter().any(|o| o.0 == k.0), "{}", k.0);
        }
    }

    #[test]
    fn the_line_of_an_uninstaller_is_read_right() {
        let is = |line: &str, exe: &str, args: &str| assert_eq!(split(line), Some((exe.into(), args.into())), "{line}");
        is(r#""C:\Program Files\A b\unins000.exe""#, r"C:\Program Files\A b\unins000.exe", "");
        is(r#""C:\a\setup.exe"  /uninstall  "x y""#, r"C:\a\setup.exe", r#"/uninstall  "x y""#);
        is(r"C:\Program Files\Android Studio\uninstall.exe", r"C:\Program Files\Android Studio\uninstall.exe", "");
        is(r"C:\my.exec tools\a.exe -u 1", r"C:\my.exec tools\a.exe", "-u 1");
        // "/I" would only offer a repair.
        is("MsiExec.exe /I{89850E15-F7D6-476D-972E-F8F5215E4498}", "msiexec.exe", "/X{89850E15-F7D6-476D-972E-F8F5215E4498}");
        is(r#""C:\Windows\System32\msiexec.exe" /x {89850E15-F7D6-476D-972E-F8F5215E4498} /qn"#, "msiexec.exe", "/X{89850E15-F7D6-476D-972E-F8F5215E4498}");
        is("winget uninstall --product-code a.b", "winget", "uninstall --product-code a.b");
        assert_eq!(split("msiexec /x broken"), None);
        assert_eq!(split(r#""C:\open"#), None);
    }

    #[test]
    fn a_test_cannot_remove_a_real_program() {
        let bad = made("Something Real", Safe, r"C:\Windows\System32\cmd.exe /c exit");
        assert!(matches!(remove(&bad), Gone::Failed(_)));
        assert!(matches!(remove(&made("Glide Test", Keep, r"C:\Windows\System32\cmd.exe /c exit")), Gone::Failed(_)));
    }

    #[test]
    fn who_comes_back_is_named_once() {
        let mut o = Old::default();
        o.add("U:Copilot", "Copilot", 0);
        o.add("U:Copilot", "Copilot", 5);
        o.add("News_1", "News", 5);
        assert_eq!(o.gone.len(), 2);
        assert!(o.look(&[made("Other", Yours, "")], 10).is_empty());
        // A new version may have another place in the list, but it has the same name.
        let mut again = made("copilot", Safe, "");
        again.id = "M:Another".into();
        assert_eq!(o.look(std::slice::from_ref(&again), 20), ["Copilot"]);
        assert!(o.look(std::slice::from_ref(&again), 30).is_empty());
        let o2: Old = toml::from_str(&toml::to_string_pretty(&o).unwrap()).unwrap();
        assert_eq!(o2.gone, o.gone);
        o.look(&[again], 20 + 14 * DAY);
        assert_eq!(o.gone.len(), 1);
        assert_eq!(tell(&["A".into(), "B".into(), "C".into()]), "A and 2 more are on this computer again.");
    }

    #[test]
    fn use_is_found_by_place_link_and_package() {
        let mut p = made("Oracle VirtualBox 7.2.14", Yours, "");
        p.place = Some(r"C:\Apps\Box".into());
        assert!(means(&p, r"c:\apps\box\box.exe", &[]) && means(&p, r"c:\users\public\desktop\oracle virtualbox.lnk", &[]));
        assert!(!means(&p, r"c:\apps\boxes\box.exe", &[]) && !means(&p, r"c:\apps\box\unins000.exe", &[]));
        p.id = "Some.App_abc".into();
        p.way = Way::Store("Some.App_1.0_x64__abc".into());
        assert!(means(&p, "some.app_abc!app", &[]) && means(&p, r"c:\program files\windowsapps\some.app_0.9_x64__abc\a.exe", &[]));
        assert!(!means(&p, "some.apps_abc!app", &[]));
        assert_eq!(rot13("Zvpebfbsg.Cubgbf!7"), "Microsoft.Photos!7");
        assert_eq!(unfold(r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\a.EXE").to_lowercase(), format!(r"{}\a.exe", std::env::var("WINDIR").unwrap().to_lowercase()));
        assert_eq!(unfold("{no}x"), "{no}x");
        assert_eq!(icon_file(r"C:\Windows\explorer.exe,0"), Some(r"C:\Windows\explorer.exe".into()));
        assert_eq!(icon_file(r#""C:\Windows\explorer.exe",-3"#), Some(r"C:\Windows\explorer.exe".into()));
        // 2026-12: of a program of some gigabytes only 4 MB were counted.
        assert_eq!(home(Path::new(r"C:\Apps\Studio\bin\studio.exe")), Some(Path::new(r"C:\Apps\Studio")));
        assert_eq!(home(Path::new(r"C:\Apps\Studio\studio.exe")), Some(Path::new(r"C:\Apps\Studio")));
        assert_eq!((own(r"C:\Windows"), own(r"C:\"), own("")), (None, None, None));
    }

    /// `cargo test -- --ignored what_is_installed --nocapture`: only looks.
    #[test]
    #[ignore]
    fn what_is_installed() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let t = Instant::now();
        let mut all = list();
        println!("{} programs in {:?}", all.len(), t.elapsed());
        let t = Instant::now();
        for p in all.iter_mut().filter(|p| p.size == 0) {
            p.size = p.place.as_deref().map_or(0, weigh);
        }
        println!("weighed in {:?}", t.elapsed());
        for p in all {
            assert!(there(&p), "{}", p.name);
            println!("{:?} | {} | {} | {} | {} | icon {}", p.verdict, p.name, crate::traffic::size(p.size), if p.runs { "runs".into() } else { p.used.map_or("?".into(), crate::views::dated) }, p.about, p.face.is_some());
        }
    }
}
