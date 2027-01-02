//! For the pictures in the README: everything shown is made up, nothing of the person at the computer.
//! Only with GLIDE_DEMO and a data folder of its own (GLIDE_HOME). See `tools/pictures.ps1`.
use crate::ai::{Ai, Limit, Sum};
use crate::app::{Msg, State};
use crate::apps::{Entry, Win};
use crate::media::Media;
use crate::watch::{Device, Event, Place, Program, Report};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("GLIDE_DEMO").is_some() && std::env::var_os("GLIDE_HOME").is_some());
const APPS: [&str; 14] = ["Files", "Terminal", "Microsoft Edge", "Settings", "Calculator", "Notepad", "Paint", "Photos", "Clock", "Camera", "Snipping Tool", "Microsoft Store", "Sticky Notes", "Weather"];
const PINS: usize = 9;

pub fn on() -> bool {
    *ON
}

/// What is true on this computer stays out.
pub fn stops(m: &Msg) -> bool {
    on() && matches!(m, Msg::Media(..) | Msg::Mute(..) | Msg::Net(_) | Msg::Ai(_) | Msg::Watch(_) | Msg::Alert(..) | Msg::Say(_) | Msg::Bin(_) | Msg::Weather(..) | Msg::Towns(..))
}

pub fn apps(all: Vec<Entry>) -> Vec<Entry> {
    APPS.iter().filter_map(|n| all.iter().find(|e| e.name == *n).cloned()).collect()
}
pub fn pins(all: &[Entry]) -> Vec<String> {
    all.iter().take(PINS).map(|e| e.id.clone()).collect()
}
pub fn windows(all: &[Entry]) -> Vec<Win> {
    all.iter().take(3).enumerate().map(|(i, e)| Win { hwnd: i as isize + 1, key: e.id.clone(), title: e.name.clone() }).collect()
}

/// Something like downloads, always the same.
pub fn point(i: usize) -> (f32, f32) {
    let wave = |a: f32, b: f32| ((i as f32 / a + b).sin() * 0.5 + 0.5).powi(3);
    let rough = ((i * 7919) % 97) as f32 / 97.0;
    (9e6 * wave(9.0, 0.4) * (0.55 + 0.45 * rough) + 4e5 * rough, 1.6e6 * wave(5.0, 2.0) * (0.4 + 0.6 * rough) + 1e5)
}

pub fn fill(s: &mut State) {
    let now = crate::ai::now();
    s.net = crate::net::Net { name: "Home".into(), wired: false, bars: 4, internet: true, wifi: Some(true), bluetooth: Some(true) };
    s.media = Some(Media { nr: 1, app: String::new(), title: "Morning Light".into(), artist: "The Examples".into(), playing: true, can: [true; 3], at: Duration::from_secs(83), length: Duration::from_secs(214), read: Instant::now(), cover: None });
    let sum = |fresh: u64, cached: u64, cost: f64| Sum { fresh, cached, cost };
    s.ai = Some(Box::new(Ai {
        graph: (0..24).map(|i| if (3..9).contains(&i) { 0.0 } else { point(i * 3).0 / 1e6 }).collect(),
        today: sum(1_200_000, 17_300_000, 9.4),
        week: sum(7_900_000, 96_000_000, 52.1),
        month: sum(24_000_000, 310_000_000, 171.8),
        models: vec![("claude-opus-5-6".into(), sum(5_100_000, 70_000_000, 41.3)), ("claude-haiku-5-5".into(), sum(2_800_000, 26_000_000, 10.8))],
        projects: vec![("website".into(), sum(4_000_000, 51_000_000, 28.0)), ("weather-app".into(), sum(2_600_000, 30_000_000, 16.2)), ("notes".into(), sum(1_300_000, 15_000_000, 7.9))],
        session: Some(Limit { percent: 34.0, resets: now + 9_400 }),
        weekly: Some(Limit { percent: 41.0, resets: now + 300_000 }),
        asked: now - 60,
    }));
    s.cfg.weather_town = "Springfield".into();
    s.cfg.weather_at = Some([0.0, 0.0]);
    s.weather = Some(Box::new(crate::weather::invented(now)));
    let program = |name: &str, down: u64, up: u64, open: usize, blocked: bool| Program { key: name.into(), name: name.into(), files: vec![format!("C:\\Demo\\{name}.exe")], down: down << 20, up: up << 20, open, blocked };
    let place = |ip: [u8; 4], count: usize, who: &[&str]| Place { country: crate::geo::lookup(&std::net::Ipv4Addr::from(ip).to_ipv6_mapped().octets()), count, programs: who.iter().map(|w| w.to_string()).collect() };
    let device = |name: &str, last: u8, ago: i64| Device { name: name.into(), ip: format!("192.0.2.{last}"), mac: format!("02:00:00:00:00:{last:02x}"), last: now - ago };
    let event = |ago: i64, text: &str, bad: bool| Event { at: now - ago, text: text.into(), bad };
    let hour = now - now.rem_euclid(3600);
    s.watch = Box::new(Report {
        range: 1,
        picked: None,
        from: hour - 23 * 3600,
        step: 3600,
        bars: (0..24).map(|i| if (4..9).contains(&i) { (4 << 20, 1 << 20) } else { let p = point(i * 5 + 2); (p.0 as u64 * 90, p.1 as u64 * 90) }).collect(),
        programs: vec![program("Old Updater", 3, 1, 0, true), program("Microsoft Edge", 2140, 160, 14, false), program("Music Player", 860, 12, 3, false), program("Video Calls", 610, 540, 0, false), program("Visual Studio Code", 205, 48, 5, false), program("Cloud Backup", 90, 410, 2, false), program("Mail", 64, 9, 1, false), program("Weather", 12, 1, 0, false), program("Notes", 5, 2, 1, false)],
        places: vec![place([8, 8, 8, 8], 12, &["Microsoft Edge", "Visual Studio Code"]), place([193, 0, 6, 139], 5, &["Cloud Backup", "Music Player"]), place([133, 11, 0, 1], 3, &["Microsoft Edge"]), place([200, 160, 2, 3], 2, &["Notes"]), place([196, 25, 1, 1], 1, &["Mail"])],
        network: "Home".into(),
        protected: Some(true),
        devices: vec![device("Router", 1, 20), device("Living room TV", 14, 45), device("Phone or tablet, perhaps", 23, 50), device("Printer", 31, 300), device("Old laptop", 40, 90_000)],
        scanning: false,
        scanned: true,
        events: vec![event(1_500, "New on “Home”: Printer (192.0.2.31)", false), event(20_000, "Music Player is online for the first time", false), event(95_000, "“Cafe” has another router than before. If nobody changed it, be careful", true)],
        closed: false,
    });
}

/// For trying things out with a pointer that is only pretended: it does not leave.
pub fn still() -> bool {
    std::env::var_os("GLIDE_HOME").is_some() && std::env::var_os("GLIDE_STILL").is_some()
}
