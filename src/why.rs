//! Why the computer is slow, in words: who works hard, who moves much data, who grows and grows.
use crate::memory::{words, Process};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;

/// Seconds the processor is watched for: a short burst is no reason.
const SPAN: f32 = 10.0;
/// Memory is written down once in so many seconds, and kept for an hour.
const PACE: f32 = 60.0;
const KEPT: usize = 60;
/// Minutes before anything is said about growing: programs grow while they start.
const LEAST: usize = 20;
const GB: f32 = (1u64 << 30) as f32;

type Id = (u32, u64);
/// When, and what each process had used by then: time in 100 ns, bytes moved.
type Shot = (Instant, HashMap<Id, (u64, u64)>);

#[derive(Default)]
pub struct Why {
    shots: VecDeque<Shot>,
    sizes: HashMap<String, VecDeque<u64>>,
    noted: Option<Instant>,
}

/// One program, all its processes together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub exe: String,
    /// Part of the whole processor.
    pub cpu: f32,
    /// Bytes read and written in a second.
    pub data: f32,
}

fn low(p: &Process) -> String {
    p.name.to_lowercase()
}

/// Has it grown all the time, and by how much? A program that was given work once and stays there has not.
fn grown(v: &VecDeque<u64>) -> Option<u64> {
    if v.len() < LEAST {
        return None;
    }
    let third = v.len() / 3;
    let mean = |from: usize| v.iter().skip(from).take(third).sum::<u64>() / third as u64;
    let (a, b, c) = (mean(0), mean(third), mean(v.len() - third));
    let all = c.checked_sub(a)?;
    let steady = b > a + all / 4 && c > b + all / 4;
    (steady && all >= 400 << 20 && all > a / 4).then(|| v.back().unwrap_or(&c).saturating_sub(v[0]))
}

impl Why {
    /// Sizes, once in a minute; asks for the processes only when it is time.
    pub fn note(&mut self, all: impl FnOnce() -> Vec<Process>) {
        let since = self.noted.map(|t| t.elapsed().as_secs_f32());
        if since.is_some_and(|s| s < PACE) {
            return;
        }
        // The laptop slept, or nobody looked: a gap says nothing about growing.
        if since.is_some_and(|s| s > 5.0 * PACE) {
            self.sizes.clear();
        }
        self.noted = Some(Instant::now());
        self.sizes_of(&all());
    }

    fn sizes_of(&mut self, all: &[Process]) {
        let mut now: HashMap<String, u64> = HashMap::new();
        for p in all {
            *now.entry(low(p)).or_default() += p.own;
        }
        self.sizes.retain(|k, _| now.contains_key(k));
        for (k, bytes) in now.into_iter().filter(|n| n.1 > 100 << 20 && n.0 != "memory compression") {
            let v = self.sizes.entry(k).or_default();
            v.push_back(bytes);
            if v.len() > KEPT {
                v.pop_front();
            }
        }
    }

    /// The work of the last seconds; nothing at the first look.
    pub fn look(&mut self, all: &[Process]) -> Option<Vec<Work>> {
        let now = Instant::now();
        // From an earlier time the panel was open.
        if self.shots.back().is_some_and(|s| (now - s.0).as_secs_f32() > SPAN) {
            self.shots.clear();
        }
        while self.shots.len() > 1 && (now - self.shots[1].0).as_secs_f32() >= SPAN {
            self.shots.pop_front();
        }
        let out = self.shots.front().map(|s| (s, (now - s.0).as_secs_f32())).filter(|s| s.1 >= 1.0).map(|((_, was), seconds)| {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
            work(was, all, seconds, cores)
        });
        self.shots.push_back((now, all.iter().map(|p| ((p.pid, p.born), (p.cpu, p.moved))).collect()));
        out
    }

    fn growing(&self) -> Option<(&str, u64, usize)> {
        self.sizes.iter().filter_map(|(k, v)| Some((k.as_str(), grown(v)?, v.len()))).max_by_key(|g| g.1)
    }

    /// At most two reasons, the heaviest first.
    pub fn say(&self, work: Option<&[Work]>, part: f32, largest: Option<(&str, u64)>, disk: f32) -> Vec<String> {
        let mut out = vec![];
        if part >= 0.88 {
            let who = largest.map(|(n, b)| format!(" {n} has the most, {:.1} GB.", b as f32 / GB)).unwrap_or_default();
            out.push(format!("The memory is {:.0} % full.{who}", part * 100.0));
        }
        for w in work.unwrap_or_default().iter().filter(|w| w.cpu >= 0.2).take(1) {
            out.push(format!("{} keeps the processor busy: {:.0} % of it.", words(&w.exe), w.cpu * 100.0));
        }
        if let Some(w) = work.unwrap_or_default().iter().max_by(|a, b| a.data.total_cmp(&b.data)).filter(|w| w.data >= 80e6) {
            out.push(format!("{} moves a lot of data: {:.0} MB in a second.", words(&w.exe), w.data / 1e6));
        }
        if let Some((k, bytes, minutes)) = self.growing() {
            out.push(format!("{} keeps growing: {:.1} GB more in {minutes} minutes. Starting it again helps.", words(k), bytes as f32 / GB));
        }
        if disk >= 0.95 {
            out.push(format!("The disk is {:.0} % full; Windows needs some room.", disk * 100.0));
        }
        out.truncate(2);
        out
    }
}

fn work(was: &HashMap<Id, (u64, u64)>, all: &[Process], seconds: f32, cores: f32) -> Vec<Work> {
    let mut sum: HashMap<String, (u64, u64)> = HashMap::new();
    for p in all.iter().filter(|p| p.pid != 0) {
        // A process that was not there before has done all of its work since.
        let (cpu, moved) = was.get(&(p.pid, p.born)).copied().unwrap_or_default();
        let s = sum.entry(low(p)).or_default();
        *s = (s.0 + p.cpu.saturating_sub(cpu), s.1 + p.moved.saturating_sub(moved));
    }
    let mut out: Vec<Work> = sum.into_iter().map(|(exe, (cpu, moved))| Work { exe, cpu: (cpu as f32 / 1e7 / seconds / cores).min(1.0), data: moved as f32 / seconds }).collect();
    out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(name: &str, pid: u32, cpu: u64, own: u64) -> Process {
        Process { name: name.into(), own, pid, born: 1, cpu, session: 1, moved: 0 }
    }
    #[test]
    fn work_of_one_program_is_added_up() {
        let was = HashMap::from([((1, 1), (0, 0)), ((2, 1), (10_000_000, 0))]);
        let w = work(&was, &[p("A.exe", 1, 20_000_000, 0), p("a.exe", 2, 30_000_000, 0), p("b.exe", 3, 5_000_000, 0)], 2.0, 4.0);
        assert_eq!((w[0].exe.as_str(), w[0].cpu), ("a.exe", 0.5));
        assert_eq!((w[1].exe.as_str(), w[1].cpu), ("b.exe", 0.0625));
    }
    #[test]
    fn only_steady_growth_counts() {
        let line = |f: fn(u64) -> u64| (0..30).map(|i| f(i) << 20).collect::<VecDeque<u64>>();
        assert_eq!(grown(&line(|i| 1000 + 50 * i)), Some(1450 << 20));
        assert_eq!(grown(&line(|i| if i < 5 { 500 } else { 3000 })), None);
        assert_eq!(grown(&line(|i| 1000 + 5 * i)), None);
        assert_eq!(grown(&line(|i| 3000 - 50 * i)), None);
        assert_eq!(grown(&line(|i| 1000 + 50 * i).into_iter().take(19).collect()), None);
    }
    #[test]
    fn says_what_is_wrong_and_nothing_else() {
        let mut y = Why::default();
        assert!(y.say(None, 0.5, None, 0.5).is_empty());
        let busy = [Work { exe: "firefox.exe".into(), cpu: 0.41, data: 0.0 }];
        assert_eq!(y.say(Some(&busy), 0.93, Some(("Firefox", 6 << 30)), 0.99), ["The memory is 93 % full. Firefox has the most, 6.0 GB.", "Firefox keeps the processor busy: 41 % of it."]);
        for i in 0..30 {
            y.sizes_of(&[p("leak.exe", 1, 0, (500 + 100 * i) << 20)]);
        }
        assert_eq!(y.say(None, 0.5, None, 0.5), ["Leak keeps growing: 2.8 GB more in 30 minutes. Starting it again helps."]);
        y.sizes_of(&[]);
        assert!(y.say(None, 0.5, None, 0.5).is_empty());
    }
}
