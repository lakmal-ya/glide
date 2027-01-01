//! Programs that do nothing go to sleep, after the example of App Nap.
//!
//! A program keeps in memory what it used once, also when it has not touched it for days. Here
//! every process is watched by itself: if one has done nothing for some minutes, Windows is told
//! to take its memory back. Windows packs what was in it, or drops what is on the disk anyway.
//! Nothing is stopped or lost: whatever the program needs again comes back when it touches it.
use crate::memory::{raw, Process};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

windows::core::link!("kernel32.dll" "system" fn K32EmptyWorkingSet(process: HANDLE) -> windows::core::BOOL);

const ROUND: Duration = Duration::from_secs(30);
/// Seconds without work: of any program, and of the one in front, which somebody may be reading.
const QUIET: f32 = 300.0;
const QUIET_FRONT: f32 = 900.0;
/// Part of one processor core that still is "nothing"; clocks tick in everything.
const NOTHING: f32 = 0.005;
/// Smaller ones are not worth it.
const LEAST: u64 = 30 << 20;
/// What the screen is made of, and what must answer at once.
const NEVER: [&str; 12] = ["glide.exe", "dwm.exe", "explorer.exe", "csrss.exe", "winlogon.exe", "sihost.exe", "ctfmon.exe", "audiodg.exe", "shellexperiencehost.exe", "startmenuexperiencehost.exe", "textinputhost.exe", "taskmgr.exe"];

static ON: AtomicBool = AtomicBool::new(false);
static ASLEEP: AtomicU32 = AtomicU32::new(0);
static SMALLER: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Seen {
    cpu: u64,
    quiet: f32,
    /// Its size when it was put to sleep; 0: it is awake.
    before: u64,
}

impl Seen {
    /// A round of so many seconds has gone by. Is it time to sleep?
    fn round(&mut self, p: &Process, seconds: f32, front: bool) -> bool {
        let work = p.cpu.saturating_sub(self.cpu) as f32 / 1e7;
        self.cpu = p.cpu;
        if work > seconds * NOTHING {
            (self.quiet, self.before) = (0.0, 0);
            return false;
        }
        self.quiet += seconds;
        self.before == 0 && p.own > LEAST && self.quiet >= if front { QUIET_FRONT } else { QUIET }
    }
}

fn sleep(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid) else { return false };
        let ok = K32EmptyWorkingSet(h).as_bool();
        let _ = CloseHandle(h);
        ok
    }
}

fn front() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    pid
}

fn watch() {
    let mut all: HashMap<(u32, u64), Seen> = HashMap::new();
    let me = std::process::id();
    let mine = raw().iter().find(|p| p.pid == me).map_or(1, |p| p.session);
    let mut last = Instant::now();
    loop {
        std::thread::sleep(ROUND);
        let seconds = last.elapsed().as_secs_f32();
        last = Instant::now();
        // After the laptop slept, nobody knows what the time was used for.
        if !ON.load(Relaxed) || seconds > 3.0 * ROUND.as_secs_f32() {
            all.clear();
            ASLEEP.store(0, Relaxed);
            SMALLER.store(0, Relaxed);
            continue;
        }
        let now = raw();
        let f = front();
        let name = now.iter().find(|p| p.pid == f).map(|p| p.name.to_lowercase()).unwrap_or_default();
        let (mut next, mut asleep, mut smaller) = (HashMap::with_capacity(all.len()), 0, 0);
        for p in now.iter().filter(|p| p.session == mine) {
            let low = p.name.to_lowercase();
            if NEVER.contains(&low.as_str()) {
                continue;
            }
            let id = (p.pid, p.born);
            let mut s = match all.remove(&id) {
                Some(s) => s,
                None => {
                    next.insert(id, Seen { cpu: p.cpu, ..Default::default() });
                    continue;
                }
            };
            if s.round(p, seconds, low == name) {
                if sleep(p.pid) {
                    s.before = p.own;
                } else {
                    // Not ours to touch; do not ask all the time.
                    s.quiet = 0.0;
                }
            } else if s.before > 0 {
                asleep += 1;
                smaller += s.before.saturating_sub(p.own);
            }
            next.insert(id, s);
        }
        all = next;
        ASLEEP.store(asleep, Relaxed);
        SMALLER.store(smaller, Relaxed);
    }
}

pub fn set(on: bool) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    ON.store(on, Relaxed);
    if on {
        STARTED.call_once(|| drop(std::thread::Builder::new().stack_size(256 << 10).spawn(watch)));
    }
}

/// How many processes sleep, and how much smaller they are for it.
pub fn state() -> (u32, u64) {
    (ASLEEP.load(Relaxed), SMALLER.load(Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(cpu: u64, own: u64) -> Process {
        Process { name: "a.exe".into(), own, pid: 1, born: 1, cpu, session: 1, moved: 0 }
    }
    #[test]
    fn sleeps_once_after_five_quiet_minutes() {
        let mut s = Seen::default();
        let n = (1..=10).filter(|_| s.round(&p(0, 100 << 20), 30.0, false)).count();
        assert_eq!(n, 1);
        s.before = 100 << 20;
        assert!(!s.round(&p(0, 90 << 20), 30.0, false));
    }
    #[test]
    fn work_wakes_it() {
        let mut s = Seen { quiet: 290.0, before: 5, ..Default::default() };
        assert!(!s.round(&p(10_000_000, 100 << 20), 30.0, false));
        assert_eq!((s.quiet, s.before), (0.0, 0));
    }
    #[test]
    fn front_waits_longer_and_small_ones_never() {
        let mut s = Seen { quiet: 400.0, ..Default::default() };
        assert!(!s.round(&p(0, 100 << 20), 30.0, true));
        assert!(!s.round(&p(0, 1 << 20), 30.0, false));
        assert!(s.round(&p(0, 100 << 20), 30.0, false));
    }
    /// How the processes of this laptop would be judged; touches nothing.
    #[test]
    #[ignore]
    fn who_would_sleep() {
        let a = raw();
        std::thread::sleep(Duration::from_secs(20));
        let (mut n, mut sum) = (0, 0);
        for q in raw().iter().filter(|q| q.own > LEAST && q.session > 0 && !NEVER.contains(&q.name.to_lowercase().as_str())) {
            if let Some(o) = a.iter().find(|o| (o.pid, o.born) == (q.pid, q.born)) {
                let part = (q.cpu - o.cpu) as f32 / 1e7 / 20.0;
                let quiet = part <= NOTHING;
                (n, sum) = (n + quiet as u32, sum + if quiet { q.own >> 20 } else { 0 });
                println!("{} {:>5} MB {:.2}% {}", if quiet { "quiet" } else { "BUSY " }, q.own >> 20, part * 100.0, q.name);
            }
        }
        println!("{n} quiet, {sum} MB");
    }
}
