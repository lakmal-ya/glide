//! Talking with an AI: the small one on this computer (`brain.rs`), or Claude through Claude Code.
//!
//! What is said to Claude goes to Anthropic, so it is asked only when the user chose it, and changing
//! from one to the other begins anew: what was typed for the small one is never sent. Glide keeps the
//! talk in memory only.
use crate::app::{post, Msg};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Who {
    #[default]
    Small,
    Claude,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub me: bool,
    pub text: String,
    /// The same as it is shown.
    pub lines: Vec<String>,
    pub failed: bool,
}

#[derive(Default)]
pub struct Talk {
    pub who: Who,
    pub all: Vec<Said>,
    pub busy: bool,
    pub draft: String,
    /// Lines away from the end.
    pub up: usize,
    pub id: u32,
}

/// The question that counts. One with another number is given up.
static NOW: AtomicU32 = AtomicU32::new(0);

pub fn wanted(id: u32) -> bool {
    NOW.load(Ordering::Relaxed) == id
}
pub fn stop() {
    NOW.fetch_add(1, Ordering::Relaxed);
}

impl Talk {
    /// Begin anew, with this one.
    pub fn to(&mut self, who: Who) {
        stop();
        *self = Talk { who, draft: std::mem::take(&mut self.draft), ..Default::default() };
    }

    /// Send what is written. False if there is nothing to send, or it is still answering.
    pub fn ask(&mut self) -> bool {
        let text = self.draft.trim().to_string();
        if text.is_empty() || self.busy {
            return false;
        }
        self.draft.clear();
        self.all.push(Said { me: true, text, ..Default::default() });
        (self.busy, self.up) = (true, 0);
        self.id = NOW.fetch_add(1, Ordering::Relaxed) + 1;
        true
    }

    /// The questions and answers that go along, newest last: whole ones, as many as fit.
    pub fn past(&self, most: usize) -> Vec<(bool, String)> {
        let (mut out, mut size) = (vec![], 0);
        for s in self.all.iter().rev().filter(|s| !s.failed) {
            let text: String = s.text.chars().take(most).collect();
            size += text.len();
            if size > most && !out.is_empty() {
                break;
            }
            out.push((s.me, text));
        }
        // It has to begin with a question.
        while out.last().is_some_and(|l| !l.0) {
            out.pop();
        }
        out.reverse();
        out
    }

    /// A piece of the answer.
    pub fn add(&mut self, id: u32, piece: &str) -> bool {
        if id != self.id || !self.busy {
            return false;
        }
        if self.all.last().is_none_or(|l| l.me) {
            self.all.push(Said::default());
        }
        if let Some(l) = self.all.last_mut() {
            l.text += piece;
        }
        true
    }

    /// The end of it, or why there is none.
    pub fn end(&mut self, id: u32, trouble: Option<String>) -> bool {
        if id != self.id || !self.busy {
            return false;
        }
        self.busy = false;
        let empty = self.all.last().is_none_or(|l| l.me || l.text.trim().is_empty());
        if let Some(t) = trouble.or(empty.then(|| "There was no answer.".into())) {
            self.all.push(Said { text: t, failed: true, ..Default::default() });
        }
        true
    }

    #[cfg(test)]
    pub fn last_answer(&self) -> Option<&str> {
        self.all.last().filter(|l| !l.me && !l.failed).map(|l| l.text.as_str())
    }
}

/// In lines this wide. Line ends stay, words too long for a line are cut.
pub fn wrap(text: &str, most: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut out = vec![];
    for part in text.replace("**", "").trim().lines() {
        let mut line = String::new();
        for word in part.split_whitespace() {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if width(&longer) <= most {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                line.push(c);
                if width(&line) > most && line.chars().count() > 1 {
                    line.pop();
                    out.push(std::mem::replace(&mut line, c.to_string()));
                }
            }
        }
        out.push(line);
    }
    out
}

/// Does it look like a question for an AI, not like the name of an app?
pub fn question(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    let first = t.split_whitespace().next().unwrap_or("");
    let many = t.split_whitespace().count();
    many > 1 && (t.ends_with('?') || (many > 2 && ["what", "who", "how", "why", "when", "where", "which", "can", "could", "is", "are", "do", "does", "should", "write", "explain", "translate", "tell", "give", "help", "rewrite", "summarize", "summarise"].contains(&first)))
}

// ───── Claude ─────

/// Where Claude Code is, if it is here.
pub fn claude() -> Option<&'static PathBuf> {
    static AT: OnceLock<Option<PathBuf>> = OnceLock::new();
    AT.get_or_init(|| {
        if cfg!(test) {
            return None;
        }
        let of = |v: &str, rest: &str| std::env::var_os(v).map(|h| PathBuf::from(h).join(rest));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut all: Vec<PathBuf> = std::env::split_paths(&path).filter(|p| p.is_absolute()).collect();
        all.extend(of("USERPROFILE", ".local\\bin"));
        all.extend(of("LOCALAPPDATA", "Microsoft\\WinGet\\Links"));
        all.into_iter().map(|d| d.join("claude.exe")).find(|f| f.is_file())
    })
    .as_ref()
}

const MANNER: &str = "You are the assistant in the search of a desktop. Answer in plain text without markdown, short unless asked for more, in the language of the question. You cannot see or change anything on the computer. The input is the talk so far; answer its last message.";

/// A piece of the answer, or that it failed and why.
fn event(line: &str) -> Option<Result<String, String>> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "stream_event" => {
            let e = &v["event"];
            // Something was looked up before: a new part begins.
            if e["type"] == "content_block_start" && e["index"].as_u64() > Some(0) && e["content_block"]["type"] == "text" {
                return Some(Ok(" ".into()));
            }
            e["delta"]["text"].as_str().map(|t| Ok(t.into()))
        }
        "result" if v["is_error"] == true => Some(Err(v["result"].as_str().unwrap_or("Claude could not answer.").into())),
        _ => None,
    }
}

/// On a thread of its own; it answers with `Msg::Piece` and `Msg::Answered`.
pub fn ask_claude(id: u32, past: Vec<(bool, String)>, today: String, model: String) {
    let _ = std::thread::Builder::new().name("claude".into()).spawn(move || {
        let r = talk(id, &past, &today, &model);
        post(Msg::Answered(id, r.err()));
    });
}

fn talk(id: u32, past: &[(bool, String)], today: &str, model: &str) -> Result<(), String> {
    let exe = claude().ok_or("Claude Code is not installed.")?;
    // An empty folder: nothing of the user's projects goes along.
    let dir = crate::config::dir().join("claude");
    let _ = std::fs::create_dir_all(&dir);
    let mut c = Command::new(exe)
        .args(["-p", "--safe-mode", "--strict-mcp-config", "--no-session-persistence", "--tools", "WebSearch", "--allowedTools", "WebSearch"])
        .args(["--output-format", "stream-json", "--include-partial-messages", "--verbose", "--model", model, "--system-prompt", &format!("{MANNER} Today is {today}.")])
        .current_dir(&dir)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Claude Code does not start.")?;
    if let Some(mut to) = c.stdin.take() {
        let all: Vec<String> = past.iter().map(|(me, t)| format!("{}: {t}", if *me { "User" } else { "Assistant" })).collect();
        let _ = to.write_all(all.join("\n\n").as_bytes());
    }
    let out = c.stdout.take().ok_or("Claude Code does not answer.")?;
    // Reading waits as long as nothing comes, so somebody else ends it when it is no longer wanted.
    let c = std::sync::Arc::new(std::sync::Mutex::new(c));
    let (done, over) = std::sync::mpsc::channel::<()>();
    let late = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let guard = {
        let (c, late) = (c.clone(), late.clone());
        std::thread::spawn(move || {
            let since = Instant::now();
            while over.recv_timeout(Duration::from_millis(200)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                late.store(since.elapsed() > Duration::from_secs(120), Ordering::Relaxed);
                if !wanted(id) || late.load(Ordering::Relaxed) {
                    break;
                }
            }
            if let Ok(mut c) = c.lock() {
                // Its last lines are read; it has nothing more to do.
                let _ = c.kill();
                let _ = c.wait();
            }
        })
    };
    let mut r = Ok(());
    let mut flow = Flow::new(id);
    for line in BufReader::new(out).lines().map_while(Result::ok) {
        match event(&line) {
            Some(Ok(t)) => flow.add(&t),
            Some(Err(e)) => r = Err(if e.contains("/login") || e.contains("API key") { "Claude Code is not signed in. Open a terminal, type claude and follow it.".into() } else { e }),
            None => {}
        }
    }
    flow.flush();
    let _ = done.send(());
    let _ = guard.join();
    if late.load(Ordering::Relaxed) { Err("It took too long.".into()) } else { r }
}

/// Not every syllable needs a new picture.
pub struct Flow {
    id: u32,
    text: String,
    last: Instant,
}
impl Flow {
    pub fn new(id: u32) -> Flow {
        Flow { id, text: String::new(), last: Instant::now() }
    }
    pub fn add(&mut self, t: &str) {
        self.text += t;
        if self.last.elapsed() > Duration::from_millis(70) {
            self.flush();
        }
    }
    pub fn flush(&mut self) {
        if !self.text.is_empty() {
            post(Msg::Piece(self.id, std::mem::take(&mut self.text)));
        }
        self.last = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn said(t: &mut Talk, q: &str, a: &str) {
        t.draft = q.into();
        assert!(t.ask());
        assert!(t.add(t.id, a) && t.end(t.id, None));
    }

    #[test]
    fn a_talk() {
        let mut t = Talk::default();
        assert!(!t.ask());
        t.draft = " Hello ".into();
        assert!(t.ask() && t.draft.is_empty() && t.busy);
        t.draft = "again".into();
        assert!(!t.ask(), "one question at a time");
        let old = t.id;
        assert!(t.add(old, "Hi") && t.add(old, " there") && t.last_answer() == Some("Hi there"));
        assert!(!t.add(old + 7, "from another question"));
        assert!(t.end(old, None) && !t.end(old, None) && !t.add(old, "late"));
        assert_eq!(t.past(1000), [(true, "Hello".into()), (false, "Hi there".into())]);
        assert!(t.ask() && t.end(t.id, None));
        assert!(t.all.last().unwrap().failed && t.last_answer().is_none());
    }

    /// What was typed for the AI on this computer must not go to the one that is not.
    #[test]
    fn nothing_moves_from_one_to_the_other() {
        let mut t = Talk::default();
        said(&mut t, "my secret plan", "ok");
        t.to(Who::Claude);
        assert!(t.all.is_empty() && t.past(9999).is_empty() && t.who == Who::Claude);
    }

    #[test]
    fn a_long_talk_loses_its_beginning() {
        let mut t = Talk::default();
        for i in 0..20 {
            said(&mut t, &format!("question {i}"), &"answer ".repeat(20));
        }
        let p = t.past(600);
        assert!(p[0].0 && p.len() < 10 && p.last().unwrap().1.starts_with("answer"));
        t.draft = "x".repeat(5000);
        assert!(t.ask());
        assert_eq!(t.past(600).iter().map(|p| p.1.len()).collect::<Vec<_>>(), [600]);
    }

    #[test]
    fn lines() {
        let w = |s: &str| s.chars().count() as f32;
        assert_eq!(wrap("one two three\n\n**four**", 7.0, w), ["one two", "three", "", "four"]);
        assert_eq!(wrap("abcdefghij kl", 4.0, w), ["abcd", "efgh", "ij", "kl"]);
        assert!(wrap("", 4.0, w).is_empty());
    }

    #[test]
    fn what_is_a_question() {
        for q in ["what is a kernel", "how do I sleep better?", "vs code?", "translate good morning to French"] {
            assert!(question(q), "{q}");
        }
        for q in ["firefox", "vs code", "who?", "invoice march", "is it", "12*7"] {
            assert!(!question(q), "{q}");
        }
    }

    #[test]
    fn what_claude_code_says() {
        assert_eq!(event(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}}"#), Some(Ok("Hi".into())));
        assert_eq!(event(r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}}"#), None);
        assert_eq!(event(r#"{"type":"result","is_error":true,"result":"Please run /login"}"#), Some(Err("Please run /login".into())));
        assert_eq!(event(r#"{"type":"result","is_error":false,"result":"Hi"}"#), None);
        assert_eq!(event("not json"), None);
    }
}
