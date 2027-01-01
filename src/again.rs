//! Terminals that come back after a restart of the computer.
//!
//! Each terminal window writes down where it is, its tabs, their folders and their text, in a file
//! of its own. Whoever closes the window deletes the file. What is still there when Glide starts, and
//! belongs to no running terminal, was cut off by a shutdown and is opened again. What ran in it is
//! not started again.
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::Color;
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// So many lines of each tab are kept.
const LINES: i32 = 2000;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Tab {
    pub folder: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Saved {
    /// "31 Dec 2026 at 09:05".
    pub when: String,
    /// Left, top, right, bottom when it is not maximised.
    pub place: [i32; 4],
    pub zoomed: bool,
    pub small: bool,
    pub front: usize,
    pub tabs: Vec<Tab>,
}

fn folder() -> PathBuf {
    crate::config::dir().join("terminals")
}
fn file(id: &str) -> PathBuf {
    folder().join(format!("{id}.json"))
}
/// It becomes part of a path and of the name of a lock.
fn proper(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}
fn lock_name(id: &str) -> HSTRING {
    HSTRING::from(format!("Local\\GlideTerminal-{id}"))
}

/// The file of one window. As long as this lives nobody else opens it.
pub struct Mine {
    id: String,
    lock: HANDLE,
}

impl Mine {
    /// `None`: the name is wrong, or somebody has it.
    pub fn take(id: Option<&str>) -> Option<Mine> {
        let new = || format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
        let id = id.map_or_else(new, String::from);
        if !proper(&id) {
            return None;
        }
        unsafe {
            let lock = CreateMutexW(None, false, &lock_name(&id)).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(lock);
                return None;
            }
            Some(Mine { id, lock })
        }
    }
    pub fn read(&self) -> Option<Saved> {
        serde_json::from_str(&std::fs::read_to_string(file(&self.id)).ok()?).ok()
    }
    pub fn write(&self, s: &Saved) {
        let _ = std::fs::create_dir_all(folder());
        if let Ok(text) = serde_json::to_string(s) {
            let _ = crate::config::write(&file(&self.id), &text);
        }
    }
    pub fn forget(&self) {
        let _ = std::fs::remove_file(file(&self.id));
    }
}

impl Drop for Mine {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.lock);
        }
    }
}

/// The files that belong to no running terminal, oldest first.
fn left_over() -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|f| f.file_name().to_string_lossy().strip_suffix(".json").map(String::from)).filter(|id| proper(id)).collect();
    all.retain(|id| unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &lock_name(id)) {
            Ok(h) => {
                let _ = CloseHandle(h);
                false
            }
            Err(_) => true,
        }
    });
    all.sort();
    all
}

/// Open what a shutdown cut off.
pub fn open_all() {
    let Ok(exe) = std::env::current_exe() else { return };
    for id in left_over() {
        let _ = std::process::Command::new(&exe).args(["--terminal", "--again", &id]).spawn();
    }
}

/// The user does not want this any more.
pub fn forget_all() {
    let _ = std::fs::remove_dir_all(folder());
}

// ───── what is on the screen, as text that can be shown again ─────

fn ink(out: &mut String, c: Color, back: bool) {
    let base = if back { 40 } else { 30 };
    let _ = match c {
        Color::Named(n) if (n as usize) < 8 => write!(out, ";{}", base + n as usize),
        Color::Named(n) if (n as usize) < 16 => write!(out, ";{}", base + 52 + n as usize),
        Color::Named(_) => Ok(()),
        Color::Indexed(i) => write!(out, ";{};5;{i}", base + 8),
        Color::Spec(c) => write!(out, ";{};2;{};{};{}", base + 8, c.r, c.g, c.b),
    };
}

/// How a cell looks, as the numbers between `ESC [` and `m`.
fn look(c: &Cell) -> String {
    let mut s = String::from("0");
    for (f, n) in [(Flags::BOLD, 1), (Flags::DIM, 2), (Flags::ITALIC, 3), (Flags::UNDERLINE, 4), (Flags::INVERSE, 7), (Flags::STRIKEOUT, 9)] {
        if c.flags.contains(f) {
            let _ = write!(s, ";{n}");
        }
    }
    ink(&mut s, c.fg, false);
    ink(&mut s, c.bg, true);
    s
}

/// `None` while a program such as an editor has the whole screen: its picture would be of no use.
pub fn text<T: EventListener>(t: &Term<T>) -> Option<String> {
    if t.mode().contains(TermMode::ALT_SCREEN) {
        return None;
    }
    let g = t.grid();
    let (first, last, cols) = (-(g.history_size() as i32), g.screen_lines() as i32 - 1, g.columns());
    let blank = |l: i32| (0..cols).all(|c| g[Line(l)][Column(c)].c.is_whitespace());
    let last = (first..=last).rev().find(|l| !blank(*l)).unwrap_or(first - 1);
    let mut out = String::new();
    let mut now = String::from("0");
    for l in first.max(last - LINES + 1)..=last {
        let row = &g[Line(l)];
        let goes_on = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        let end = if goes_on { cols } else { (0..cols).rev().find(|c| !row[Column(*c)].is_empty_look()).map_or(0, |c| c + 1) };
        for c in 0..end {
            let cell = &row[Column(c)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let new = look(cell);
            if new != now {
                let _ = write!(out, "\x1b[{new}m");
                now = new;
            }
            // What a program hid on purpose is not written down.
            out.push(if cell.c.is_control() || cell.flags.contains(Flags::HIDDEN) { ' ' } else { cell.c });
            out.extend(cell.zerowidth().into_iter().flatten().filter(|c| !c.is_control()));
        }
        if !goes_on {
            if now != "0" {
                out.push_str("\x1b[0m");
                now = "0".into();
            }
            out.push_str("\r\n");
        }
    }
    Some(out)
}

trait Look {
    fn is_empty_look(&self) -> bool;
}
impl Look for Cell {
    fn is_empty_look(&self) -> bool {
        self.c.is_whitespace() && !matches!(self.bg, Color::Indexed(_) | Color::Spec(_)) && !self.flags.intersects(Flags::INVERSE | Flags::UNDERLINE)
    }
}

// ───── the folder of the shell ─────

/// Finds in what the shell writes the lines that say in which folder it is:
/// `ESC ] 7 ; file://computer/folder BEL`, or from PowerShell `ESC ] 9 ; 9 ; folder BEL`.
#[derive(Default)]
pub struct Ear {
    /// After an ESC; what came since `ESC ]`.
    escape: bool,
    words: Option<Vec<u8>>,
}

impl Ear {
    pub fn hear(&mut self, bytes: &[u8]) -> Option<String> {
        let mut found = None;
        let mut rest = bytes;
        while !rest.is_empty() {
            if !self.escape && self.words.is_none() {
                // Nearly everything ends here at once.
                let Some(i) = rest.iter().position(|b| *b == 0x1b) else { break };
                self.escape = true;
                rest = &rest[i + 1..];
                continue;
            }
            let b = rest[0];
            rest = &rest[1..];
            if self.escape {
                self.escape = b == 0x1b;
                match (b, self.words.take()) {
                    (b'\\', Some(w)) => found = said(&w).or(found),
                    (b']', _) => self.words = Some(vec![]),
                    _ => {}
                }
            } else if b == 0x1b {
                self.escape = true;
            } else if b == 7 {
                found = self.words.take().and_then(|w| said(&w)).or(found);
            } else if let Some(w) = &mut self.words {
                w.push(b);
                if w.len() > 4096 {
                    self.words = None;
                }
            }
        }
        found
    }
}

fn said(w: &[u8]) -> Option<String> {
    let w = std::str::from_utf8(w).ok()?;
    let path = if let Some(r) = w.strip_prefix("7;file://") {
        let (host, path) = r.split_at(r.find('/')?);
        // Behind `ssh` it would be a folder of another computer.
        let here = std::env::var("COMPUTERNAME").unwrap_or_default();
        if !(host.is_empty() || host.eq_ignore_ascii_case("localhost") || host.eq_ignore_ascii_case(&here)) {
            return None;
        }
        plain(path)?
    } else {
        w.strip_prefix("9;9;")?.trim_matches('"').to_string()
    };
    safe(&path).then_some(path)
}

/// `%20` is a space.
fn plain(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

/// Any program can write such a line, and the folder becomes part of a command: nothing in it may
/// end the quotes around it.
pub fn safe(path: &str) -> bool {
    let linux = path.starts_with('/') && !path.contains('\\');
    let windows = path.len() >= 3 && path.as_bytes()[0].is_ascii_alphabetic() && &path[1..2] == ":" && path[2..].starts_with('\\');
    (linux || windows) && path.len() < 1024 && !path.contains('"') && !path.chars().any(char::is_control)
}

/// What to start so that the shell is in this folder: the words behind the program, and the folder
/// Windows starts it in.
pub fn there(program: &str, args: &[String], folder: &str) -> (Vec<String>, Option<PathBuf>) {
    let mut args = args.to_vec();
    if !safe(folder) {
        return (args, None);
    }
    let name = program.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
    if ["wsl", "wsl.exe"].contains(&name.as_str()) {
        if let Some(i) = args.iter().position(|a| a == "--cd") {
            args.drain(i..(i + 2).min(args.len()));
        }
        // A folder of Windows ends in no backslash here, or that would take the quote with it.
        args.splice(0..0, ["--cd".into(), format!("\"{}\"", folder.trim_end_matches('\\'))]);
        return (args, None);
    }
    let p = PathBuf::from(folder);
    let is = !folder.starts_with('/') && p.is_dir();
    (args, is.then_some(p))
}

// ───── old text above a new shell ─────

/// How many lines of the history to show above a new shell that has written little so far, so that
/// the old text and the prompt stand together. `used`: lines of the screen with something on them.
pub fn lift(rows: usize, used: usize, history: usize) -> usize {
    rows.saturating_sub(used.max(1)).min(history)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    fn term(cols: usize, rows: usize, say: &str) -> Term<VoidListener> {
        let mut t = Term::new(Default::default(), &TermSize::new(cols, rows), VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut t, say.as_bytes());
        t
    }

    #[test]
    fn text_with_its_colours_survives_twice() {
        let say = "one \x1b[1;31mred\x1b[0m two\r\n\x1b[38;5;200mpink\x1b[48;2;1;2;3m on blue\x1b[0m\r\n\r\n\x1b[96mbright\x1b[0m \u{4f60}\u{597d}\r\nthis line is longer than the window is wide\r\n% ";
        let a = term(20, 6, say);
        let one = text(&a).unwrap();
        let two = text(&term(20, 6, &one)).unwrap();
        assert_eq!(one, two);
        assert!(one.contains("\x1b[0;1;31mred") && one.contains("38;5;200") && one.contains("48;2;1;2;3") && one.contains("\x1b[0;96mbright") && one.contains("\u{4f60}\u{597d}"));
        // A long line is one line again, whatever the width of the new window.
        assert!(one.contains("this line is longer than the window is wide\r\n"), "{one:?}");
        assert!(one.contains("\r\n\r\n"));
    }

    #[test]
    fn nothing_hidden_and_no_command_is_written_down() {
        let t = text(&term(40, 4, "pass \x1b[8msecret\x1b[0m\tend\r\n")).unwrap();
        assert!(!t.contains("secret") && t.contains("end"), "{t:?}");
        assert!(!t.contains('\t'));
        assert_eq!(text(&term(40, 4, "")).unwrap(), "");
        // An editor has the screen.
        assert_eq!(text(&term(40, 4, "a\x1b[?1049hb")), None);
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let mut say = String::new();
        (0..5000).for_each(|i| say += &format!("line {i}\r\n"));
        let t = text(&term(40, 10, &say)).unwrap();
        assert_eq!(t.lines().count(), LINES as usize);
        assert!(t.ends_with("line 4999\r\n") && t.starts_with("line 3000\r\n"));
    }

    #[test]
    fn hears_the_folder_however_it_is_cut() {
        let here = std::env::var("COMPUTERNAME").unwrap_or_default();
        let say = format!("abc\x1b[31m\x1b]0;title\x07\x1b]7;file://{here}/home/me/a%20b\x07% ");
        for cut in 0..say.len() {
            let mut e = Ear::default();
            let (a, b) = say.as_bytes().split_at(cut);
            let got = e.hear(a).or(e.hear(b));
            assert_eq!(got.as_deref(), Some("/home/me/a b"), "{cut}");
        }
        let one = |s: &str| Ear::default().hear(s.as_bytes());
        assert_eq!(one("\x1b]7;file:///x\x1b\\").as_deref(), Some("/x"));
        assert_eq!(one("\x1b]9;9;\"C:\\My Files\"\x1b\\").as_deref(), Some("C:\\My Files"));
        assert_eq!(one("\x1b]7;file:///a\x07\x1b]7;file:///b\x07").as_deref(), Some("/b"));
        assert_eq!(one("\x1b]7;file://another-computer/x\x07"), None);
        assert_eq!(one("\x1b]7;no\x07\x1b]9;4;1\x07"), None);
    }

    /// Any text on the screen can claim to be a folder.
    #[test]
    fn a_folder_cannot_become_a_command() {
        let one = |s: &str| Ear::default().hear(s.as_bytes());
        for bad in ["/x\" --exec evil \"", "/x%22 --exec evil", "/x%0aevil", "/x\\", "relative", "-e evil", "~", ""] {
            assert_eq!(one(&format!("\x1b]7;file://{bad}\x07")), None, "{bad}");
            assert!(!safe(bad) || bad.contains('%'), "{bad}");
        }
        let args = ["-d", "Light", "--cd", "~"].map(String::from);
        assert_eq!(there("wsl.exe", &args, "/a b").0, ["--cd", "\"/a b\"", "-d", "Light"]);
        assert_eq!(there("wsl.exe", &args, "C:\\").0[1], "\"C:\"");
        assert_eq!(there("wsl.exe", &args, "/x\" -e evil").0, args);
        assert_eq!(there("wsl.exe", &args, "").0, args);
        assert_eq!(there("powershell.exe", &[], "/a"), (vec![], None));
        assert_eq!(there("powershell.exe", &[], "C:\\Windows").1, Some("C:\\Windows".into()));
        assert_eq!(there("powershell.exe", &[], "C:\\No Such Folder").1, None);
    }

    #[test]
    fn old_text_moves_up_as_the_shell_writes() {
        assert_eq!(lift(24, 0, 500), 23);
        assert_eq!(lift(24, 2, 500), 22);
        assert_eq!(lift(24, 24, 500), 0);
        assert_eq!(lift(24, 30, 500), 0);
        assert_eq!(lift(24, 1, 5), 5);
    }

    #[test]
    fn a_file_belongs_to_one_window() {
        assert!(Mine::take(Some("../config")).is_none() && Mine::take(Some("")).is_none());
        let a = Mine::take(None).unwrap();
        let s = Saved { when: "now".into(), place: [1, 2, 3, 4], front: 1, tabs: vec![Tab { folder: "/x".into(), text: "\x1b[0;31mred\r\n".into() }], ..Default::default() };
        a.write(&s);
        assert_eq!(a.read(), Some(s));
        let id = a.id.clone();
        assert!(Mine::take(Some(&id)).is_none() && !left_over().contains(&id));
        // The computer went off.
        drop(a);
        assert!(left_over().contains(&id));
        let b = Mine::take(Some(&id)).unwrap();
        assert!(!left_over().contains(&id));
        b.forget();
        drop(b);
        assert!(!left_over().contains(&id));
    }
}
