//! The network, looked after: how much each program moved, who is new, where it goes, what is blocked.
//!
//! How much and when is what Windows wrote down itself (30 days, per program, no administrator needed), so nothing has
//! to be recorded here. Kept in `network.json` is only what was seen before, to know what is new. Nothing is sent
//! anywhere; only a scan, which somebody has to click, asks the addresses of the own network.
//! Blocking is a rule in the firewall of Windows, which asks for an administrator each time.
use crate::app::{post, Msg};
use crate::{ai, geo, traffic};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::DateTime;
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::*;

const DAY: i64 = 86_400;
const RULE: &str = "Glide: ";
const ALL: &str = "everything";
/// The remote desktop of Windows listens here.
const REMOTE: u16 = 3389;
/// What the graph can show; the first is live.
pub const RANGES: [&str; 4] = ["5 minutes", "Day", "Week", "30 days"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// The same for all its versions.
    pub key: String,
    pub name: String,
    pub files: Vec<String>,
    pub down: u64,
    pub up: u64,
    /// Connections at the moment.
    pub open: usize,
    pub blocked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// For `geo::country`; 0 is not known.
    pub country: u8,
    pub count: usize,
    pub programs: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub ip: String,
    pub mac: String,
    pub last: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub at: i64,
    pub text: String,
    /// Better have a look.
    pub bad: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub range: usize,
    /// One column of the graph.
    pub picked: Option<usize>,
    pub from: i64,
    pub step: i64,
    pub bars: Vec<(u64, u64)>,
    pub programs: Vec<Program>,
    pub places: Vec<Place>,
    pub network: String,
    /// `None`: a cable.
    pub protected: Option<bool>,
    pub devices: Vec<Device>,
    pub scanning: bool,
    pub scanned: bool,
    /// The newest first.
    pub events: Vec<Event>,
    /// Nothing gets out or in.
    pub closed: bool,
}

pub enum Cmd {
    /// Somebody looks.
    Open(bool),
    Range(usize),
    Pick(usize),
    Scan,
    Scanned(String, Vec<(String, String, String)>),
    Block(Vec<String>, bool),
    BlockAll(bool),
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Known {
    /// Until when the records of Windows were looked through.
    until: i64,
    programs: BTreeMap<String, i64>,
    networks: BTreeMap<String, Network>,
    events: Vec<Event>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Network {
    routers: BTreeSet<String>,
    protected: bool,
    /// Somebody wanted to know who is here, so new ones are told.
    scanned: bool,
    devices: BTreeMap<String, Seen>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Seen {
    name: String,
    ip: String,
    first: i64,
    last: i64,
}

// ───── names ─────

/// Folders carry version numbers; a program must not be new after each update. But the folder counts: a "chrome.exe"
/// somewhere else is another program.
fn key(file: &str) -> String {
    let low = file.to_lowercase();
    // An app of the store has two names: "microsoft.lockapp_cw5n1h2txyewy", and a file in a folder called so, where
    // its version can stand between.
    if let Some(folder) = ["\\windowsapps\\", "\\systemapps\\"].iter().find_map(|f| low.split_once(f)?.1.split('\\').next()) {
        if let (Some((n, _)), Some((_, maker))) = (folder.split_once('_'), folder.rsplit_once('_')) {
            return format!("{n}_{maker}");
        }
    }
    let part = |p: &str| {
        let b = p.as_bytes();
        let dot = (1..b.len().saturating_sub(1)).find(|&i| b[i] == b'.' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit());
        match dot {
            Some(d) => p[..d].trim_end_matches(|c: char| c.is_ascii_digit()).to_string() + "*",
            None => p.to_string(),
        }
    };
    low.split('\\').map(part).collect::<Vec<_>>().join("\\")
}

fn name(id: &str) -> String {
    if id.is_empty() {
        return "Windows, Linux and others".into();
    }
    if id.contains(":\\") || id.to_lowercase().ends_with(".exe") {
        return crate::memory::words(id.rsplit('\\').next().unwrap_or(id));
    }
    // "Microsoft.OutlookForWindows_8wekyb3d8bbwe"
    let s = id.split('_').next().unwrap_or(id);
    s.rsplit(['.', '\\']).next().unwrap_or(s).into()
}

/// `\device\harddiskvolume3\` is a letter for everybody else.
fn drives() -> Vec<(String, String)> {
    ('A'..='Z')
        .filter_map(|c| {
            let mut b = [0u16; 512];
            let n = unsafe { QueryDosDeviceW(&HSTRING::from(format!("{c}:")), Some(&mut b)) };
            let s = String::from_utf16_lossy(&b[..n as usize]);
            let s = s.split('\0').next().unwrap_or("").to_lowercase();
            (!s.is_empty()).then(|| (s + "\\", format!("{c}:\\")))
        })
        .collect()
}

fn dos(id: &str, drives: &[(String, String)]) -> String {
    let low = id.to_lowercase();
    drives.iter().find(|d| low.starts_with(&d.0)).and_then(|d| Some(d.1.clone() + id.get(d.0.len()..)?)).unwrap_or_else(|| id.into())
}

fn file_of(pid: u32) -> Option<String> {
    unsafe {
        let h = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let (mut b, mut n) = ([0u16; 1024], 1024);
        QueryFullProcessImageNameW(*h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}

// ───── what Windows wrote down ─────

fn date(unix: i64) -> DateTime {
    DateTime { UniversalTime: (unix + 11_644_473_600) * 10_000_000 }
}

fn profiles() -> Vec<ConnectionProfile> {
    NetworkInformation::GetConnectionProfiles().map(|v| v.into_iter().take(20).collect()).unwrap_or_default()
}

/// Bytes down and up for each program.
fn used(from: i64, to: i64, drives: &[(String, String)]) -> Vec<(String, u64, u64)> {
    let mut all: HashMap<String, (u64, u64)> = HashMap::new();
    for p in profiles() {
        let Ok(v) = p.GetAttributedNetworkUsageAsync(date(from), date(to), NetworkUsageStates::default()).and_then(|o| o.join()) else { continue };
        for u in v {
            let id = u.AttributionId().map(|s| dos(&s.to_string(), drives)).unwrap_or_default();
            let e = all.entry(id).or_default();
            e.0 += u.BytesReceived().unwrap_or(0);
            e.1 += u.BytesSent().unwrap_or(0);
        }
    }
    all.into_iter().map(|(id, (d, u))| (id, d, u)).collect()
}

fn columns(range: usize, now: i64, midnight: i64) -> (i64, i64, usize) {
    let hour = now - (now - midnight).rem_euclid(3600);
    match range {
        1 => (hour - 23 * 3600, 3600, 24),
        2 => (hour - 167 * 3600, 3600, 168),
        3 => (midnight - 29 * DAY, DAY, 30),
        _ => (midnight, DAY, 0),
    }
}

fn graph(from: i64, step: i64, n: usize, now: i64) -> Vec<(u64, u64)> {
    let mut out = vec![(0, 0); n];
    if n == 0 {
        return out;
    }
    let size = if step == DAY { DataUsageGranularity::PerDay } else { DataUsageGranularity::PerHour };
    for p in profiles() {
        let Ok(v) = p.GetNetworkUsageAsync(date(from), date(now), size, NetworkUsageStates::default()).and_then(|o| o.join()) else { continue };
        for (o, u) in out.iter_mut().zip(v) {
            o.0 += u.BytesReceived().unwrap_or(0);
            o.1 += u.BytesSent().unwrap_or(0);
        }
    }
    out
}

// ───── the firewall ─────

/// "v2.33|Action=Block|Active=TRUE|Dir=Out|App=C:\x.exe|Name=Glide: C:\x.exe|": the file, if it is one of ours.
fn rule(s: &str) -> Option<String> {
    let get = |k: &str| s.split('|').find_map(|p| p.strip_prefix(k)?.strip_prefix('='));
    (get("Action") == Some("Block") && get("Active") == Some("TRUE")).then(|| get("Name")?.strip_prefix(RULE).map(str::to_string)).flatten()
}

/// What is blocked now, asked of Windows: rules can also be taken away there.
fn rules() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    unsafe {
        let mut k = HKEY::default();
        let path = w!("SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules");
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, path, None, KEY_READ, &mut k).is_err() {
            return out;
        }
        let (mut name, mut data) = (vec![0u16; 512], vec![0u16; 16 * 1024]);
        for i in 0.. {
            let (mut n, mut size) = (name.len() as u32, data.len() as u32 * 2);
            match RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr() as _), Some(&mut size)) {
                ERROR_SUCCESS => out.extend(rule(String::from_utf16_lossy(&data[..size as usize / 2]).trim_end_matches('\0'))),
                ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// The line for the command prompt, or `None` if a name could mean something else there.
fn command(netsh: &str, files: &[String], on: bool) -> Option<String> {
    let mut all = vec![];
    for f in files {
        let good = f == ALL || (f.as_bytes().get(1..3) == Some(b":\\") && f.to_lowercase().ends_with(".exe"));
        if !good || f.contains(['"', '%', '|', '\r', '\n']) {
            return None;
        }
        // Away first, so there are never two.
        all.push(format!("\"{netsh}\" advfirewall firewall delete rule name=\"{RULE}{f}\""));
        if on {
            let program = if f == ALL { String::new() } else { format!(" program=\"{f}\"") };
            all.extend(["out", "in"].map(|d| format!("\"{netsh}\" advfirewall firewall add rule name=\"{RULE}{f}\" dir={d} action=block enable=yes profile=any{program}")));
        }
    }
    let line = format!("/d /s /c \"{}\"", all.join(" & "));
    (!all.is_empty() && line.len() < 8000).then_some(line)
}

/// Windows asks whether it may.
fn change(files: &[String], on: bool) -> bool {
    let mut b = [0u16; 300];
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    let system = String::from_utf16_lossy(&b[..n]);
    command(&format!("{system}\\netsh.exe"), files, on).is_some_and(|c| crate::apps::quietly(&format!("{system}\\cmd.exe"), &c))
}

/// For taking Glide away: its rules must not stay behind.
pub fn unblock_all() {
    let all: Vec<String> = rules().into_iter().collect();
    for some in all.chunks(12) {
        change(some, false);
    }
}

// ───── the own network ─────

struct Here {
    name: String,
    protected: Option<bool>,
    router: [u8; 4],
    interface: u32,
}

fn here() -> Option<Here> {
    let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let mut r = MIB_IPFORWARDROW::default();
    if unsafe { GetBestRoute(u32::from_ne_bytes([1, 1, 1, 1]), None, &mut r) } != 0 {
        return None;
    }
    let auth = p.NetworkSecuritySettings().and_then(|s| s.NetworkAuthenticationType()).ok()?;
    let wifi = p.IsWlanConnectionProfile().unwrap_or(false);
    let open = [NetworkAuthenticationType::Open80211, NetworkAuthenticationType::None].contains(&auth);
    Some(Here { name: p.ProfileName().ok()?.to_string(), protected: wifi.then_some(!open), router: r.dwForwardNextHop.to_ne_bytes(), interface: r.dwForwardIfIndex })
}

fn mac(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

/// Who this laptop has talked to on its network: address, hardware address.
fn neighbours(interface: u32) -> Vec<([u8; 4], String)> {
    let mut size = 0;
    unsafe {
        GetIpNetTable(None, &mut size, false);
        let mut buf = vec![0u32; size as usize / 4 + 256];
        size = buf.len() as u32 * 4;
        if GetIpNetTable(Some(buf.as_mut_ptr() as _), &mut size, false) != 0 {
            return vec![];
        }
        let rows = traffic::rows::<MIB_IPNETROW_LH>(&buf);
        // 3: learned. The rest is invalid, or an address for many.
        let good = |r: &MIB_IPNETROW_LH| r.dwIndex == interface && r.Anonymous.dwType == 3 && r.dwPhysAddrLen == 6 && r.bPhysAddr[0] & 1 == 0 && r.bPhysAddr[..6] != [0; 6];
        rows.iter().filter(|r| good(r)).map(|r| (r.dwAddr.to_ne_bytes(), mac(&r.bPhysAddr[..6]))).collect()
    }
}

/// Our own address towards the router. Nothing is sent for it.
fn own(router: [u8; 4]) -> Option<[u8; 4]> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect((std::net::Ipv4Addr::from(router), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v) => Some(v.octets()),
        _ => None,
    }
}

fn host(ip: [u8; 4]) -> String {
    use windows::Win32::Networking::WinSock::*;
    let a = SOCKADDR_IN { sin_family: AF_INET, sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(ip) } }, ..Default::default() };
    let mut b = [0u16; 256];
    let r = unsafe { GetNameInfoW(&a as *const _ as _, socklen_t(size_of::<SOCKADDR_IN>() as i32), Some(&mut b), None, NI_NAMEREQD as i32) };
    let s = if r == 0 { String::from_utf16_lossy(&b) } else { String::new() };
    s.split(['\0', '.']).next().unwrap_or("").into()
}

/// Ask all 254 addresses around ours who is there: address, hardware address, name.
fn scan(router: [u8; 4]) -> Vec<(String, String, String)> {
    let Some(me) = own(router).filter(|a| geo::private(&std::net::Ipv4Addr::from(*a).to_ipv6_mapped().octets())) else { return vec![] };
    let next = std::sync::atomic::AtomicU32::new(1);
    let found = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..64 {
            let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn_scoped(s, || loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i > 254 {
                    return;
                }
                let ip = [me[0], me[1], me[2], i as u8];
                let (mut b, mut n) = ([0u8; 8], 8);
                if ip != me && unsafe { SendARP(u32::from_ne_bytes(ip), 0, b.as_mut_ptr() as _, &mut n) } == 0 && n == 6 {
                    let one = (std::net::Ipv4Addr::from(ip).to_string(), mac(&b[..6]), host(ip));
                    found.lock().unwrap().push(one);
                }
            });
        }
    });
    found.into_inner().unwrap()
}

/// Phones make one up for each network.
fn made_up(mac: &str) -> bool {
    u8::from_str_radix(&mac[..2.min(mac.len())], 16).is_ok_and(|b| b & 2 == 2)
}

// ───── what is new ─────

impl Known {
    fn path() -> std::path::PathBuf {
        crate::config::dir().join("network.json")
    }
    fn load() -> Known {
        std::fs::read_to_string(Self::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    fn save(&self) {
        if let Ok(s) = serde_json::to_string(self) {
            let _ = crate::config::write(&Self::path(), &s);
        }
    }
    fn tell(&mut self, now: i64, text: String, bad: bool) {
        self.events.insert(0, Event { at: now, text: text.clone(), bad });
        self.events.truncate(200);
        post(Msg::Alert(text, bad));
    }
    /// At the very first look everything is new, which is no news.
    fn programs(&mut self, now: i64, ids: impl Iterator<Item = String>) -> bool {
        let first = self.programs.is_empty();
        let mut new = vec![];
        for id in ids.filter(|i| !i.is_empty() && !i.starts_with("System\\")) {
            let k = key(&id);
            if !self.programs.contains_key(&k) {
                self.programs.insert(k, now);
                new.push(name(&id));
            }
        }
        if new.is_empty() {
            return false;
        }
        if !first {
            new.sort();
            new.dedup();
            let text = match new.len() {
                1 => format!("{} is online for the first time", new[0]),
                2..=4 => format!("Online for the first time: {}", new.join(", ")),
                n => format!("Online for the first time: {} and {} more", new[..3].join(", "), n - 3),
            };
            self.tell(now, text, false);
        }
        true
    }
    /// The same name with another router can be somebody else's network that only calls itself so.
    fn router(&mut self, now: i64, net: &str, router: &str, protected: Option<bool>) -> bool {
        let n = self.networks.entry(net.into()).or_default();
        let (known, new) = (!n.routers.is_empty(), n.routers.insert(router.into()));
        let opened = n.protected && protected == Some(false);
        let was = std::mem::replace(&mut n.protected, protected == Some(true));
        if opened {
            self.tell(now, format!("“{net}” used to have a password and now has none. It may be a false one"), true);
        } else if known && new {
            self.tell(now, format!("“{net}” has another router than before. If nobody changed it, be careful"), true);
        }
        new || was != (protected == Some(true))
    }
    fn devices(&mut self, now: i64, net: &str, all: &[(String, String, String)], scan: bool) -> bool {
        let n = self.networks.entry(net.into()).or_default();
        let (tell, mut new, mut changed) = (n.scanned, vec![], false);
        for (ip, mac, name) in all {
            let fresh = !n.devices.contains_key(mac);
            let d = n.devices.entry(mac.clone()).or_default();
            if fresh {
                d.first = now;
                new.push(if name.is_empty() { ip.clone() } else { format!("{name} ({ip})") });
            }
            changed |= fresh || d.ip != *ip;
            d.ip = ip.clone();
            if scan || fresh {
                d.last = now;
            }
            if !name.is_empty() {
                d.name = name.clone();
            }
        }
        n.scanned |= scan;
        // Phones change their address; what was gone for two months is forgotten.
        n.devices.retain(|_, d| now - d.last < 60 * DAY);
        if tell && !new.is_empty() {
            self.tell(now, format!("New on “{net}”: {}", new.join(", ")), false);
        }
        changed || scan
    }
}

// ───── together ─────

fn programs(used: Vec<(String, u64, u64)>, open: &HashMap<String, usize>, rules: &BTreeSet<String>) -> Vec<Program> {
    let low: BTreeSet<String> = rules.iter().map(|r| r.to_lowercase()).collect();
    let mut all: HashMap<String, Program> = HashMap::new();
    let rows = used.into_iter().map(|(f, d, u)| (f, d, u, 0)).chain(open.iter().map(|(f, n)| (f.clone(), 0, 0, *n))).chain(rules.iter().filter(|r| *r != ALL).map(|r| (r.clone(), 0, 0, 0)));
    for (file, down, up, open) in rows {
        // Of a service only the name of its file is told: it belongs to the program with such a file.
        let file = match file.contains('\\') || file.is_empty() {
            true => file,
            false => all.values().flat_map(|p| &p.files).find(|f| f.rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case(&file))).cloned().unwrap_or(file),
        };
        let p = all.entry(key(&file)).or_insert_with(|| Program { key: key(&file), name: name(&file), ..Default::default() });
        (p.down, p.up, p.open) = (p.down + down, p.up + up, p.open + open);
        if file.contains(":\\") && !p.files.iter().any(|f| f.eq_ignore_ascii_case(&file)) {
            p.blocked |= low.contains(&file.to_lowercase());
            p.files.push(file);
        }
    }
    let mut v: Vec<Program> = all.into_values().collect();
    // What is blocked stays in sight, or nobody could allow it again.
    v.sort_by(|a, b| b.blocked.cmp(&a.blocked).then((b.down + b.up).cmp(&(a.down + a.up))).then(b.open.cmp(&a.open)).then(a.key.cmp(&b.key)));
    v
}

fn places(all: &[(String, [u8; 16])]) -> Vec<Place> {
    let mut m: BTreeMap<u8, Place> = BTreeMap::new();
    for (file, a) in all.iter().filter(|c| !geo::private(&c.1)) {
        let c = geo::lookup(a);
        let p = m.entry(c).or_insert(Place { country: c, count: 0, programs: BTreeSet::new() });
        p.count += 1;
        p.programs.insert(name(file));
    }
    let mut v: Vec<Place> = m.into_values().collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.count));
    v
}

fn work(rx: std::sync::mpsc::Receiver<Cmd>, tx: Sender<Cmd>) {
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let drives = drives();
    let mut known = Known::load();
    let mut r = Report { range: 1, ..Default::default() };
    let (mut open, mut last_sent) = (false, Report::default());
    let mut amounts: Vec<(String, u64, u64)> = vec![];
    let (mut read, mut checked, mut looked): (Option<Instant>, Option<Instant>, Option<Instant>) = Default::default();
    let mut files: HashMap<u32, (String, Instant)> = HashMap::new();
    let mut guests: BTreeSet<[u8; 16]> = BTreeSet::new();
    let old = |t: Option<Instant>, s: u64| t.is_none_or(|t| t.elapsed().as_secs() >= s);
    loop {
        let now = ai::now();
        let mut save = false;
        // Who is connected.
        let raw = traffic::connections();
        let mut names: Option<HashMap<u32, String>> = None;
        files.retain(|p, f| f.1.elapsed().as_secs() < 60 && raw.iter().any(|c| c.pid == *p));
        let mut online: Vec<(String, [u8; 16])> = vec![];
        for c in &raw {
            let f = files.entry(c.pid).or_insert_with(|| {
                let file = file_of(c.pid).unwrap_or_else(|| {
                    let all = names.get_or_insert_with(|| crate::memory::raw().into_iter().map(|p| (p.pid, p.name)).collect());
                    all.get(&c.pid).cloned().unwrap_or_default()
                });
                (file, Instant::now())
            });
            online.push((f.0.clone(), c.place));
        }
        let remote: BTreeSet<[u8; 16]> = raw.iter().filter(|c| c.port == REMOTE).map(|c| c.place).collect();
        for a in remote.difference(&guests) {
            let ip = std::net::Ipv6Addr::from(*a).to_canonical();
            known.tell(now, format!("Somebody uses this laptop over remote desktop, from {ip}"), true);
            save = true;
        }
        guests = remote;
        let mut seen: Vec<String> = online.iter().map(|o| o.0.clone()).filter(|f| f.contains(":\\")).collect();
        // What Windows wrote down since the last time: also what was online only for a moment.
        if old(checked, 300) {
            checked = Some(Instant::now());
            let since = known.until.clamp(now - 30 * DAY, now - 600);
            let all: Vec<String> = used(since, now, &drives).into_iter().map(|u| u.0).collect();
            if !all.is_empty() {
                seen.extend(all);
                known.until = now;
                save = true;
            }
        }
        // The first look needs the records, or half of it would be news later.
        if known.until > 0 {
            save |= known.programs(now, seen.into_iter());
        }
        // The network we are on.
        if old(looked, if open { 10 } else { 60 }) {
            looked = Some(Instant::now());
            match here() {
                Some(h) => {
                    let near = neighbours(h.interface);
                    if let Some((_, m)) = near.iter().find(|n| n.0 == h.router) {
                        save |= known.router(now, &h.name, m, h.protected);
                    }
                    let near: Vec<_> = near.into_iter().map(|(ip, m)| (std::net::Ipv4Addr::from(ip).to_string(), m, String::new())).collect();
                    save |= known.devices(now, &h.name, &near, false);
                    (r.network, r.protected) = (h.name, h.protected);
                }
                None => (r.network, r.protected) = (String::new(), None),
            }
        }
        if save {
            known.save();
        }
        if open {
            let blocked = rules();
            if old(read, 30) {
                read = Some(Instant::now());
                let (from, step, n) = columns(r.range, now, ai::midnight(now));
                (r.from, r.step) = (from, step);
                r.bars = graph(from, step, n, now);
                let (a, b) = r.picked.map_or((from, now), |i| (from + step * i as i64, (from + step * (i as i64 + 1)).min(now)));
                amounts = used(a, b, &drives);
            }
            let mut count = HashMap::new();
            online.iter().for_each(|o| *count.entry(o.0.clone()).or_default() += 1);
            r.programs = programs(amounts.clone(), &count, &blocked);
            r.closed = blocked.contains(ALL);
            r.places = places(&online);
            r.events = known.events.clone();
            let n = known.networks.get(&r.network);
            r.scanned = n.is_some_and(|n| n.scanned);
            let words = |mac: &str, d: &Seen, router: bool| match (router, d.name.is_empty()) {
                (true, true) => "Router".to_string(),
                (true, false) => format!("{} (router)", d.name),
                (_, false) => d.name.clone(),
                _ if made_up(mac) => "Phone or tablet, perhaps".into(),
                _ => "Unnamed device".into(),
            };
            r.devices = n.map_or(vec![], |n| n.devices.iter().map(|(m, d)| Device { name: words(m, d, n.routers.contains(m)), ip: d.ip.clone(), mac: m.clone(), last: d.last }).collect());
            r.devices.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| a.ip.len().cmp(&b.ip.len())).then_with(|| a.ip.cmp(&b.ip)));
            if r != last_sent {
                last_sent = r.clone();
                post(Msg::Watch(Box::new(r.clone())));
            }
        }
        let mut next = rx.recv_timeout(Duration::from_secs(if open { 2 } else { 30 }));
        // All that waits, then one look.
        loop {
            match next {
                Ok(Cmd::Open(on)) => {
                    if on && !open {
                        read = None;
                    }
                    open = on;
                }
                Ok(Cmd::Range(i)) => (r.range, r.picked, read) = (i, None, None),
                Ok(Cmd::Pick(i)) => (r.picked, read) = (if r.picked == Some(i) { None } else { Some(i) }, None),
                Ok(Cmd::Scan) => {
                    if let (false, Some(h)) = (r.scanning, here()) {
                        r.scanning = true;
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            let all = scan(h.router);
                            let _ = tx.send(Cmd::Scanned(h.name, all));
                        });
                    }
                }
                Ok(Cmd::Scanned(net, all)) => {
                    r.scanning = false;
                    if !all.is_empty() && known.devices(ai::now(), &net, &all, true) {
                        known.save();
                    }
                }
                Ok(Cmd::Block(f, on)) => ask(f, on),
                Ok(Cmd::BlockAll(on)) => ask(vec![ALL.into()], on),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            next = rx.try_recv().map_err(|_| RecvTimeoutError::Timeout);
        }
    }
}

/// The question of Windows may stay open for long; the rest goes on.
fn ask(files: Vec<String>, on: bool) {
    std::thread::spawn(move || {
        if !change(&files, on) {
            post(Msg::Say("Nothing changed: Windows was not allowed to".into()));
        }
    });
}

pub fn start() -> Sender<Cmd> {
    let (tx, rx) = channel();
    let mine = tx.clone();
    std::thread::spawn(move || work(rx, mine));
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_update_is_no_new_program() {
        let a = r"C:\Users\x\.vscode\extensions\anthropic.claude-code-2.1.358-win32-x64\native\claude.exe";
        assert_eq!(key(a), key(&a.replace("2.1.358", "2.2.1")));
        assert_ne!(key(r"C:\Program Files\Google\chrome.exe"), key(r"C:\Temp\chrome.exe"));
        let store = key(r"C:\Program Files\WindowsApps\MSTeams_25.1.2.3_x64__8wekyb3d8bbwe\ms-teams.exe");
        assert_eq!((store, key(r"C:\Windows\SystemApps\Microsoft.LockApp_cw5n\LockApp.exe")), (key("MSTeams_8wekyb3d8bbwe"), key("Microsoft.LockApp_cw5n")));
        assert_ne!(key(r"C:\a\one.exe"), key(r"C:\a\two.exe"));
        assert_eq!((name(a), name("MSTeams_8wekyb3d8bbwe"), name("Microsoft.OutlookForWindows_8we")), ("Claude".into(), "MSTeams".into(), "OutlookForWindows".into()));
    }
    #[test]
    fn only_what_is_new_is_told() {
        let mut k = Known::default();
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter();
        assert!(k.programs(1, ids(&[r"C:\a.exe", r"C:\b.exe"])) && k.events.is_empty());
        assert!(!k.programs(2, ids(&[r"C:\A.EXE", ""])));
        assert!(k.programs(3, ids(&[r"C:\c.exe"])) && k.events[0].text == "C is online for the first time");
    }
    #[test]
    fn a_false_network_is_told() {
        let mut k = Known::default();
        assert!(k.router(1, "Home", "aa", Some(true)) && !k.router(2, "Home", "aa", Some(true)) && k.events.is_empty());
        k.router(3, "Home", "bb", Some(true));
        assert!(k.events.len() == 1 && k.events[0].bad);
        k.router(4, "Home", "cc", Some(false));
        assert!(k.events.len() == 2 && k.events[0].text.contains("password"));
        k.router(5, "Home", "cc", Some(false));
        assert_eq!(k.events.len(), 2);
    }
    #[test]
    fn devices_are_told_only_after_a_scan() {
        let d = |m: &str| vec![("10.0.0.2".to_string(), m.to_string(), String::new())];
        let mut k = Known::default();
        assert!(k.devices(1, "Home", &d("a"), false) && k.devices(2, "Home", &d("b"), true) && k.events.is_empty());
        assert!(k.devices(3, "Home", &d("c"), false) && k.events.len() == 1);
        assert!(!k.devices(4, "Home", &d("c"), false) && k.events.len() == 1);
    }
    #[test]
    fn rules_for_the_firewall() {
        let f = vec![r"C:\Program Files\A & B\x.exe".to_string()];
        let on = command(r"C:\W\netsh.exe", &f, true).unwrap();
        assert!(on.contains("dir=out") && on.contains("dir=in") && on.contains(r#"program="C:\Program Files\A & B\x.exe""#) && on.starts_with("/d /s /c \""));
        assert!(!command("n", &f, false).unwrap().contains("add rule"));
        for bad in [r"C:\%x%.exe", "C:\\a\" & calc.exe", "calc.exe", r"C:\a.txt", ""] {
            assert_eq!(command("n", &[bad.into()], true), None, "{bad}");
        }
        assert!(command("n", &[], true).is_none() && command("n", &[ALL.into()], true).is_some_and(|c| !c.contains("program=")));
        assert_eq!(rule(r"v2.33|Action=Block|Active=TRUE|Dir=Out|App=C:\x.exe|Name=Glide: C:\x.exe|"), Some(r"C:\x.exe".into()));
        assert_eq!(rule("v2.33|Action=Allow|Active=TRUE|Dir=Out|Name=Glide: x|"), None);
        assert_eq!(rule("v2.33|Action=Block|Active=TRUE|Dir=Out|Name=Other|"), None);
    }
    #[test]
    fn programs_come_together() {
        let used = vec![(r"C:\v1.2\a.exe".to_string(), 10, 1), (r"C:\v1.3\a.exe".to_string(), 5, 1), (r"C:\b.exe".to_string(), 100, 0)];
        let v = programs(used, &[(r"C:\v1.3\a.exe".to_string(), 3)].into(), &[r"C:\V1.2\A.exe".to_string(), ALL.into()].into());
        assert_eq!(v.len(), 2);
        let service = programs(vec![(r"C:\s\a_d.exe".to_string(), 1, 1)], &[("A_d.exe".to_string(), 2), ("x_y.exe".to_string(), 1)].into(), &BTreeSet::new());
        assert_eq!(service.iter().map(|p| (p.name.as_str(), p.open)).collect::<Vec<_>>(), [("A_d", 2), ("X_y", 1)]);
        assert_eq!((v[0].name.as_str(), v[0].down, v[0].open, v[0].blocked, v[0].files.len()), ("A", 15, 3, true, 2));
        assert!(!v[1].blocked);
    }
    #[test]
    #[ignore]
    fn who_is_here() {
        let (t, h) = (Instant::now(), here().unwrap());
        let all = scan(h.router);
        println!("{} devices, {} with a name, {:?}", all.len(), all.iter().filter(|d| !d.2.is_empty()).count(), t.elapsed());
    }
    /// This laptop: only sums.
    #[test]
    #[ignore]
    fn real_numbers() {
        let (now, d) = (ai::now(), drives());
        for i in 1..4 {
            let t = Instant::now();
            let (from, step, n) = columns(i, now, ai::midnight(now));
            let g = graph(from, step, n, now);
            println!("{}: {} columns, {} MB, {:?}", RANGES[i], g.len(), g.iter().map(|x| x.0 >> 20).sum::<u64>(), t.elapsed());
            println!("   programs {} MB", used(from, now, &d).iter().map(|x| x.1 >> 20).sum::<u64>());
        }
        let p = programs(used(now - DAY, now, &d), &HashMap::new(), &rules());
        p.iter().take(12).for_each(|p| println!("{} {} MB {} files", p.name, p.down >> 20, p.files.len()));
        let h = here().unwrap();
        println!("protected {:?}, neighbours {}, router known {}", h.protected, neighbours(h.interface).len(), neighbours(h.interface).iter().any(|n| n.0 == h.router));
    }
}
