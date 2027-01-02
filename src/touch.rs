//! The gestures of a Mac trackpad.
//!
//! Swiping up, and four fingers left and right, stay with Windows, whose Task view and desktops
//! follow the fingers. The other gestures are recognised here, from the raw reports of
//! the touchpad. While Glide runs the settings of Windows are changed to match, so that nothing
//! happens twice. What they were is written to `touchpad.txt` first and put back afterwards, by
//! the same rules as the taskbar.
use crate::app::{post, Msg};
use crate::config;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Once;
use windows::core::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// Three or four fingers down: the windows of the program in front.
    Down,
    /// Thumb and three fingers together: all programs.
    Pinch,
    /// Thumb and three fingers apart: the desktop.
    Spread,
    /// Two fingers in from the right edge: the notification centre.
    Edge,
    /// Three fingers tap: search.
    Tap3,
    Tap4,
    /// Three fingers to the side: how far they are from where they began.
    Slide(f32),
    /// They are gone; how fast they were, per second.
    SlideEnd(f32),
    /// Two fingers turn; true: clockwise.
    Turn(bool),
    /// Two fingers tap twice.
    Twice,
}
pub const ALL: [Gesture; 8] = [Gesture::Down, Gesture::Pinch, Gesture::Spread, Gesture::Edge, Gesture::Tap3, Gesture::Tap4, Gesture::Twice, Gesture::Turn(true)];

// ───── what the fingers mean ─────

/// Lengths are parts of the width of the touchpad, about ten centimetres.
const SWIPE: f32 = 0.08;
const EDGE: f32 = 0.96;
/// Milliseconds.
const TAP: u32 = 220;

struct Finger {
    id: u32,
    at: (f32, f32),
    from: (f32, f32),
}

#[derive(Default)]
struct Hand {
    fingers: Vec<Finger>,
    began: u32,
    last: u32,
    most: usize,
    /// Only a tap can still come of it.
    moved: bool,
    /// One touch is one gesture, and fingers that leave one by one are none.
    done: bool,
    edge: bool,
    /// Sideways: where it began to count, the last place and time, the speed.
    slide: Option<(f32, f32, u32, f32)>,
}

impl Hand {
    /// All fingers that touch at time `t`.
    fn frame(&mut self, now: &[(u32, f32, f32)], t: u32) -> Option<Gesture> {
        let same = now.len() == self.fingers.len() && now.iter().all(|n| self.fingers.iter().any(|f| f.id == n.0));
        if let (Some((_, _, _, speed)), false) = (self.slide, same) {
            // Whoever holds still before letting go does not throw.
            let speed = if t.wrapping_sub(self.last) > 60 { 0.0 } else { speed };
            self.slide = None;
            (self.done, self.moved) = (true, true);
            self.last = t;
            self.fingers = now.iter().map(|n| Finger { id: n.0, at: (n.1, n.2), from: (n.1, n.2) }).collect();
            if now.is_empty() {
                *self = Hand::default();
            }
            return Some(Gesture::SlideEnd(speed));
        }
        if t.wrapping_sub(self.last) > 500 && !same {
            *self = Hand::default();
        }
        self.last = t;
        if now.is_empty() {
            let h = std::mem::take(self);
            let tap = !h.moved && !h.done && t.wrapping_sub(h.began) <= TAP;
            return match h.most {
                3 if tap => Some(Gesture::Tap3),
                4 if tap => Some(Gesture::Tap4),
                _ => None,
            };
        }
        if self.fingers.is_empty() {
            self.began = t;
        }
        let known = |id: u32| self.fingers.iter().any(|f| f.id == id);
        let new = now.iter().filter(|n| !known(n.0)).count();
        if new > 0 || now.len() < self.fingers.len() {
            // Another hand position: measure from here.
            self.edge |= now.iter().any(|n| !known(n.0) && n.1 >= EDGE);
            // Fewer fingers: they are leaving. A tap may end like that, a swipe must not begin.
            if new == 0 {
                self.moved |= self.fingers.iter().any(Finger::moved);
                self.most = self.most.max(self.fingers.len());
                self.fingers.clear();
                self.fingers.extend(now.iter().map(|n| Finger { id: n.0, at: (n.1, n.2), from: (n.1, n.2) }));
                self.edge = false;
                // `most` stays, so only a tap can still come of it.
                return None;
            }
            self.fingers = now.iter().map(|n| Finger { id: n.0, at: (n.1, n.2), from: (n.1, n.2) }).collect();
            self.most = self.most.max(now.len());
            return None;
        }
        for f in &mut self.fingers {
            if let Some(n) = now.iter().find(|n| n.0 == f.id) {
                f.at = (n.1, n.2);
            }
        }
        self.moved |= self.fingers.iter().any(Finger::moved);
        let n = self.fingers.len() as f32;
        let dx = self.fingers.iter().map(|f| f.at.0 - f.from.0).sum::<f32>() / n;
        if let Some((zero, last, then, speed)) = &mut self.slide {
            let dt = t.wrapping_sub(*then) as f32 / 1000.0;
            // Several reports can carry the same time.
            if dt > 0.0 {
                *speed += ((dx - *last) / dt - *speed) * (dt / 0.03).min(1.0);
                (*last, *then) = (dx, t);
            }
            return Some(Gesture::Slide(dx - *zero));
        }
        if !self.done && self.most == 3 && self.fingers.len() == 3 {
            let dy = self.fingers.iter().map(|f| f.at.1 - f.from.1).sum::<f32>() / n;
            if dx.abs() > 0.025 && dx.abs() > dy.abs() * 1.5 {
                self.done = true;
                self.slide = Some((dx, dx, t, 0.0));
                return Some(Gesture::Slide(0.0));
            }
        }
        if self.done || self.fingers.len() < self.most {
            return None;
        }
        let g = self.meaning();
        self.done = g.is_some();
        g
    }

    /// How far two fingers have turned around each other; 0 if they pinch.
    fn turned(&self) -> f32 {
        let [a, b] = self.fingers.as_slice() else { return 0.0 };
        let way = |p: (f32, f32), q: (f32, f32)| (q.0 - p.0, q.1 - p.1);
        let (was, is) = (way(a.from, b.from), way(a.at, b.at));
        let (l, m) = (was.0.hypot(was.1), is.0.hypot(is.1));
        if l < 0.1 || !(0.7..1.45).contains(&(m / l)) {
            return 0.0;
        }
        (was.0 * is.1 - was.1 * is.0).atan2(was.0 * is.0 + was.1 * is.1)
    }

    fn meaning(&self) -> Option<Gesture> {
        let n = self.fingers.len() as f32;
        let mid = |p: fn(&Finger) -> (f32, f32)| {
            let (x, y) = self.fingers.iter().map(p).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            (x / n, y / n)
        };
        let (from, at) = (mid(|f| f.from), mid(|f| f.at));
        let (dx, dy) = (at.0 - from.0, at.1 - from.1);
        match self.fingers.len() {
            2 if self.turned().abs() > 0.55 && dx.hypot(dy) < 0.12 => Some(Gesture::Turn(self.turned() > 0.0)),
            2 => (self.edge && dx < -SWIPE && dy.abs() < -dx * 0.5 && self.fingers.iter().all(|f| f.from.0 > 0.6)).then_some(Gesture::Edge),
            3 | 4 if dy > SWIPE && dy > dx.abs() * 1.7 => Some(Gesture::Down),
            4 | 5 if dx.hypot(dy) < 0.07 => {
                let wide = |c: (f32, f32), p: fn(&Finger) -> (f32, f32)| self.fingers.iter().map(|f| (p(f).0 - c.0).hypot(p(f).1 - c.1)).sum::<f32>() / n;
                let (was, is) = (wide(from, |f| f.from), wide(at, |f| f.at));
                match is - was {
                    d if d < -0.03 && is < was * 0.72 => Some(Gesture::Pinch),
                    d if d > 0.03 && is > was * 1.35 => Some(Gesture::Spread),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

impl Finger {
    fn moved(&self) -> bool {
        (self.at.0 - self.from.0).hypot(self.at.1 - self.from.1) > 0.03
    }
}

// ───── two fingers, twice ─────

/// A tap with two fingers is a right click, and Windows makes it at once. To tell two of them from
/// one, the first is held back for a moment. In doubt it goes through: one pressed down, one from a
/// mouse, one over a program Glide may not listen to.
#[derive(Default)]
struct Twice {
    /// The touch there is, or the last one: most fingers, from when to when, whether it can be a tap.
    most: usize,
    began: u32,
    ended: Option<u32>,
    tap: bool,
    /// Since when a click waits.
    held: Option<u32>,
    /// The button is down, and nobody was told.
    down: bool,
}
const WAIT: u32 = 250;
/// For one that is under way at the end of that.
const LONGER: u32 = 450;

#[derive(Debug, PartialEq)]
enum Click {
    Pass,
    Keep,
    Second,
}

impl Twice {
    fn touch(&mut self, fingers: usize, moved: bool, pressed: bool, t: u32) {
        match (fingers, self.ended) {
            (0, None) => self.ended = Some(t),
            (0, _) => {}
            (n, ended) => {
                if ended.is_some() || self.most == 0 {
                    (self.most, self.began, self.ended, self.tap) = (0, t, None, true);
                }
                self.most = self.most.max(n);
                self.tap &= !moved && !pressed;
            }
        }
    }
    /// It may still become a tap of two.
    fn likely(&self, t: u32) -> bool {
        self.tap && self.most == 2 && t.wrapping_sub(self.began) <= TAP + 100 && self.ended.is_none_or(|e| t.wrapping_sub(e) <= 150)
    }
    fn press(&mut self, t: u32) -> Click {
        if !self.likely(t) {
            return Click::Pass;
        }
        self.down = true;
        match self.held.take() {
            Some(h) if t.wrapping_sub(h) <= LONGER => Click::Second,
            _ => {
                self.held = Some(t);
                Click::Keep
            }
        }
    }
    /// True: it belongs to one that was kept.
    fn release(&mut self) -> bool {
        std::mem::take(&mut self.down)
    }
    /// True: there was only one, so it counts now.
    fn over(&mut self, t: u32) -> bool {
        let Some(h) = self.held else { return false };
        let age = t.wrapping_sub(h);
        let coming = self.began.wrapping_sub(h) < LONGER && self.began != h && self.likely(t);
        if age < WAIT || (coming && age < LONGER) {
            return false;
        }
        self.held = None;
        true
    }
    /// Nothing waits, and no tap is under way.
    fn idle(&self, t: u32) -> bool {
        self.held.is_none() && !self.down && !self.likely(t)
    }
}

thread_local!(static TWICE: std::cell::RefCell<Twice> = Default::default());
static SMART: AtomicBool = AtomicBool::new(false);

/// Whether two taps are waited for.
pub fn smart(on: bool) {
    SMART.store(on, Ordering::SeqCst);
}

/// Only there while two fingers may be tapping, so the mouse is never slowed down.
unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && matches!(w.0 as u32, WM_RBUTTONDOWN | WM_RBUTTONUP) {
        let m = &*(l.0 as *const MSLLHOOKSTRUCT);
        if m.dwExtraInfo != crate::keys::OURS {
            let keep = TWICE.with_borrow_mut(|s| match w.0 as u32 {
                WM_RBUTTONDOWN => match s.press(m.time) {
                    Click::Pass => false,
                    Click::Keep => true,
                    Click::Second => {
                        post(Msg::Touch(Gesture::Twice));
                        true
                    }
                },
                _ => s.release(),
            });
            if keep {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

fn right_click() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let one = |f| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, dwExtraInfo: crate::keys::OURS, ..Default::default() } } };
    unsafe { SendInput(&[one(MOUSEEVENTF_RIGHTDOWN), one(MOUSEEVENTF_RIGHTUP)], size_of::<INPUT>() as i32) };
}

// ───── what the touchpad says ─────

const DIGITIZER: u16 = 0x0D;
const GENERIC: u16 = 0x01;

struct Pad {
    /// In eights of bytes, because the parser wants them aligned.
    parsed: Vec<u64>,
    /// One group of values per finger.
    groups: Vec<u16>,
    width: f32,
    left: f32,
    top: f32,
    /// One frame can come in several reports; the first one says how many fingers there are.
    want: usize,
    got: usize,
    touching: Vec<(u32, f32, f32)>,
    /// It is pressed down, not only touched.
    pressed: bool,
}

impl Pad {
    fn new(device: HANDLE) -> Option<Pad> {
        unsafe {
            let mut n = 0u32;
            GetRawInputDeviceInfoW(Some(device), RIDI_PREPARSEDDATA, None, &mut n);
            let mut parsed = vec![0u64; (n as usize).div_ceil(8)];
            if n == 0 || GetRawInputDeviceInfoW(Some(device), RIDI_PREPARSEDDATA, Some(parsed.as_mut_ptr() as _), &mut n) as i32 <= 0 {
                return None;
            }
            let data = PHIDP_PREPARSED_DATA(parsed.as_ptr() as isize);
            let mut caps = HIDP_CAPS::default();
            if HidP_GetCaps(data, &mut caps) != HIDP_STATUS_SUCCESS {
                return None;
            }
            let mut count = caps.NumberInputValueCaps;
            let mut values = vec![HIDP_VALUE_CAPS::default(); count as usize];
            if HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut count, data) != HIDP_STATUS_SUCCESS {
                return None;
            }
            values.truncate(count as usize);
            let usage = |v: &HIDP_VALUE_CAPS| if v.IsRange { v.Anonymous.Range.UsageMin } else { v.Anonymous.NotRange.Usage };
            let of = |u: u16| values.iter().filter(move |v| v.UsagePage == GENERIC && v.LinkCollection != 0 && usage(v) == u);
            let (x, y) = (of(0x30).next()?, of(0x31).next()?);
            let groups: Vec<u16> = of(0x30).map(|v| v.LinkCollection).collect();
            let width = (x.LogicalMax - x.LogicalMin) as f32;
            (width > 0.0).then_some(Pad { groups, width, left: x.LogicalMin as f32, top: y.LogicalMin as f32, parsed, want: 0, got: 0, touching: vec![], pressed: false })
        }
    }

    /// The fingers of a complete frame.
    fn report(&mut self, report: &mut [u8]) -> Option<Vec<(u32, f32, f32)>> {
        let data = PHIDP_PREPARSED_DATA(self.parsed.as_ptr() as isize);
        let value = |page: u16, group: u16, usage: u16, report: &[u8]| unsafe {
            let mut v = 0u32;
            (HidP_GetUsageValue(HidP_Input, page, Some(group), usage, &mut v, data, report) == HIDP_STATUS_SUCCESS).then_some(v)
        };
        let count = value(DIGITIZER, 0, 0x54, report)? as usize;
        let (mut buttons, mut n) = ([0u16; 8], 8);
        if unsafe { HidP_GetUsages(HidP_Input, 0x09, None, buttons.as_mut_ptr(), &mut n, data, report) } == HIDP_STATUS_SUCCESS {
            self.pressed = n > 0;
        }
        if count == 0 && self.got >= self.want {
            // Nobody waits for this one. It says something only if it says that all are gone.
            let mut on = [0u16; 8];
            let mut n = on.len() as u32;
            let read = unsafe { HidP_GetUsages(HidP_Input, DIGITIZER, self.groups.first().copied(), on.as_mut_ptr(), &mut n, data, report) } == HIDP_STATUS_SUCCESS;
            return (read && !on[..n as usize].contains(&0x42)).then(Vec::new);
        }
        if count > 0 {
            (self.want, self.got) = (count, 0);
            self.touching.clear();
        }
        for g in &self.groups {
            if self.got >= self.want {
                break;
            }
            self.got += 1;
            let mut on = [0u16; 8];
            let mut n = on.len() as u32;
            if unsafe { HidP_GetUsages(HidP_Input, DIGITIZER, Some(*g), on.as_mut_ptr(), &mut n, data, report) } != HIDP_STATUS_SUCCESS {
                continue;
            }
            // 0x42: it touches; 0x47: it is a finger and not the ball of the hand.
            let on = &on[..n as usize];
            if !on.contains(&0x42) || !on.contains(&0x47) {
                continue;
            }
            if let (Some(id), Some(x), Some(y)) = (value(DIGITIZER, *g, 0x51, report), value(GENERIC, *g, 0x30, report), value(GENERIC, *g, 0x31, report)) {
                self.touching.push((id, (x as f32 - self.left) / self.width, (y as f32 - self.top) / self.width));
            }
        }
        (self.got >= self.want).then(|| self.touching.clone())
    }
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static STARTED: Once = Once::new();

fn register() {
    let h = HWND(WINDOW.load(Ordering::SeqCst) as _);
    let on = ON.load(Ordering::SeqCst);
    if h.0.is_null() {
        return;
    }
    let (flags, target) = if on { (RIDEV_INPUTSINK, h) } else { (RIDEV_REMOVE, HWND::default()) };
    unsafe {
        let _ = RegisterRawInputDevices(&[RAWINPUTDEVICE { usUsagePage: DIGITIZER, usUsage: 0x05, dwFlags: flags, hwndTarget: target }], size_of::<RAWINPUTDEVICE>() as u32);
    }
}

/// Read the touchpad, on a thread that only wakes while it is touched. Off: it never wakes.
pub fn listen(on: bool) {
    ON.store(on, Ordering::SeqCst);
    if on {
        STARTED.call_once(|| drop(std::thread::spawn(listener)));
    }
    register();
}

fn listener() {
    unsafe {
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) else { return };
        WINDOW.store(h.0 as isize, Ordering::SeqCst);
        register();
        let mut pads: HashMap<isize, Option<Pad>> = HashMap::new();
        let mut hand = Hand::default();
        // In eights of bytes, because the header in it wants to be aligned.
        let mut buf: Vec<u64> = vec![0; 128];
        let mut m = MSG::default();
        // The hook for two taps, and its clock.
        let mut ear: Option<HHOOK> = None;
        const CLOCK: usize = 1;
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_INPUT {
                let (input, head) = (HRAWINPUT(m.lParam.0 as _), size_of::<RAWINPUTHEADER>() as u32);
                let mut n = 0u32;
                GetRawInputData(input, RID_INPUT, None, &mut n, head);
                buf.resize(buf.len().max((n as usize).div_ceil(8)), 0);
                if n as usize >= size_of::<RAWINPUTHEADER>() + 8 && GetRawInputData(input, RID_INPUT, Some(buf.as_mut_ptr() as _), &mut n, head) == n {
                    let header = &*(buf.as_ptr() as *const RAWINPUTHEADER);
                    if header.dwType == RIM_TYPEHID.0 {
                        let pad = pads.entry(header.hDevice.0 as isize).or_insert_with(|| Pad::new(header.hDevice));
                        // After the header: size of a report, number of reports, the reports.
                        let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, n as usize);
                        let (sizes, reports) = bytes[head as usize..].split_at_mut(8);
                        let size = u32::from_ne_bytes(sizes[..4].try_into().unwrap()) as usize;
                        if let (Some(pad), true) = (pad, size > 0) {
                            for r in reports.chunks_exact_mut(size) {
                                let Some(f) = pad.report(r) else { continue };
                                let g = hand.frame(&f, m.time);
                                let likely = TWICE.with_borrow_mut(|s| {
                                    s.touch(f.len(), hand.moved || hand.done, pad.pressed, m.time);
                                    s.likely(m.time)
                                });
                                if likely && ear.is_none() && SMART.load(Ordering::SeqCst) {
                                    ear = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0).ok();
                                    SetTimer(Some(h), CLOCK, 15, None);
                                }
                                if let Some(g) = g {
                                    post(Msg::Touch(g));
                                }
                            }
                        }
                    }
                }
            }
            if m.message == WM_TIMER && m.wParam.0 == CLOCK {
                let (only, idle) = TWICE.with_borrow_mut(|s| (s.over(m.time), s.idle(m.time)));
                if only {
                    right_click();
                }
                if idle {
                    let _ = KillTimer(Some(h), CLOCK);
                    if let Some(e) = ear.take() {
                        let _ = UnhookWindowsHookEx(e);
                    }
                }
            }
            // For WM_INPUT this also frees the data.
            DispatchMessageW(&m);
        }
    }
}

// ───── the settings of Windows ─────

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\PrecisionTouchPad");
/// As its own settings page writes them. A swipe: 0 nothing, 2 Task view, 4 other desktop; the
/// set: 65535 for one of one's own. A tap: 0 nothing.
const OURS: [(&str, u32); 14] = [
    ("ThreeFingerSlideEnabled", 65535),
    ("ThreeFingerUp", 2),
    ("ThreeFingerDown", 0),
    ("ThreeFingerLeft", 0),
    ("ThreeFingerRight", 0),
    ("ThreeFingerTapEnabled", 0),
    ("CustomThreeFingerTap", 0),
    ("FourFingerSlideEnabled", 65535),
    ("FourFingerUp", 2),
    ("FourFingerDown", 0),
    ("FourFingerLeft", 4),
    ("FourFingerRight", 4),
    ("FourFingerTapEnabled", 0),
    ("CustomFourFingerTap", 0),
];
type Values = [Option<u32>; 14];

fn read() -> Values {
    OURS.map(|(name, _)| crate::app::registry(KEY, &HSTRING::from(name)))
}

fn set(name: &str, v: Option<u32>) -> bool {
    let name = HSTRING::from(name);
    unsafe {
        match v {
            Some(v) => RegSetKeyValueW(HKEY_CURRENT_USER, KEY, &name, REG_DWORD.0, Some(&v as *const _ as _), 4).is_ok(),
            None => matches!(RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, &name), ERROR_SUCCESS | ERROR_FILE_NOT_FOUND),
        }
    }
}

fn file() -> std::path::PathBuf {
    config::dir().join("touchpad.txt")
}

fn text(pid: u32, v: &Values) -> String {
    let lines: String = OURS.iter().zip(v).map(|((n, _), v)| format!("{n}={}\n", v.map_or("-".into(), |v| v.to_string()))).collect();
    format!("{pid}\n{lines}")
}

/// The process that changed them, and what they were.
fn parse(text: &str) -> Option<(u32, Values)> {
    let mut lines = text.lines();
    let pid = lines.next()?.trim().parse().ok()?;
    let mut out = Values::default();
    for (o, (name, _)) in out.iter_mut().zip(OURS) {
        let v = lines.next()?.strip_prefix(name)?.strip_prefix('=')?;
        *o = if v == "-" { None } else { Some(v.parse().ok()?) };
    }
    Some((pid, out))
}

fn note() -> Option<(u32, Values)> {
    parse(&std::fs::read_to_string(file()).ok()?)
}

pub fn noted_by(pid: u32) -> bool {
    note().is_some_and(|n| n.0 == pid)
}

/// A value the user changed in the meantime stays as it is now.
fn put_back(was: &Values, now: &Values) -> Vec<(&'static str, Option<u32>)> {
    OURS.iter().zip(was).zip(now).filter(|(((_, ours), was), now)| **now == Some(*ours) && *was != *now).map(|(((name, _), was), _)| (*name, *was)).collect()
}

/// Explorer reads these settings once. This is how the settings page tells it to look again; it is
/// not documented (found by the WinRust project). Without it they count from the next sign-in.
#[interface("4214f6fa-eb36-4e2f-9ca2-23fdc1832df7")]
unsafe trait ISettingsCache: IUnknown {
    fn look_again(&self, id: u32) -> HRESULT;
    fn second(&self) -> HRESULT;
    fn value(&self, id: u32, out: *mut u32) -> HRESULT;
}
const SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
const CACHE: GUID = GUID::from_u128(0x53660488_8855_460b_a9ab_5cfc6b5012ca);

fn cache() -> Option<ISettingsCache> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance::<_, IServiceProvider>(&SHELL, None, CLSCTX_LOCAL_SERVER).and_then(|s| s.QueryService::<ISettingsCache>(&CACHE)).ok()
    }
}
/// Their numbers in it, in the order of `OURS`. Windows 11, versions 24H2 to 26H1.
const NUMBERS: [u32; 14] = [0x11, 0x16, 0x1A, 0x14, 0x18, 0x0F, 0x24, 0x12, 0x20, 0x22, 0x1C, 0x1E, 0x10, 0x26];

/// True if Explorer then knows the values that Glide wants.
fn tell() -> bool {
    let Some(c) = cache() else { return false };
    let mut v = 0;
    unsafe {
        for n in NUMBERS {
            let _ = c.look_again(n);
        }
        NUMBERS.iter().zip(OURS).all(|(n, (_, ours))| c.value(*n, &mut v).is_ok() && v == ours)
    }
}

/// Make room for the gestures of Glide. False if Windows only follows after the next sign-in.
pub fn take() -> bool {
    // A note left by a copy that died has the true values; ours would say what Glide wants.
    let was = note().map(|n| n.1).unwrap_or_else(read);
    if config::write(&file(), &text(std::process::id(), &was)).is_err() {
        return false;
    }
    OURS.iter().all(|(name, v)| set(name, Some(*v))) && tell()
}

/// `alive`: Explorer is there to be told. It is not when Windows shuts down.
pub fn restore(alive: bool) -> bool {
    let Some((_, was)) = note() else { return true };
    if !put_back(&was, &read()).into_iter().fold(true, |ok, (name, v)| set(name, v) && ok) {
        return false;
    }
    let _ = std::fs::remove_file(file());
    if alive {
        tell();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fingers on the way from one place to another, in ten frames eight milliseconds apart.
    fn go(h: &mut Hand, t: &mut u32, from: &[(f32, f32)], to: &[(f32, f32)]) -> Vec<Gesture> {
        let mut out = vec![];
        for i in 0..=10 {
            let k = i as f32 / 10.0;
            let now: Vec<_> = from.iter().zip(to).enumerate().map(|(id, (a, b))| (id as u32, a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)).collect();
            out.extend(h.frame(&now, *t));
            *t += 8;
        }
        out
    }
    fn one(from: &[(f32, f32)], to: &[(f32, f32)]) -> Vec<Gesture> {
        let (mut h, mut t) = (Hand::default(), 1000);
        let mut out = go(&mut h, &mut t, from, to);
        out.extend(h.frame(&[], t));
        out
    }
    fn moved(p: &[(f32, f32)], dx: f32, dy: f32) -> Vec<(f32, f32)> {
        p.iter().map(|p| (p.0 + dx, p.1 + dy)).collect()
    }
    const THREE: [(f32, f32); 3] = [(0.3, 0.2), (0.45, 0.17), (0.6, 0.2)];
    const FOUR: [(f32, f32); 4] = [(0.25, 0.2), (0.4, 0.17), (0.55, 0.17), (0.7, 0.2)];
    /// A thumb and three fingers, apart and together.
    const OPEN: [(f32, f32); 4] = [(0.25, 0.5), (0.4, 0.1), (0.55, 0.08), (0.7, 0.15)];
    const SHUT: [(f32, f32); 4] = [(0.42, 0.32), (0.46, 0.2), (0.51, 0.19), (0.56, 0.22)];

    #[test]
    fn swipes() {
        assert_eq!(one(&THREE, &moved(&THREE, 0.02, 0.2)), [Gesture::Down]);
        assert_eq!(one(&FOUR, &moved(&FOUR, 0.02, 0.2)), [Gesture::Down]);
        // These belong to Windows.
        for (dx, dy) in [(0.0f32, -0.15f32), (0.3, 0.05), (-0.3, 0.0), (0.15, 0.15)] {
            if dx.abs() <= dy.abs() {
                assert_eq!(one(&THREE, &moved(&THREE, dx, dy)), []);
            }
            assert_eq!(one(&FOUR, &moved(&FOUR, dx, dy)), []);
        }
        // Scrolling and pointing.
        assert_eq!(one(&THREE[..2], &moved(&THREE[..2], 0.0, 0.3)), []);
        assert_eq!(one(&THREE[..1], &moved(&THREE[..1], 0.0, 0.3)), []);
    }
    #[test]
    fn to_the_side() {
        let all = one(&THREE, &moved(&THREE, -0.3, 0.04));
        let (end, way) = all.split_last().unwrap();
        assert_eq!(way[0], Gesture::Slide(0.0));
        assert!(matches!(way.last(), Some(Gesture::Slide(d)) if (*d + 0.27).abs() < 0.01), "{way:?}");
        // 0.3 in 80 milliseconds.
        assert!(matches!(end, Gesture::SlideEnd(v) if (-4.5..-2.5).contains(v)), "{end:?}");
        assert!(way.iter().all(|g| matches!(g, Gesture::Slide(_))));
        // Held still at the end: no speed.
        let (mut h, mut t) = (Hand::default(), 0);
        go(&mut h, &mut t, &THREE, &moved(&THREE, 0.2, 0.0));
        for _ in 0..3 {
            go(&mut h, &mut t, &moved(&THREE, 0.2, 0.0), &moved(&THREE, 0.2, 0.0));
        }
        assert!(matches!(h.frame(&[], t), Some(Gesture::SlideEnd(v)) if v.abs() < 0.05));
        // Its end was lost: the next touch ends it, and is a new one.
        go(&mut h, &mut t, &THREE, &moved(&THREE, 0.2, 0.0));
        assert_eq!(h.frame(&[(9, 0.1, 0.1)], t + 5000), Some(Gesture::SlideEnd(0.0)));
        assert_eq!(h.frame(&[], t + 5008), None);
    }
    #[test]
    fn pinch_and_spread() {
        assert_eq!(one(&OPEN, &SHUT), [Gesture::Pinch]);
        assert_eq!(one(&SHUT, &OPEN), [Gesture::Spread]);
        // Two fingers zoom, that is for the program below.
        assert_eq!(one(&OPEN[..2], &SHUT[..2]), []);
    }
    #[test]
    fn two_fingers_turn() {
        let around = |deg: f32, wide: f32| -> Vec<(f32, f32)> { [0.0f32, 180.0].iter().map(|a| ((a + deg).to_radians(), a)).map(|(r, _)| (0.5 + wide * r.cos(), 0.3 + wide * r.sin())).collect() };
        // Down is the larger y, so this is clockwise. In steps, or the way would be straight.
        let turn = |to: f32, wide: f32| {
            let (mut h, mut t, mut out) = (Hand::default(), 0, vec![]);
            for i in 0..=20 {
                let k = i as f32 / 20.0;
                let now: Vec<_> = around(to * k, 0.12 + (wide - 0.12) * k).iter().enumerate().map(|(i, p)| (i as u32, p.0, p.1)).collect();
                out.extend(h.frame(&now, t));
                t += 8;
            }
            out
        };
        assert_eq!(turn(70.0, 0.12), [Gesture::Turn(true)]);
        assert_eq!(turn(-70.0, 0.12), [Gesture::Turn(false)]);
        assert_eq!(turn(15.0, 0.12), []);
        // That is zooming, with a hand that is not quite steady.
        assert_eq!(turn(25.0, 0.3), []);
    }
    #[test]
    fn one_tap_is_a_right_click_and_two_are_not() {
        let tap = |s: &mut Twice, t: u32| {
            s.touch(1, false, false, t);
            s.touch(2, false, false, t + 8);
            s.touch(0, false, false, t + 90);
            let c = s.press(t + 95);
            assert_eq!(s.release(), c != Click::Pass);
            c
        };
        let mut s = Twice::default();
        assert_eq!(tap(&mut s, 1000), Click::Keep);
        assert!(!s.over(1200));
        assert!(s.over(1350), "it waits no longer than that");
        assert!(!s.over(1400), "one click is one click");
        assert!(s.idle(1400));
        // Two.
        assert_eq!(tap(&mut s, 3000), Click::Keep);
        assert_eq!(tap(&mut s, 3200), Click::Second);
        assert!(!s.over(3600) && s.idle(3600));
        // The second begins just before the time is over.
        assert_eq!(tap(&mut s, 5000), Click::Keep);
        s.touch(2, false, false, 5330);
        assert!(!s.over(5350));
        s.touch(0, false, false, 5400);
        assert_eq!(s.press(5405), Click::Second);
        s.release();
        // Two that have nothing to do with each other.
        assert_eq!(tap(&mut s, 7000), Click::Keep);
        assert!(s.over(7400));
        assert_eq!(tap(&mut s, 7600), Click::Keep);
        assert!(s.over(8000));
    }
    /// In doubt the click of Windows goes through at once.
    #[test]
    fn every_other_right_click_is_left_alone() {
        let mut s = Twice::default();
        assert_eq!(s.press(50), Click::Pass); // a mouse
        assert!(!s.release());
        s.touch(2, false, true, 1000); // pressed down
        assert_eq!(s.press(1010), Click::Pass);
        s.touch(0, false, false, 1100);
        s.touch(2, false, false, 2000); // rested first
        assert_eq!(s.press(2600), Click::Pass);
        s.touch(0, false, false, 2700);
        s.touch(2, true, false, 3000); // scrolled
        s.touch(0, false, false, 3100);
        assert_eq!(s.press(3105), Click::Pass);
        s.touch(1, false, false, 4000); // the corner for the right button
        assert_eq!(s.press(4050), Click::Pass);
        s.touch(0, false, false, 4060);
        s.touch(2, false, false, 5000);
        s.touch(0, false, false, 5080);
        assert_eq!(s.press(5400), Click::Pass); // a mouse, soon after a tap
        // A tap, then scrolling: the click is not lost.
        s.touch(2, false, false, 6000);
        s.touch(0, false, false, 6080);
        assert_eq!(s.press(6085), Click::Keep);
        s.release();
        s.touch(2, true, false, 6200);
        assert!(s.over(6340));
    }
    #[test]
    fn from_the_right_edge() {
        let two = [(0.8, 0.3), (0.98, 0.28)];
        assert_eq!(one(&two, &moved(&two, -0.2, 0.01)), [Gesture::Edge]);
        assert_eq!(one(&moved(&two, -0.1, 0.0), &moved(&two, -0.3, 0.0)), []);
        assert_eq!(one(&two, &moved(&two, 0.0, 0.2)), []);
    }
    #[test]
    fn taps() {
        assert_eq!(one(&THREE, &THREE), [Gesture::Tap3]);
        assert_eq!(one(&FOUR, &moved(&FOUR, 0.01, 0.0)), [Gesture::Tap4]);
        assert_eq!(one(&THREE[..2], &THREE[..2]), []);
        // Resting is not tapping.
        let (mut h, mut t) = (Hand::default(), 0);
        for _ in 0..4 {
            assert_eq!(go(&mut h, &mut t, &THREE, &THREE), []);
        }
        assert_eq!(h.frame(&[], t), None);
    }
    #[test]
    fn fingers_come_and_leave_one_by_one() {
        let f = |n: usize, d: f32| -> Vec<(u32, f32, f32)> { FOUR[..n].iter().enumerate().map(|(i, p)| (i as u32, p.0, p.1 + d)).collect() };
        let mut h = Hand::default();
        // Four touch and leave within the time of a tap.
        for (i, n) in [1, 3, 4, 4, 3, 1].into_iter().enumerate() {
            assert_eq!(h.frame(&f(n, 0.0), i as u32 * 8), None);
        }
        assert_eq!(h.frame(&[], 60), Some(Gesture::Tap4));
        // Four swipe up, one is lifted, the others are drawn back: nothing.
        let mut t = 1000;
        let mut all = vec![];
        for d in [0.0, -0.05, -0.1, -0.15] {
            all.extend(h.frame(&f(4, d), t));
            t += 8;
        }
        for d in [-0.15, -0.05, 0.05, 0.1] {
            all.extend(h.frame(&f(3, d), t));
            t += 8;
        }
        all.extend(h.frame(&[], t));
        assert_eq!(all, []);
        // One touch is one gesture, however far it goes.
        let (mut h, mut t) = (Hand::default(), 0);
        assert_eq!(go(&mut h, &mut t, &THREE, &moved(&THREE, 0.0, 0.15)).len(), 1);
        assert_eq!(go(&mut h, &mut t, &moved(&THREE, 0.0, 0.15), &moved(&THREE, 0.0, 0.4)), []);
    }
    #[test]
    fn a_touch_whose_end_was_lost() {
        let mut h = Hand::default();
        h.frame(&[(0, 0.3, 0.3), (1, 0.4, 0.3), (2, 0.5, 0.3)], 0);
        assert_eq!(h.frame(&[(7, 0.3, 0.3)], 5000), None);
        assert_eq!(h.frame(&[], 5008), None);
    }
    #[test]
    fn note_is_read_back_or_ignored() {
        let mut v = Values::default();
        (v[0], v[13]) = (Some(1), Some(65535));
        assert_eq!(parse(&text(12, &v)), Some((12, v)));
        for bad in ["", "12", "12\nThreeFingerSlideEnabled=1\n", &text(12, &v).replace("65535", "x")] {
            assert_eq!(parse(bad), None);
        }
    }
    #[test]
    fn what_the_user_changed_is_left_alone() {
        let mut was = Values::default();
        was[0] = Some(1);
        let mut now = OURS.map(|o| Some(o.1));
        now[1] = Some(11);
        let back = put_back(&was, &now);
        assert_eq!(back.len(), 13);
        assert_eq!(back[0], ("ThreeFingerSlideEnabled", Some(1)));
        assert!(!back.iter().any(|b| b.0 == "ThreeFingerUp"));
    }
    /// Not a test: what Explorer goes by at the moment.
    #[test]
    #[ignore]
    fn explorer_holds() {
        let c = cache().expect("no settings cache");
        let mut v = 0;
        let all: Vec<u32> = NUMBERS.iter().map(|n| unsafe { assert!(c.value(*n, &mut v).is_ok()); v }).collect();
        println!("explorer {all:?}");
    }
    /// Needs a touchpad: what Glide makes of its description.
    #[test]
    #[ignore]
    fn this_touchpad() {
        unsafe {
            let mut n = 0;
            GetRawInputDeviceList(None, &mut n, size_of::<RAWINPUTDEVICELIST>() as u32);
            let mut all = vec![RAWINPUTDEVICELIST::default(); n as usize];
            GetRawInputDeviceList(Some(all.as_mut_ptr()), &mut n, size_of::<RAWINPUTDEVICELIST>() as u32);
            let pads: Vec<Pad> = all.iter().filter(|d| d.dwType == RIM_TYPEHID).filter_map(|d| {
                let mut i = RID_DEVICE_INFO { cbSize: size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
                let mut n = i.cbSize;
                GetRawInputDeviceInfoW(Some(d.hDevice), RIDI_DEVICEINFO, Some(&mut i as *mut _ as _), &mut n);
                (i.Anonymous.hid.usUsagePage == DIGITIZER && i.Anonymous.hid.usUsage == 5).then(|| Pad::new(d.hDevice)).flatten()
            }).collect();
            for p in &pads {
                println!("{} fingers in a report, {} wide, from {} {}", p.groups.len(), p.width, p.left, p.top);
            }
            assert!(!pads.is_empty());
        }
    }

    /// Not a test: finds the numbers on a new version of Windows.
    #[test]
    #[ignore]
    fn find_numbers() {
        let c = cache().expect("no settings cache");
        let was = read();
        println!("were {was:?}");
        for (i, (name, _)) in OURS.iter().enumerate() {
            set(name, Some(9000 + i as u32));
        }
        let look = |c: &ISettingsCache| (0..0x40).for_each(|id| assert!(unsafe { c.look_again(id) }.0 != 1));
        look(&c);
        let found: Vec<(u32, u32)> = (0..0x40).filter_map(|id| { let mut v = 0; unsafe { c.value(id, &mut v) }.is_ok().then_some((id, v)) }).collect();
        for ((name, _), v) in OURS.iter().zip(was) {
            set(name, v);
        }
        look(&c);
        assert_eq!(read(), was);
        for (id, v) in found {
            println!("{id:#x} {v} {}", if (9000..9014).contains(&v) { OURS[v as usize - 9000].0 } else { "" });
        }
    }
}
