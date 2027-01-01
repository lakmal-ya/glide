//! What was busy, for the last 30 days: once a minute the programs that worked the most, had the
//! most memory or moved the most data. One file a day in the folder of the settings, about 200 KB
//! each; only names of programs and numbers, and nothing leaves this computer.
use crate::memory::{raw, Process};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

pub const DAYS: i64 = 30;
const MARK: &[u8; 4] = b"GLH1";
const NAME: u8 = 1;
const MINUTE: u8 = 2;
/// How many get in for their work, their memory and their data.
const MOST: [usize; 3] = [6, 6, 3];

#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub exe: std::sync::Arc<str>,
    /// Part of the whole processor.
    pub cpu: f32,
    pub mb: u32,
    pub kb: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Minute {
    /// Minutes since 1970.
    pub at: i64,
    pub cpu: f32,
    pub mem: f32,
    pub apps: Vec<Used>,
}

type Id = (u32, u64);
type Shot = HashMap<Id, (u64, u64)>;

fn shot(all: &[Process]) -> Shot {
    all.iter().map(|p| ((p.pid, p.born), (p.cpu, p.moved))).collect()
}

/// The ones worth writing down, all processes of a program together.
fn busiest(was: &Shot, all: &[Process], seconds: f32, cores: f32) -> Vec<Used> {
    let mut sum: HashMap<String, (u64, u64, u64)> = HashMap::new();
    for p in all.iter().filter(|p| p.pid != 0) {
        let (cpu, moved) = was.get(&(p.pid, p.born)).copied().unwrap_or_default();
        let s = sum.entry(p.name.to_lowercase()).or_default();
        *s = (s.0 + p.cpu.saturating_sub(cpu), s.1 + p.own, s.2 + p.moved.saturating_sub(moved));
    }
    let all: Vec<_> = sum.into_iter().collect();
    let mut chosen: Vec<usize> = vec![];
    for (n, by) in MOST.into_iter().zip([|a: &(u64, u64, u64)| a.0, |a: &(u64, u64, u64)| a.1, |a: &(u64, u64, u64)| a.2]) {
        let mut order: Vec<usize> = (0..all.len()).filter(|i| by(&all[*i].1) > 0).collect();
        order.sort_by_key(|i| (std::cmp::Reverse(by(&all[*i].1)), &all[*i].0));
        chosen.extend(order.into_iter().take(n));
    }
    chosen.sort();
    chosen.dedup();
    chosen.into_iter().map(|i| {
        let (exe, (cpu, own, moved)) = &all[i];
        Used { exe: exe.as_str().into(), cpu: (*cpu as f32 / 1e7 / seconds / cores).min(1.0), mb: (own >> 20) as u32, kb: (moved >> 10).min(u32::MAX as u64) as u32 }
    }).collect()
}

/// The file of one day. A name is written once; after that its number stands for it.
#[derive(Default)]
struct Day {
    names: Vec<std::sync::Arc<str>>,
}

impl Day {
    fn write(&mut self, m: &Minute) -> Vec<u8> {
        let part = |v: f32| ((v.clamp(0.0, 1.0) * 10_000.0).round() as u16).to_le_bytes();
        let (mut out, mut lines) = (vec![], vec![]);
        for u in m.apps.iter().take(255) {
            let i = self.names.iter().position(|n| *n == u.exe).unwrap_or_else(|| {
                let mut end = u.exe.len().min(255);
                while !u.exe.is_char_boundary(end) {
                    end -= 1;
                }
                out.extend([NAME, end as u8]);
                out.extend(&u.exe.as_bytes()[..end]);
                self.names.push(u.exe.clone());
                self.names.len() - 1
            });
            lines.extend((i as u16).to_le_bytes());
            lines.extend(part(u.cpu));
            lines.extend((u.mb.min(65_535) as u16).to_le_bytes());
            lines.extend(u.kb.to_le_bytes());
        }
        out.push(MINUTE);
        out.extend((m.at as u32).to_le_bytes());
        out.extend(part(m.cpu));
        out.extend(part(m.mem));
        out.push((lines.len() / 10) as u8);
        out.extend(lines);
        out
    }

    /// What can be read, and how far that goes: the computer may have gone off in the middle of a line.
    fn read(&mut self, all: &[u8]) -> (Vec<Minute>, usize) {
        let mut out = vec![];
        if !all.starts_with(MARK) {
            return (out, 0);
        }
        let mut at = MARK.len();
        let two = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
        let four = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        loop {
            let rest = &all[at..];
            match rest.first() {
                Some(&NAME) if rest.len() >= 2 && rest.len() >= 2 + rest[1] as usize => {
                    let n = rest[1] as usize;
                    self.names.push(String::from_utf8_lossy(&rest[2..2 + n]).into());
                    at += 2 + n;
                }
                Some(&MINUTE) if rest.len() >= 10 && rest.len() >= 10 + rest[9] as usize * 10 => {
                    let n = rest[9] as usize;
                    let apps = rest[10..10 + n * 10].chunks_exact(10).filter_map(|l| Some(Used { exe: self.names.get(two(l) as usize)?.clone(), cpu: two(&l[2..]) as f32 / 1e4, mb: two(&l[4..]) as u32, kb: four(&l[6..]) })).collect();
                    out.push(Minute { at: four(&rest[1..]) as i64, cpu: two(&rest[5..]) as f32 / 1e4, mem: two(&rest[7..]) as f32 / 1e4, apps });
                    at += 10 + n * 10;
                }
                _ => return (out, at),
            }
        }
    }
}

pub fn folder() -> PathBuf {
    crate::config::dir().join("history")
}

fn file(dir: &Path, day: i64) -> PathBuf {
    let (y, m, d) = crate::views::civil(day);
    dir.join(format!("{y:04}-{m:02}-{d:02}.bin"))
}

/// The day here, counted from 1970.
fn today(now: i64) -> i64 {
    // Midnight here, in the time of Greenwich; half a day more is surely in the same day.
    (crate::ai::midnight(now) + 43_200).div_euclid(86_400)
}

/// Only files with the name of a day that is too long ago; nothing else in there is touched.
fn tidy(dir: &Path, day: i64) {
    let keep: Vec<_> = (0..DAYS).map(|i| file(dir, day - i)).collect();
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let form: String = name.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
        // One from tomorrow may come from a journey, and will be old one day too.
        if form == "0000-00-00.bin" && !keep.contains(&f) && f < file(dir, day) {
            let _ = std::fs::remove_file(f);
        }
    }
}

struct Writer {
    dir: PathBuf,
    day: i64,
    now: Day,
}

impl Writer {
    fn add(&mut self, m: &Minute, day: i64) -> std::io::Result<()> {
        let path = file(&self.dir, day);
        if day != self.day || !path.exists() {
            std::fs::create_dir_all(&self.dir)?;
            tidy(&self.dir, day);
            (self.day, self.now) = (day, Day::default());
            // It goes on after what is there; half a line at the end is cut off.
            let good = std::fs::read(&path).map_or(0, |b| self.now.read(&b).1);
            let f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&path)?;
            f.set_len(good as u64)?;
            if good == 0 {
                (&f).write_all(MARK)?;
            }
        }
        let known = self.now.names.len();
        let done = std::fs::OpenOptions::new().append(true).open(&path).and_then(|mut f| f.write_all(&self.now.write(m)));
        if done.is_err() {
            // Read again next time what really is in it.
            self.now.names.truncate(known);
            self.day = 0;
        }
        done
    }
}

static ON: AtomicBool = AtomicBool::new(false);
const PACE: Duration = Duration::from_secs(60);

fn watch() {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
    let mut load = crate::sys::Load::default();
    let mut to = Writer { dir: folder(), day: 0, now: Day::default() };
    let mut was: Option<(Instant, Shot)> = None;
    loop {
        if ON.load(Relaxed) {
            let all = raw();
            load.read();
            let seconds = was.as_ref().map(|w| w.0.elapsed().as_secs_f32());
            // After a sleep nobody knows which minute the work was done in.
            if let Some(((_, w), s)) = was.as_ref().zip(seconds).filter(|s| s.1 < 2.5 * PACE.as_secs_f32()) {
                let now = crate::ai::now();
                let m = Minute { at: now / 60, cpu: load.cpu, mem: load.mem, apps: busiest(w, &all, s, cores) };
                let _ = to.add(&m, today(now));
            }
            was = Some((Instant::now(), shot(&all)));
        } else {
            was = None;
        }
        std::thread::sleep(PACE);
    }
}

pub fn set(on: bool) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    ON.store(on, Relaxed);
    if on {
        STARTED.call_once(|| drop(std::thread::Builder::new().stack_size(256 << 10).spawn(watch)));
    }
}

/// Everything since `from`, in minutes since 1970.
pub fn read(dir: &Path, from: i64, now: i64) -> Vec<Minute> {
    // A day more on both sides: whoever travels changes the day.
    let mut out: Vec<Minute> = (today(from * 60) - 1..=today(now * 60) + 1).filter_map(|d| std::fs::read(file(dir, d)).ok()).flat_map(|b| Day::default().read(&b).0).filter(|m| m.at >= from && m.at <= now).collect();
    out.sort_by_key(|m| m.at);
    out
}

/// The ranges one can choose: name, minutes in a bar, bars.
pub const RANGES: [(&str, i64, usize); 4] = [("Hour", 1, 60), ("Day", 15, 96), ("Week", 120, 84), ("30 Days", 480, 90)];

/// The first minute of a range that ends now. Bars begin at the same times whenever one looks.
pub fn start(range: usize, now: i64) -> i64 {
    let (_, step, bars) = RANGES[range];
    (now.div_euclid(step) + 1 - bars as i64) * step
}

#[derive(Clone, Debug, PartialEq)]
pub struct Share {
    pub exe: std::sync::Arc<str>,
    /// On average, over all the time that was written down.
    pub cpu: f32,
    /// The most it had.
    pub mb: u32,
    pub kb: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sum {
    /// Processor and memory; nothing where Glide did not run.
    pub bars: Vec<Option<(f32, f32)>>,
    pub apps: Vec<Share>,
    pub minutes: usize,
}

/// `pick`: only this bar counts for the programs.
pub fn sum(all: &[Minute], from: i64, step: i64, bars: usize, pick: Option<usize>) -> Sum {
    let mut b = vec![(0.0f32, 0.0f32, 0u32); bars];
    let mut apps: HashMap<std::sync::Arc<str>, Share> = HashMap::new();
    let mut minutes = 0;
    for m in all.iter().filter(|m| m.at >= from) {
        let i = ((m.at - from) / step) as usize;
        let Some(x) = b.get_mut(i) else { continue };
        *x = (x.0 + m.cpu, x.1 + m.mem, x.2 + 1);
        if pick.is_some_and(|p| p != i) {
            continue;
        }
        minutes += 1;
        for u in &m.apps {
            let s = apps.entry(u.exe.clone()).or_insert_with(|| Share { exe: u.exe.clone(), cpu: 0.0, mb: 0, kb: 0 });
            (s.cpu, s.mb, s.kb) = (s.cpu + u.cpu, s.mb.max(u.mb), s.kb + u.kb as u64);
        }
    }
    let mut apps: Vec<Share> = apps.into_values().map(|s| Share { cpu: s.cpu / minutes.max(1) as f32, ..s }).collect();
    apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.exe.cmp(&b.exe)));
    Sum { bars: b.into_iter().map(|(c, m, n)| (n > 0).then(|| (c / n as f32, m / n as f32))).collect(), apps, minutes }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(name: &str, pid: u32, cpu: u64, mb: u64, moved: u64) -> Process {
        Process { name: name.into(), own: mb << 20, pid, born: 1, cpu, session: 1, moved }
    }
    fn minute(at: i64, apps: &[(&str, f32, u32, u32)]) -> Minute {
        Minute { at, cpu: 0.25, mem: 0.5, apps: apps.iter().map(|a| Used { exe: a.0.into(), cpu: a.1, mb: a.2, kb: a.3 }).collect() }
    }
    fn dir(name: &str) -> PathBuf {
        std::env::temp_dir().join("glide-unit-tests").join(format!("past-{name}-{}", std::process::id()))
    }

    #[test]
    fn who_works_who_is_large_and_who_moves_data_gets_in() {
        let mut all: Vec<Process> = (0..30).map(|i| p(&format!("small{i}.exe"), 100 + i, 0, 1, 0)).collect();
        all.extend([p("Busy.exe", 1, 60_000_000, 5, 0), p("busy.exe", 2, 60_000_000, 5, 0), p("large.exe", 3, 7, 4000, 0), p("mover.exe", 4, 0, 1, 9 << 30)]);
        let was = Shot::from([((3, 1), (7, 0))]);
        let u = busiest(&was, &all, 60.0, 2.0);
        let of = |n: &str| u.iter().find(|u| &*u.exe == n).unwrap();
        assert!((of("busy.exe").cpu - 0.1).abs() < 1e-5 && of("busy.exe").mb == 10);
        assert_eq!((of("large.exe").cpu, of("large.exe").mb), (0.0, 4000));
        assert_eq!(of("mover.exe").kb, 9 << 20);
        assert!(u.len() <= MOST.iter().sum::<usize>());
    }

    #[test]
    fn a_day_survives_the_file_and_half_a_line_does_no_harm() {
        let (a, b) = (minute(30_000_000, &[("a.exe", 0.5, 100, 7), ("ගොනුව.exe", 0.0, 70_000, 1)]), minute(30_000_001, &[("a.exe", 0.25, 90, 0)]));
        let mut d = Day::default();
        let mut bytes = MARK.to_vec();
        bytes.extend(d.write(&a));
        let first = bytes.len();
        bytes.extend(d.write(&b));
        let (back, end) = Day::default().read(&bytes);
        let mut a2 = a.clone();
        a2.apps[1].mb = 65_535;
        assert_eq!((back, end), (vec![a2.clone(), b], bytes.len()));
        // Cut anywhere: what was whole is still there, and nothing panics.
        for n in 0..bytes.len() {
            let (back, end) = Day::default().read(&bytes[..n]);
            assert!(end <= n && back.len() == (n >= first) as usize, "{n}");
        }
        assert_eq!(Day::default().read(b"something else"), (vec![], 0));
    }

    #[test]
    fn it_goes_on_after_a_crash_and_forgets_after_30_days() {
        let d = dir("files");
        std::fs::create_dir_all(&d).unwrap();
        let day = 20_800;
        for i in 0..40 {
            std::fs::write(file(&d, day - i), MARK).unwrap();
        }
        std::fs::write(d.join("mine.bin"), "x").unwrap();
        std::fs::write(d.join("2020-01-01.txt"), "x").unwrap();
        let at = day * 1440 + 600;
        let mut w = Writer { dir: d.clone(), day: 0, now: Day::default() };
        w.add(&minute(at, &[("a.exe", 0.5, 1, 1)]), day).unwrap();
        // The computer goes off in the middle of a line.
        let f = file(&d, day);
        let mut b = std::fs::read(&f).unwrap();
        b.extend([MINUTE, 1, 2, 3]);
        std::fs::write(&f, b).unwrap();
        let mut w = Writer { dir: d.clone(), day: 0, now: Day::default() };
        w.add(&minute(at + 1, &[("b.exe", 0.5, 1, 1), ("a.exe", 0.25, 1, 1)]), day).unwrap();
        let (all, _) = Day::default().read(&std::fs::read(&f).unwrap());
        let left = std::fs::read_dir(&d).unwrap().count();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(all, [minute(at, &[("a.exe", 0.5, 1, 1)]), minute(at + 1, &[("b.exe", 0.5, 1, 1), ("a.exe", 0.25, 1, 1)])]);
        // 30 days, and the two that are none of ours.
        assert_eq!(left, 32);
    }

    #[test]
    fn bars_and_programs_of_a_range() {
        let all = [minute(100, &[("a", 0.2, 10, 1), ("b", 0.1, 50, 0)]), minute(101, &[("a", 0.4, 30, 2)]), minute(110, &[("b", 0.9, 5, 0)]), minute(999, &[("c", 1.0, 1, 1)])];
        let s = sum(&all, 100, 5, 4, None);
        assert_eq!(s.bars, [Some((0.25, 0.5)), None, Some((0.25, 0.5)), None]);
        assert_eq!(s.minutes, 3);
        let names: Vec<&str> = s.apps.iter().map(|a| &*a.exe).collect();
        assert_eq!(names, ["b", "a"]);
        assert!((s.apps[1].cpu - 0.2).abs() < 1e-6 && s.apps[1].mb == 30 && s.apps[1].kb == 3);
        // One bar alone; the graph stays.
        let one = sum(&all, 100, 5, 4, Some(0));
        assert_eq!((one.bars, one.minutes, one.apps.len(), &*one.apps[0].exe), (s.bars, 2, 2, "a"));
    }

    #[test]
    fn every_range_ends_now() {
        for (i, (_, step, bars)) in RANGES.into_iter().enumerate() {
            for now in [29_000_000, 29_000_119, 29_000_479] {
                let from = start(i, now);
                assert!(from % step == 0 && (now - from) / step == bars as i64 - 1);
                // Older files would be gone.
                assert!(now - from <= DAYS * 1440);
            }
        }
    }
}
