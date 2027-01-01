//! How many tokens Claude Code used, and how much of the plan is left.
//!
//! Claude Code writes every answer with its token count to files on this computer; they are read
//! here and nothing is sent anywhere. What the plan still allows is in its settings file, as of
//! the last time Claude Code asked for it. Of both, only the numbers are taken.
use crate::app::{post, Msg};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows::Win32::System::SystemInformation::*;

const DAY: i64 = 86_400;
/// Parts of the last 24 hours in the graph.
pub const PARTS: usize = 48;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    /// Read and written anew.
    pub fresh: u64,
    /// Read again from the cache, which costs little.
    pub cached: u64,
    /// In dollars, at the prices of the API.
    pub cost: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limit {
    pub percent: f32,
    /// Seconds since 1970.
    pub resets: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ai {
    pub graph: Vec<f32>,
    pub today: Sum,
    pub week: Sum,
    pub month: Sum,
    /// Of the last seven days, the dearest first.
    pub models: Vec<(String, Sum)>,
    pub projects: Vec<(String, Sum)>,
    pub session: Option<Limit>,
    pub weekly: Option<Limit>,
    /// When Claude Code asked for the two above.
    pub asked: i64,
}

#[derive(Clone, Copy)]
struct Entry {
    at: i64,
    model: u16,
    project: u16,
    sum: Sum,
}

#[derive(Deserialize)]
struct Record<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    timestamp: Cow<'a, str>,
    #[serde(rename = "requestId", borrow, default)]
    request: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow)]
    message: Message<'a>,
}
#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Cow<'a, str>,
    usage: Usage,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<Creation>,
    server_tool_use: Option<Server>,
    speed: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Creation {
    ephemeral_1h_input_tokens: Option<u64>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Server {
    web_search_requests: Option<u64>,
}

/// Dollars for a million tokens in and out, and the part of the first that the cache costs.
/// From platform.claude.com/docs/en/about-claude/pricing, 28 December 2026.
fn price(model: &str, prompt: u64) -> Option<(f64, f64, f64)> {
    let m = model.strip_prefix("claude-")?;
    let is = |s: &str| m == s || m.strip_prefix(s).is_some_and(|r| r.starts_with("-20"));
    let any = |l: &[&str]| l.iter().any(|s| is(s));
    Some(match () {
        _ if any(&["fable-5-2", "mythos-5-2"]) => (8.0, 40.0, 0.025),
        _ if any(&["fable-5-1", "mythos-5-1"]) => (10.0, 50.0, 0.025),
        _ if any(&["fable-5", "mythos-5"]) => (10.0, 50.0, 0.1),
        _ if any(&["opus-5-6", "opus-5-5"]) => (4.0, 20.0, 0.05),
        _ if any(&["opus-5", "opus-4-8", "opus-4-7", "opus-4-6", "opus-4-5"]) => (5.0, 25.0, 0.1),
        _ if any(&["sonnet-5-6", "sonnet-5-5"]) => (2.0, 10.0, 0.05),
        _ if is("sonnet-5") => (2.0, 10.0, 0.1),
        _ if any(&["sonnet-4-6", "sonnet-4-5"]) => (3.0, 15.0, 0.1),
        _ if is("haiku-5-5") && prompt > 100_000 => (0.5, 2.5, 0.1),
        _ if is("haiku-5-5") => (0.1, 0.5, 0.1),
        _ if is("haiku-4-5") => (1.0, 5.0, 0.1),
        _ => return None,
    })
}

fn sum(model: &str, u: &Usage) -> Sum {
    let n = |v: Option<u64>| v.unwrap_or(0);
    let (input, output, read, write) = (n(u.input_tokens), n(u.output_tokens), n(u.cache_read_input_tokens), n(u.cache_creation_input_tokens));
    let long = u.cache_creation.as_ref().map_or(0, |c| n(c.ephemeral_1h_input_tokens)).min(write);
    let cost = price(model, input + read + write).map_or(0.0, |(i, o, part)| {
        let fast = if u.speed.as_deref() == Some("fast") { 2.0 } else { 1.0 };
        let tokens = input as f64 * i + output as f64 * o + read as f64 * i * part + (write - long) as f64 * i * 1.25 + long as f64 * i * 2.0;
        tokens * fast / 1e6 + u.server_tool_use.as_ref().map_or(0, |s| n(s.web_search_requests)) as f64 * 0.01
    });
    Sum { fresh: input + output + write, cached: read, cost }
}

/// "2026-12-28T08:35:12.714Z", also with "+00:00" at the end; always UTC here.
fn seconds(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Days since 1970, counting years from March.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some(days * DAY + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

pub fn now() -> i64 {
    #[cfg(test)]
    if let Some(t) = STOPPED.get() {
        return t;
    }
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// For pictures that look the same every day.
#[cfg(test)]
thread_local!(pub static STOPPED: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) });

/// When this day began here.
pub fn midnight(now: i64) -> i64 {
    #[cfg(test)]
    if STOPPED.get().is_some() {
        return now.div_euclid(DAY) * DAY;
    }
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let day = |t: &windows::Win32::Foundation::SYSTEMTIME| t.wHour as i64 * 60 + t.wMinute as i64;
    // Between -12 and +14 hours, whatever the date does.
    let mut ahead = day(&l) - day(&u);
    if l.wDay != u.wDay {
        let next = if l.wDay as i32 - u.wDay as i32 == 1 || (l.wDay == 1 && u.wDay > 1) { 1 } else { -1 };
        ahead += next * 1440;
    }
    let ahead = ahead * 60;
    (now + ahead).div_euclid(DAY) * DAY - ahead
}

#[derive(Default)]
struct Books {
    entries: HashMap<u64, Entry>,
    names: Vec<String>,
    /// How far each file has been read.
    read: HashMap<PathBuf, u64>,
}

impl Books {
    fn name(&mut self, s: &str) -> u16 {
        match self.names.iter().position(|n| n == s) {
            Some(i) => i as u16,
            None => {
                self.names.push(s.into());
                (self.names.len() - 1) as u16
            }
        }
    }

    fn line(&mut self, l: &[u8]) {
        let has = |w: &[u8]| l.windows(w.len()).any(|x| x == w);
        if !has(b"\"usage\"") {
            return;
        }
        let Ok(r) = serde_json::from_slice::<Record>(l) else { return };
        // Notes of the program itself have no model.
        if r.kind != "assistant" || r.message.model.starts_with('<') {
            return;
        }
        let Some(at) = seconds(&r.timestamp) else { return };
        // An answer is written several times while it grows; the last one counts.
        let mut h = DefaultHasher::new();
        (&r.message.id, &r.request).hash(&mut h);
        let place = r.cwd.as_deref().unwrap_or("").trim_end_matches(['/', '\\']);
        let place = place.rsplit(['/', '\\']).next().unwrap_or("").to_string();
        let (model, project) = (self.name(&r.message.model), self.name(&place));
        self.entries.insert(h.finish(), Entry { at, model, project, sum: sum(&r.message.model, &r.message.usage) });
    }

    fn file(&mut self, p: &Path, len: u64) -> std::io::Result<()> {
        let from = self.read.get(p).copied().filter(|n| *n <= len).unwrap_or(0);
        if from == len {
            return Ok(());
        }
        let mut f = std::fs::File::open(p)?;
        f.seek(SeekFrom::Start(from))?;
        let (mut r, mut at, mut buf) = (BufReader::with_capacity(256 << 10, f), from, vec![]);
        loop {
            buf.clear();
            let n = r.read_until(b'\n', &mut buf)?;
            // Half a line is still being written.
            if n == 0 || buf.last() != Some(&b'\n') {
                break;
            }
            at += n as u64;
            self.line(&buf);
        }
        self.read.insert(p.into(), at);
        Ok(())
    }

    fn folder(&mut self, d: &Path, since: SystemTime, deep: u8) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() && deep > 0 {
                self.folder(&e.path(), since, deep - 1);
            } else if m.is_file() && m.modified().is_ok_and(|t| t > since) && e.path().extension().is_some_and(|x| x == "jsonl") {
                let _ = self.file(&e.path(), m.len());
            }
        }
    }

    fn total(&self, now: i64, midnight: i64) -> Ai {
        let mut a = Ai { graph: vec![0.0; PARTS], ..Default::default() };
        let (mut models, mut projects) = (HashMap::new(), HashMap::new());
        let add = |s: &mut Sum, e: &Entry| *s = Sum { fresh: s.fresh + e.sum.fresh, cached: s.cached + e.sum.cached, cost: s.cost + e.sum.cost };
        for e in self.entries.values() {
            let age = now - e.at;
            if e.at >= midnight {
                add(&mut a.today, e);
            }
            if age < 7 * DAY {
                add(&mut a.week, e);
                add(models.entry(e.model).or_default(), e);
                add(projects.entry(e.project).or_default(), e);
            }
            if age < 30 * DAY {
                add(&mut a.month, e);
            }
            if (0..DAY).contains(&age) {
                a.graph[PARTS - 1 - (age * PARTS as i64 / DAY) as usize] += e.sum.cost as f32;
            }
        }
        let list = |m: HashMap<u16, Sum>| {
            let mut v: Vec<_> = m.into_iter().map(|(i, s)| (self.names[i as usize].clone(), s)).collect();
            v.sort_by(|a, b| b.1.cost.total_cmp(&a.1.cost).then(a.0.cmp(&b.0)));
            v
        };
        (a.models, a.projects) = (list(models), list(projects));
        a
    }
}

#[derive(Deserialize)]
struct Settings {
    #[serde(rename = "cachedUsageUtilization")]
    cached: Option<Cached>,
}
#[derive(Deserialize)]
struct Cached {
    #[serde(rename = "fetchedAtMs")]
    at: i64,
    utilization: Windows,
}
#[derive(Deserialize)]
struct Windows {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
}
#[derive(Deserialize)]
struct Window {
    utilization: Option<f32>,
    resets_at: Option<String>,
}

fn limits(json: &str) -> Option<(i64, Option<Limit>, Option<Limit>)> {
    let c = serde_json::from_str::<Settings>(json).ok()?.cached?;
    let one = |w: Option<Window>| w.and_then(|w| Some(Limit { percent: w.utilization?, resets: seconds(&w.resets_at?)? }));
    Some((c.at / 1000, one(c.utilization.five_hour), one(c.utilization.seven_day)))
}

/// "claude-opus-5-6" as people say it.
pub fn spoken(model: &str) -> String {
    let mut parts = model.trim_start_matches("claude-").split('-');
    let name = parts.next().unwrap_or("");
    let digits: Vec<&str> = parts.take_while(|p| p.len() < 3).collect();
    format!("{}{} {}", name.get(..1).unwrap_or("").to_uppercase(), name.get(1..).unwrap_or(""), digits.join(".")).trim().into()
}

impl Limit {
    /// The part used and what is left in words. The number may be old, and use only grows; once
    /// the time is over, nobody here knows what the new one has seen.
    pub fn left(&self, now: i64, asked: i64) -> (f32, String) {
        let left = (100.0 - self.percent).max(0.0);
        match now {
            n if n >= self.resets => (0.0, "not known".into()),
            n if n - asked > 600 => (self.percent / 100.0, format!("up to {left:.0}% left")),
            _ => (self.percent / 100.0, format!("{left:.0}% left")),
        }
    }
}

pub fn count(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.0}K", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{:.2}B", n as f64 / 1e9),
    }
}

pub fn money(v: f64) -> String {
    if v < 100.0 { format!("${v:.2}") } else { format!("${v:.0}") }
}

/// "3 h 20 min" from seconds.
pub fn span(s: i64) -> String {
    match s / 60 {
        m if m < 60 => format!("{} min", m.max(1)),
        m if m < 24 * 60 => format!("{} h {} min", m / 60, m % 60),
        m => format!("{} d {} h", m / 1440, m % 1440 / 60),
    }
}

pub fn start() {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|h| h.join(".claude\\projects").is_dir()) else { return };
    std::thread::spawn(move || {
        use windows::Win32::System::Threading::*;
        unsafe {
            // Hundreds of megabytes the first time; everything else goes first.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let (mut books, mut last) = (Books::default(), None);
        loop {
            let now = now();
            books.folder(&home.join(".claude\\projects"), SystemTime::now() - Duration::from_secs(30 * DAY as u64), 4);
            books.entries.retain(|_, e| now - e.at < 31 * DAY);
            let mut a = books.total(now, midnight(now));
            if let Some((at, session, weekly)) = std::fs::read_to_string(home.join(".claude.json")).ok().and_then(|t| limits(&t)) {
                (a.asked, a.session, a.weekly) = (at, session, weekly);
            }
            if last.as_ref() != Some(&a) {
                post(Msg::Ai(Box::new(a.clone())));
                last = Some(a);
            }
            std::thread::sleep(Duration::from_secs(20));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-12-28T08:35:12.714Z","requestId":"r1","cwd":"c:\\Project\\windows app","message":{"id":"m1","model":"claude-opus-5-6","content":[{"text":"a \"usage\""}],"usage":{"input_tokens":1000000,"output_tokens":OUT,"cache_read_input_tokens":1000000,"cache_creation_input_tokens":2000000,"cache_creation":{"ephemeral_1h_input_tokens":1000000}}}}"#;
    #[test]
    fn an_answer_counts_once_with_its_last_numbers() {
        let mut b = Books::default();
        b.line(LINE.replace("OUT", "5").as_bytes());
        b.line(LINE.replace("OUT", "1000000").as_bytes());
        let at = seconds("2026-12-28T08:35:12").unwrap();
        let a = b.total(at + 60, at - 60);
        // 4 in, 20 out, 0.2 read, 5 and 8 written.
        assert!((a.today.cost - 37.2).abs() < 1e-6, "{}", a.today.cost);
        assert_eq!((a.today.fresh, a.today.cached), (4_000_000, 1_000_000));
        assert_eq!((a.projects[0].0.as_str(), spoken(&a.models[0].0).as_str()), ("windows app", "Opus 5.6"));
        assert!((a.graph[PARTS - 1] - 37.2).abs() < 1e-3);
        assert_eq!(b.total(at + 8 * DAY, at + 7 * DAY).week, Sum::default());
    }
    #[test]
    fn times_and_days() {
        assert_eq!(seconds("1970-01-02T00:00:01Z"), Some(DAY + 1));
        assert_eq!(seconds("2026-12-28T00:00:00.000Z"), Some(1_798_416_000));
        let n = now();
        assert!((0..DAY).contains(&(n - midnight(n))));
        assert_eq!((span(59), span(12_000), span(180_000)), ("1 min".into(), "3 h 20 min".into(), "2 d 2 h".into()));
    }
    #[test]
    fn prices_do_not_mix_up_versions() {
        assert_eq!(price("claude-opus-5", 0).unwrap().0, 5.0);
        assert_eq!(price("claude-opus-5-5", 0).unwrap().0, 4.0);
        assert_eq!(price("claude-haiku-4-5-20251001", 0).unwrap().0, 1.0);
        assert_eq!(price("claude-haiku-5-5", 200_000).unwrap().0, 0.5);
        assert!(price("claude-opus-9", 0).is_none() && price("gpt", 0).is_none());
    }
    #[test]
    fn what_the_plan_allows() {
        let j = r#"{"x":1,"cachedUsageUtilization":{"fetchedAtMs":5000,"utilization":{"five_hour":{"utilization":34,"resets_at":"1970-01-01T01:00:00+00:00"},"seven_day":null}}}"#;
        assert_eq!(limits(j), Some((5, Some(Limit { percent: 34.0, resets: 3600 }), None)));
        assert_eq!(limits("{}"), None);
    }
    #[test]
    fn old_limits_are_no_promise() {
        let l = Limit { percent: 34.0, resets: 9000 };
        assert_eq!(l.left(1000, 900), (0.34, "66% left".into()));
        assert_eq!(l.left(8000, 900), (0.34, "up to 66% left".into()));
        assert_eq!(l.left(9000, 900), (0.0, "not known".into()));
    }
    /// The files of this laptop: only sums are printed.
    #[test]
    #[ignore]
    fn real_files() {
        let t = std::time::Instant::now();
        let mut b = Books::default();
        b.folder(&PathBuf::from(std::env::var("USERPROFILE").unwrap()).join(".claude\\projects"), SystemTime::now() - Duration::from_secs(30 * DAY as u64), 4);
        let first = t.elapsed();
        let a = b.total(now(), midnight(now()));
        println!("{} answers, first {first:?}\ntoday {:?}\nweek {:?}\nmonth {:?}\n{:?}", b.entries.len(), a.today, a.week, a.month, a.models);
    }
}
