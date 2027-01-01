//! The task window: what runs now, what was busy in the last 30 days, who is using a file, and
//! which programs are installed and can go.
//!
//! It is a program of its own, so it opens and answers also when the rest of Glide does not. All
//! that can take time (counting, icons, files) is done by other threads; the window only draws.
use crate::app::{registry, PERSONAL};
use crate::apps::{Image, Shape};
use crate::config::Config;
use crate::gfx::{Align::*, *};
use crate::locks::Found;
use crate::past::{self, Minute, Sum};
use crate::procs::{self, App, Col, Ended, Id, Line};
use crate::remove::{self, Gone, Program, Verdict, Way};
use crate::traffic::{size, speed};
use crate::views::{Theme, BAD, GOOD};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionColorBrush, ContainerVisual, SpriteVisual};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_FileDescription};
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlideTasks");
/// Its id in the dock.
pub const ID: &str = "Glide.Tasks";
pub const NAME: &str = "Activity Monitor";
const TOP: f32 = 52.0;
const HEAD: f32 = 26.0;
const ROW: f32 = 26.0;
/// The cards below the processes.
const FOOT: f32 = 104.0;
/// The graph above the history.
const GRAPH: f32 = 196.0;
/// A program that uses the file.
const HOLDER: f32 = 54.0;
const LEAST: (f32, f32) = (720.0, 440.0);
const POINTS: usize = 60;
const PACE: Duration = Duration::from_secs(2);
const WAKE: u32 = WM_APP + 1;
/// From another copy: show the programs that can be removed.
const SHOW_APPS: u32 = WM_APP + 2;
/// What is told to a new copy for that.
const APPS: &str = "--apps";
const NOTE: usize = 1;
const NUMBER: f32 = 104.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Processes,
    History,
    Files,
    Apps,
}
const TABS: [(Tab, &str, f32); 4] = [(Tab::Processes, "Processes", 86.0), (Tab::History, "History", 72.0), (Tab::Files, "Files in Use", 96.0), (Tab::Apps, "Apps", 60.0)];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    Name,
    Size,
    Used,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Close,
    Minimise,
    Zoom,
    Tab(Tab),
    End,
    Search,
    Clear,
    Sort(Col),
    Row(usize),
    Fold(usize),
    Range(usize),
    Bar(usize),
    Choose(bool),
    Again,
    /// The program in this line of the files.
    EndHolder(usize),
    /// Only programs that nobody needs, or all.
    Only(bool),
    Order(Order),
    /// The program in this line of the installed ones: ask, and do it.
    Remove(usize),
    Away,
    Cancel,
    Quit,
    Force,
    /// Takes the click so that nothing below gets it.
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
enum Pick {
    App(String),
    Part(Id),
}

/// Somebody is asked whether it shall really end.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    exe: String,
    title: String,
    all: Vec<Id>,
    /// It has a window that can be asked to close.
    gentle: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Now {
    apps: Vec<App>,
    cpu: f32,
    /// In use, and all there is.
    mem: (u64, u64),
    net: (f32, f32),
}

struct Known {
    name: String,
    path: String,
    icon: Option<Image>,
}

struct Holder {
    id: Id,
    exe: String,
    files: usize,
    first: String,
}

enum Ev {
    Move(f32, f32),
    Leave,
    Down(f32, f32),
    Twice(f32, f32),
    Up(f32, f32),
    Menu(f32, f32),
    Wheel(f32),
    Char(char),
    Key(VIRTUAL_KEY, bool),
    Size,
    Focus(bool),
    Theme,
    Dropped(PathBuf),
    Quiet,
    Now(Now),
    Known(String, Known),
    Past(usize, i64, Vec<Minute>),
    Found(PathBuf, Found, Vec<Holder>),
    Ended(Vec<Ended>),
    Apps(Vec<Program>),
    /// Icon and size of one of them.
    Face(String, Option<Image>, u64),
    /// Its id and name, and how it went.
    Gone(String, String, Gone),
    ShowApps,
}

/// Everything that is drawn. No Windows in it, so the pictures of the tests can be made from it.
pub struct View {
    tab: Tab,
    theme: Theme,
    dark: bool,
    active: bool,
    now: Now,
    points: VecDeque<(f32, f32)>,
    known: HashMap<String, Known>,
    sort: (Col, bool),
    open: HashSet<String>,
    lines: Vec<Line>,
    pick: Option<Pick>,
    query: String,
    typing: bool,
    scroll: f32,
    range: usize,
    from: i64,
    /// `None`: still being read.
    past: Option<Vec<Minute>>,
    remember: bool,
    bar: Option<usize>,
    sum: Sum,
    file: Option<PathBuf>,
    found: Option<(Found, Vec<Holder>)>,
    /// `None`: still being looked for.
    apps: Option<Vec<Program>>,
    /// Those that are shown, in their order.
    shown: Vec<usize>,
    only: bool,
    order: Order,
    /// Shall this one really go?
    away: Option<Program>,
    /// The one that is being removed.
    busy: Option<String>,
    ask: Option<Ask>,
    note: Option<String>,
    hover: Option<Hit>,
}

impl View {
    fn new(dark: bool) -> View {
        View {
            tab: Tab::Processes,
            theme: Theme::new(dark, true, crate::views::ACCENTS[0]),
            dark,
            active: true,
            now: Now::default(),
            points: VecDeque::new(),
            known: HashMap::new(),
            sort: (Col::Cpu, true),
            open: HashSet::new(),
            lines: vec![],
            pick: None,
            query: String::new(),
            typing: false,
            scroll: 0.0,
            range: 1,
            from: 0,
            past: None,
            remember: true,
            bar: None,
            sum: Sum::default(),
            file: None,
            found: None,
            apps: None,
            shown: vec![],
            only: false,
            order: Order::Name,
            away: None,
            busy: None,
            ask: None,
            note: None,
            hover: None,
        }
    }

    fn name(&self, exe: &str) -> String {
        self.known.get(exe).map_or_else(|| crate::memory::words(exe), |k| k.name.clone())
    }

    fn sort_again(&mut self) {
        self.lines = procs::lines(&self.now.apps, &self.query, self.sort, &self.open, |e| self.name(e));
    }

    fn sum_again(&mut self) {
        let (_, step, bars) = past::RANGES[self.range];
        self.sum = past::sum(self.past.as_deref().unwrap_or_default(), self.from, step, bars, self.bar);
        let q = self.query.trim().to_lowercase();
        if !q.is_empty() {
            let mut apps = std::mem::take(&mut self.sum.apps);
            apps.retain(|a| a.exe.contains(&q) || self.name(&a.exe).to_lowercase().contains(&q));
            self.sum.apps = apps;
        }
    }

    fn apps_again(&mut self) {
        let Some(all) = &self.apps else { return self.shown.clear() };
        let q = self.query.trim().to_lowercase();
        let fits = |p: &Program| (!self.only || p.verdict == Verdict::Safe) && [&p.name, &p.by, p.about].iter().any(|t| t.to_lowercase().contains(&q));
        let mut shown: Vec<usize> = (0..all.len()).filter(|i| fits(&all[*i])).collect();
        shown.sort_by_key(|i| {
            let p = &all[*i];
            let first = match self.order {
                Order::Name => 0,
                Order::Size => -(p.size as i64),
                // The longest unused first; what nobody knows about comes after, what runs last.
                Order::Used if p.runs => i64::MAX,
                Order::Used => p.used.unwrap_or(i64::MAX - 1),
            };
            (first, p.name.to_lowercase())
        });
        self.shown = shown;
    }

    fn pick_of(&self, (a, p): Line) -> Pick {
        match p {
            None => Pick::App(self.now.apps[a].exe.clone()),
            Some(p) => Pick::Part(self.now.apps[a].parts[p].id),
        }
    }

    /// The line that is chosen, if it is still there.
    fn picked(&self) -> Option<usize> {
        let p = self.pick.as_ref()?;
        self.lines.iter().position(|l| self.pick_of(*l) == *p)
    }

    /// Where the list is, and how high all of it would be.
    fn list(&self, w: f32, h: f32) -> (Rect, f32) {
        match self.tab {
            Tab::Processes => (rect(0.0, TOP + HEAD, w, h - TOP - HEAD - FOOT), self.lines.len() as f32 * ROW),
            Tab::History => (rect(0.0, TOP + GRAPH + HEAD, w, h - TOP - GRAPH - HEAD), self.sum.apps.len() as f32 * ROW),
            Tab::Files => (rect(0.0, TOP + 66.0, w, h - TOP - 66.0), self.found.as_ref().map_or(0, |f| f.1.len()) as f32 * HOLDER),
            Tab::Apps => (rect(0.0, TOP + 42.0, w, h - TOP - 42.0), self.shown.len() as f32 * HOLDER),
        }
    }

    fn keep_scroll(&mut self, w: f32, h: f32) {
        let (r, all) = self.list(w, h);
        self.scroll = self.scroll.clamp(0.0, (all + 8.0 - r.h).max(0.0));
    }

    /// Scroll until line `i` is seen.
    fn see(&mut self, i: usize, w: f32, h: f32) {
        let r = self.list(w, h).0;
        let y = i as f32 * ROW;
        self.scroll = self.scroll.clamp((y + ROW + 4.0 - r.h).max(0.0), y.max(0.0));
        self.keep_scroll(w, h);
    }

    // ───── drawing ─────

    fn draw(&self, p: &Painter, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        // What scrolls goes first; what lies over it afterwards.
        match self.tab {
            Tab::Processes => self.processes(p, w, h, hits),
            Tab::History => self.history(p, w, h, hits),
            Tab::Files => self.files(p, w, h, hits),
            Tab::Apps => self.programs(p, w, h, hits),
        }
        self.toolbar(p, w, hits);
        if let Some(n) = &self.note {
            let wide = (p.width(n, 13.0, 500) + 36.0).min(w - 40.0);
            let r = rect((w - wide) / 2.0, h - 52.0, wide, 34.0);
            p.fill(r, 17.0, Rgba::hex(if self.dark { 0x48484c } else { 0x2c2c2e }));
            p.text(n, r, 13.0, 500, Center, Rgba::hex(0xffffff));
        }
        if let Some(a) = &self.ask {
            self.sheet(p, a, w, h, hits);
        }
        if let Some(a) = &self.away {
            self.sheet_away(p, a, w, h, hits);
        }
    }

    fn toolbar(&self, p: &Painter, w: f32, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let ink = t.text.a(if self.active { 1.0 } else { 0.55 });
        let near = matches!(self.hover, Some(Hit::Close | Hit::Minimise | Hit::Zoom));
        for (i, (c, a)) in [(0xff5f57, Hit::Close), (0xfebc2e, Hit::Minimise), (0x28c840, Hit::Zoom)].into_iter().enumerate() {
            let r = rect(18.0 + 20.0 * i as f32, TOP / 2.0 - 6.0, 12.0, 12.0);
            p.fill(r, 6.0, if self.active || near { Rgba::hex(c) } else { t.text.a(0.22) });
            if near {
                let (dark, (x, y)) = (Rgba::hex(0).a(0.6), r.mid());
                if a == Hit::Close {
                    p.symbol(0xE8BB, r, 6.0, dark);
                } else {
                    p.fill(rect(x - 3.5, y - 0.6, 7.0, 1.2), 0.0, dark);
                    if a == Hit::Zoom {
                        p.fill(rect(x - 0.6, y - 3.5, 1.2, 7.0), 0.0, dark);
                    }
                }
            }
            hits.push((rect(r.x - 4.0, 8.0, 20.0, TOP - 16.0), a));
        }
        let all: Vec<(&str, f32, bool, Hit)> = TABS.iter().map(|(tab, n, wide)| (*n, *wide, self.tab == *tab, Hit::Tab(*tab))).collect();
        self.segments(p, 96.0, TOP / 2.0 - 14.0, &all, ink, hits);
        // ── end it
        let can = self.tab == Tab::Processes && self.picked().is_some();
        let r = rect(w - 14.0 - 200.0 - 44.0, TOP / 2.0 - 14.0, 32.0, 28.0);
        if self.tab == Tab::Processes {
            if can && self.hover == Some(Hit::End) {
                p.fill(r, 6.0, t.text.a(0.08));
            }
            let c = rect(r.x + 7.0, r.y + 5.0, 18.0, 18.0);
            let ink = if can { ink } else { t.text.a(0.25) };
            p.stroke(c, 9.0, ink, 1.4);
            p.symbol(0xE8BB, c, 7.5, ink);
            hits.push((r, if can { Hit::End } else { Hit::Nothing }));
        }
        // ── search
        if self.tab == Tab::Files {
            return;
        }
        let r = rect(w - 14.0 - 200.0, TOP / 2.0 - 14.0, 200.0, 28.0);
        p.fill(r, 7.0, t.text.a(0.07));
        if self.typing {
            p.stroke(r, 7.0, t.accent.a(0.8), 1.6);
        }
        p.symbol(0xE721, rect(r.x + 4.0, r.y, 24.0, r.h), 12.0, t.text.a(0.6));
        let words = rect(r.x + 30.0, r.y, r.w - 56.0, r.h);
        if self.query.is_empty() && !self.typing {
            p.text("Search", words, 13.0, 400, Left, t.text.a(0.45));
        } else {
            let long = p.width(&self.query, 13.0, 400);
            p.text(&self.query, words, 13.0, 400, if long > words.w { Right } else { Left }, t.text);
            if self.typing {
                p.fill(rect((words.x + long + 1.0).min(words.right()), r.y + 6.0, 1.4, 16.0), 0.0, t.accent);
            }
        }
        hits.push((r, Hit::Search));
        if !self.query.is_empty() {
            let c = rect(r.right() - 25.0, r.y + 4.0, 20.0, 20.0);
            p.symbol(0xE8BB, c, 8.0, t.text.a(0.7));
            hits.push((c, Hit::Clear));
        }
    }

    /// Choices side by side, one of them on.
    fn segments(&self, p: &Painter, x: f32, y: f32, all: &[(&str, f32, bool, Hit)], ink: Rgba, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let wide: f32 = all.iter().map(|a| a.1).sum();
        p.fill(rect(x, y, wide + 4.0, 28.0), 7.0, t.text.a(0.07));
        let mut at = x + 2.0;
        for (name, wide, on, hit) in all {
            let r = rect(at, y + 2.0, *wide, 24.0);
            if *on {
                p.fill(r, 5.5, if self.dark { t.text.a(0.2) } else { Rgba::hex(0xffffff) });
                if !self.dark {
                    p.stroke(r, 5.5, Rgba::hex(0).a(0.08), 1.0);
                }
            } else if self.hover == Some(*hit) {
                p.fill(r, 5.5, t.text.a(0.06));
            }
            p.text(name, r, 12.5, if *on { 600 } else { 400 }, Center, ink);
            hits.push((r, *hit));
            at += wide;
        }
    }

    fn icon(&self, p: &Painter, exe: &str, r: Rect) {
        self.tile(p, self.known.get(exe).and_then(|k| k.icon.as_ref()), r);
    }

    fn tile(&self, p: &Painter, icon: Option<&Image>, r: Rect) {
        let round = r.w * 0.23;
        match icon {
            Some(i) if i.shape == Shape::Full => p.image(i, r, round, 1.0),
            Some(i) => {
                p.fill(r, round, Rgba::hex(if i.shape == Shape::OnDark { 0x2b2b30 } else { 0xf0f0f4 }));
                p.image(i, r.inset(r.w * 0.1), 0.0, 1.0);
            }
            None => {
                p.fill(r, round, self.theme.text.a(0.1));
                p.symbol(0xE713, r, r.h * 0.6, self.theme.text.a(0.55));
            }
        }
    }

    /// The names of the columns; those that can be chosen sort the list.
    fn head(&self, p: &Painter, w: f32, y: f32, first: &str, others: &[(&str, Option<Col>)], hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        p.fill(rect(0.0, y, w, HEAD), 0.0, self.page());
        p.fill(rect(0.0, y + HEAD - 1.0, w, 1.0), 0.0, t.text.a(0.1));
        let mut one = |name: &str, r: Rect, col: Option<Col>, right: bool| {
            let on = col.is_some_and(|c| c == self.sort.0);
            if col.is_some() && self.hover == col.map(Hit::Sort) {
                p.fill(rect(r.x, r.y + 2.0, r.w, r.h - 5.0), 5.0, t.text.a(0.06));
            }
            let ink = t.text.a(if on { 0.9 } else { 0.55 });
            let words = rect(r.x + 8.0, r.y, r.w - 26.0, r.h - 1.0);
            p.text(name, words, 11.5, if on { 600 } else { 500 }, if right { Right } else { Left }, ink);
            if on {
                let x = if right { r.right() - 17.0 } else { words.x + p.width(name, 11.5, 600) + 4.0 };
                p.symbol(if self.sort.1 != (col == Some(Col::Name)) { 0xE70D } else { 0xE70E }, rect(x, r.y, 12.0, r.h - 1.0), 7.0, ink);
            }
            if let Some(c) = col {
                hits.push((r, Hit::Sort(c)));
            }
        };
        let left = w - 8.0 - NUMBER * others.len() as f32;
        one(first, rect(8.0, y, left - 8.0, HEAD), others[0].1.map(|_| Col::Name), false);
        for (i, (n, c)) in others.iter().enumerate() {
            one(n, rect(left + NUMBER * i as f32, y, NUMBER, HEAD), *c, true);
        }
    }

    fn page(&self) -> Rgba {
        Rgba::hex(if self.dark { 0x1c1c1e } else { 0xffffff })
    }

    fn numbers(&self, p: &Painter, w: f32, y: f32, all: &[String], ink: Rgba) {
        let left = w - 8.0 - NUMBER * all.len() as f32;
        for (i, s) in all.iter().enumerate() {
            p.text(s, rect(left + NUMBER * i as f32, y, NUMBER - 18.0, ROW), 12.5, 400, Right, ink);
        }
    }

    fn thumb(&self, p: &Painter, r: Rect, all: f32) {
        if all + 8.0 > r.h && r.h > 40.0 {
            let long = (r.h * r.h / (all + 8.0)).max(28.0);
            let y = r.y + (r.h - long) * self.scroll / (all + 8.0 - r.h);
            p.fill(rect(r.right() - 9.0, y + 2.0, 6.0, long - 4.0), 3.0, self.theme.text.a(0.25));
        }
    }

    /// The lines of a list that can be seen: number and top.
    fn seen(&self, r: Rect, n: usize, high: f32) -> impl Iterator<Item = (usize, f32)> {
        let first = (self.scroll / high) as usize;
        let (scroll, end) = (self.scroll, r.bottom());
        (first..n).map(move |i| (i, r.y + 2.0 + i as f32 * high - scroll)).take_while(move |l| l.1 < end)
    }

    fn empty(&self, p: &Painter, r: Rect, title: &str, more: &str) {
        let y = r.y + r.h / 2.0 - 26.0;
        p.text(title, rect(r.x, y, r.w, 26.0), 15.0, 600, Center, self.theme.text.a(0.75));
        p.text(more, rect(r.x, y + 26.0, r.w, 22.0), 12.5, 400, Center, self.theme.text.a(0.5));
    }

    fn processes(&self, p: &Painter, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let (r, all) = self.list(w, h);
        let picked = self.picked();
        p.clipped(r, || {
            for (i, y) in self.seen(r, self.lines.len(), ROW) {
                let (a, part) = self.lines[i];
                let app = &self.now.apps[a];
                let line = rect(8.0, y, w - 16.0, ROW);
                let on = picked == Some(i);
                if on {
                    p.fill(line, 6.0, if self.active { t.accent } else { t.text.a(0.16) });
                } else if i % 2 == 1 {
                    p.fill(line, 6.0, t.text.a(0.035));
                }
                let ink = if on && self.active { t.on_accent } else { t.text };
                hits.push((line, Hit::Row(i)));
                let room = w - 8.0 - NUMBER * 4.0;
                let (cpu, own, data, hung) = match part {
                    None => (app.cpu, app.own, app.data, app.hung()),
                    Some(k) => (app.parts[k].cpu, app.parts[k].own, app.parts[k].data, app.parts[k].hung),
                };
                let (name, x) = match part {
                    None => {
                        if app.parts.len() > 1 {
                            let f = rect(12.0, y, 18.0, ROW);
                            p.symbol(if self.open.contains(&app.exe) { 0xE70D } else { 0xE76C }, f, 8.0, ink.a(0.6));
                            hits.push((f, Hit::Fold(i)));
                        }
                        self.icon(p, &app.exe, rect(32.0, y + 4.0, 18.0, 18.0));
                        (self.name(&app.exe), 58.0)
                    }
                    Some(k) => (format!("Process {}", app.parts[k].id.0), 74.0),
                };
                let long = p.width(&name, 13.0, 400).min(room - x);
                p.text(&name, rect(x, y, room - x, ROW), 13.0, 400, Left, ink.a(if part.is_some() { 0.75 } else { 1.0 }));
                if hung && x + long + 110.0 < room {
                    p.text("Not responding", rect(x + long + 10.0, y, 100.0, ROW), 11.5, 600, Left, if on { ink } else { BAD });
                }
                let count = if part.is_none() { app.parts.len().to_string() } else { String::new() };
                self.numbers(p, w, y, &[percent(cpu), memory(own), if data < 1e3 { "0".into() } else { speed(data) }, count], ink.a(0.85));
            }
        });
        // Nothing below the edge of the list may be clicked.
        for i in hits.iter_mut() {
            let (top, end) = (i.0.y.max(r.y), i.0.bottom().min(r.bottom()));
            (i.0.y, i.0.h) = (top, (end - top).max(0.0));
        }
        hits.retain(|i| i.0.h > 0.0);
        if self.lines.is_empty() {
            let (a, b) = if self.now.apps.is_empty() { ("Counting…", "") } else { ("Nothing like that is running", "Search for a name or the number of a process.") };
            self.empty(p, r, a, b);
        }
        self.thumb(p, r, all);
        self.head(p, w, TOP, "Program", &[("Processor", Some(Col::Cpu)), ("Memory", Some(Col::Memory)), ("Read, written", Some(Col::Data)), ("Processes", Some(Col::Count))], hits);
        // ── all together
        let y = h - FOOT;
        p.fill(rect(0.0, y, w, FOOT), 0.0, self.page());
        p.fill(rect(0.0, y, w, 1.0), 0.0, t.text.a(0.1));
        let wide = (w - 32.0 - 24.0) / 3.0;
        let card = |i: usize| rect(16.0 + (wide + 12.0) * i as f32, y + 12.0, wide, FOOT - 24.0);
        let gb = |b: u64| b as f32 / (1u64 << 30) as f32;
        let (used, total) = self.now.mem;
        let texts = [("Processor", percent(self.now.cpu)), ("Memory", if total == 0 { String::new() } else { format!("{:.1} of {:.0} GB", gb(used), gb(total)) })];
        for (i, (name, value)) in texts.iter().enumerate() {
            let c = card(i);
            p.fill(c, 9.0, t.card());
            p.text(name, rect(c.x + 12.0, c.y + 6.0, 100.0, 20.0), 12.0, 600, Left, t.text.a(0.6));
            p.text(value, rect(c.x + 80.0, c.y + 6.0, c.w - 92.0, 20.0), 12.5, 600, Right, t.text);
            let g = rect(c.x + 12.0, c.y + 30.0, c.w - 24.0, c.h - 40.0);
            let step = g.w / POINTS as f32;
            let blank = POINTS - self.points.len().min(POINTS);
            for (k, v) in self.points.iter().enumerate() {
                let v = if i == 0 { v.0 } else { v.1 };
                let high = (g.h * v.clamp(0.0, 1.0)).max(1.0);
                p.fill(rect(g.x + step * (blank + k) as f32, g.bottom() - high, (step - 1.0).max(1.0), high), 1.0, if i == 0 { t.accent } else { GOOD });
            }
        }
        let c = card(2);
        p.fill(c, 9.0, t.card());
        let count: usize = self.now.apps.iter().map(|a| a.parts.len()).sum();
        for (i, (name, value)) in [("Download", speed(self.now.net.0)), ("Upload", speed(self.now.net.1)), ("Programs, processes", format!("{}, {count}", self.now.apps.len()))].iter().enumerate() {
            let y = c.y + 8.0 + 22.0 * i as f32;
            p.text(name, rect(c.x + 12.0, y, c.w * 0.62, 20.0), 12.0, 400, Left, t.text.a(0.6));
            p.text(value, rect(c.x + 80.0, y, c.w - 92.0, 20.0), 12.5, 600, Right, t.text);
        }
    }

    fn history(&self, p: &Painter, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let (r, all) = self.list(w, h);
        let ready = self.past.is_some();
        p.clipped(r, || {
            for (i, y) in self.seen(r, self.sum.apps.len(), ROW) {
                let a = &self.sum.apps[i];
                if i % 2 == 1 {
                    p.fill(rect(8.0, y, w - 16.0, ROW), 6.0, t.text.a(0.035));
                }
                self.icon(p, &a.exe, rect(20.0, y + 4.0, 18.0, 18.0));
                p.text(&self.name(&a.exe), rect(46.0, y, w - 60.0 - NUMBER * 3.0, ROW), 13.0, 400, Left, t.text);
                self.numbers(p, w, y, &[percent(a.cpu), memory((a.mb as u64) << 20), size(a.kb << 10)], t.text.a(0.85));
            }
        });
        if self.sum.apps.is_empty() {
            let (a, b) = match () {
                _ if !ready => ("Reading…", ""),
                _ if !self.query.trim().is_empty() => ("Nothing like that was busy", ""),
                _ if self.bar.is_some() => ("Glide did not run then", "Choose another time in the graph."),
                _ if !self.remember => ("The history is off", "Turn it on in the settings of Glide, under General."),
                _ => ("Nothing is written down yet", "Once a minute Glide notes what is busy. Come back in a while."),
            };
            self.empty(p, r, a, b);
        }
        self.thumb(p, r, all);
        let y = TOP;
        p.fill(rect(0.0, y, w, GRAPH), 0.0, self.page());
        let ranges: Vec<(&str, f32, bool, Hit)> = past::RANGES.iter().enumerate().map(|(i, r)| (r.0, 66.0, self.range == i, Hit::Range(i))).collect();
        self.segments(p, 16.0, y + 4.0, &ranges, t.text, hits);
        let (_, step, bars) = past::RANGES[self.range];
        let at = |i: usize| crate::views::when((self.from + i as i64 * step) * 60, false);
        let words = match self.bar {
            Some(b) => format!("{} to {}", at(b), at(b + 1).rsplit(' ').next().unwrap_or_default()),
            None => "Click the graph to see one moment".into(),
        };
        p.text(&words, rect(w * 0.45, y + 4.0, w * 0.55 - 18.0, 28.0), 12.5, if self.bar.is_some() { 600 } else { 400 }, Right, t.text.a(if self.bar.is_some() { 0.9 } else { 0.5 }));
        // ── processor above, memory below
        let g = rect(16.0, y + 38.0, w - 32.0, 80.0);
        let m = rect(16.0, g.bottom() + 5.0, g.w, 44.0);
        for (r, name) in [(g, "Processor"), (m, "Memory")] {
            p.fill(r, 6.0, t.card());
            p.text(name, rect(r.x + 8.0, r.y + 2.0, 100.0, 14.0), 10.5, 600, Left, t.text.a(0.45));
        }
        let wide = (g.w - 8.0) / bars as f32;
        for i in 0..bars {
            let x = g.x + 4.0 + wide * i as f32;
            let whole = rect(x, g.y, wide, m.bottom() - g.y);
            if self.bar == Some(i) || self.hover == Some(Hit::Bar(i)) {
                p.fill(whole, 3.0, t.text.a(if self.bar == Some(i) { 0.2 } else { 0.1 }));
            }
            if let Some(Some((c, mem))) = self.sum.bars.get(i) {
                let faint = if self.bar.is_some_and(|b| b != i) { 0.45 } else { 1.0 };
                for (r, v, ink) in [(g, *c, t.accent), (m, *mem, GOOD)] {
                    // Below the name.
                    let high = ((r.h - 18.0) * v.clamp(0.0, 1.0)).max(1.5);
                    p.fill(rect(x + 0.5, r.bottom() - 2.0 - high, (wide - 1.5).max(1.0), high), 1.0, ink.a(faint));
                }
            }
            hits.push((whole, Hit::Bar(i)));
        }
        let y = m.bottom() + 3.0;
        p.text(&at(0), rect(g.x + 2.0, y, 160.0, 18.0), 10.5, 400, Left, t.text.a(0.5));
        p.text(&at(bars / 2), rect(g.mid().0 - 80.0, y, 160.0, 18.0), 10.5, 400, Center, t.text.a(0.5));
        p.text("Now", rect(g.right() - 162.0, y, 160.0, 18.0), 10.5, 400, Right, t.text.a(0.5));
        self.head(p, w, TOP + GRAPH, "Program", &[("Processor", None), ("Most memory", None), ("Read, written", None)], hits);
    }

    fn button(&self, p: &Painter, r: Rect, name: &str, main: bool, h: Hit, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let hot = self.hover == Some(h);
        p.fill(r, 7.0, if main { t.accent.a(if hot { 0.85 } else { 1.0 }) } else { t.text.a(if hot { 0.17 } else { 0.1 }) });
        p.text(name, r, 13.0, 500, Center, if main { t.on_accent } else { t.text });
        hits.push((r, h));
    }

    fn files(&self, p: &Painter, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let Some(file) = &self.file else {
            let r = rect(24.0, TOP + 8.0, w - 48.0, h - TOP - 32.0);
            p.stroke(r, 16.0, t.text.a(0.16), 1.6);
            let y = r.mid().1 - 92.0;
            p.symbol(0xE8B7, rect(r.x, y, r.w, 56.0), 44.0, t.accent);
            p.text("Drop a file or folder here", rect(r.x, y + 64.0, r.w, 30.0), 18.0, 600, Center, t.text);
            p.text("to see which programs are using it, when it cannot be deleted, moved or renamed.", rect(r.x, y + 94.0, r.w, 22.0), 13.0, 400, Center, t.text.a(0.55));
            self.button(p, rect(r.mid().0 - 138.0, y + 134.0, 132.0, 30.0), "Choose File…", false, Hit::Choose(false), hits);
            self.button(p, rect(r.mid().0 + 6.0, y + 134.0, 132.0, 30.0), "Choose Folder…", false, Hit::Choose(true), hits);
            return;
        };
        let (r, all) = self.list(w, h);
        match &self.found {
            None => self.empty(p, r, "Looking…", "A large folder can take some seconds."),
            Some((f, _)) if f.looked <= 1 && f.denied == 1 => self.empty(p, r, "Windows did not let Glide look at it", "It may be gone, or belong to another user."),
            Some((f, who)) if who.is_empty() => {
                p.symbol(0xE73E, rect(r.x, r.mid().1 - 74.0, r.w, 40.0), 30.0, GOOD);
                self.empty(p, r, "No program is using it", if f.cut { "Of programs of Windows itself only a part of this large folder was looked at." } else { "No open file stands in the way of deleting, moving or renaming it." });
            }
            Some((_, who)) => p.clipped(r, || {
                for (i, y) in self.seen(r, who.len(), HOLDER) {
                    let k = &who[i];
                    if i % 2 == 0 {
                        p.fill(rect(16.0, y, w - 32.0, HOLDER - 2.0), 9.0, t.text.a(0.045));
                    }
                    self.icon(p, &k.exe, rect(28.0, y + 11.0, 30.0, 30.0));
                    p.text(&self.name(&k.exe), rect(70.0, y + 7.0, w - 220.0, 20.0), 13.5, 600, Left, t.text);
                    let more = if k.files > 1 { format!("  and {} more", k.files - 1) } else { String::new() };
                    let room = w - 220.0 - p.width(&more, 12.0, 400);
                    p.text(&(shorten(&k.first, room, |s| p.width(s, 12.0, 400)) + &more), rect(70.0, y + 26.0, w - 210.0, 18.0), 12.0, 400, Left, t.text.a(0.55));
                    if procs::never(&k.exe).is_none() {
                        self.button(p, rect(w - 112.0, y + 12.0, 84.0, 28.0), "Quit…", false, Hit::EndHolder(i), hits);
                    }
                }
            }),
        }
        self.thumb(p, r, all);
        p.fill(rect(0.0, TOP, w, 64.0), 0.0, self.page());
        let c = rect(16.0, TOP + 4.0, w - 32.0, 48.0);
        p.fill(c, 10.0, t.card());
        p.symbol(0xE8B7, rect(c.x + 10.0, c.y, 28.0, c.h), 18.0, t.accent);
        let text = file.to_string_lossy();
        p.text(&shorten(&text, c.w - 320.0, |s| p.width(s, 13.0, 500)), rect(c.x + 48.0, c.y, c.w - 310.0, c.h), 13.0, 500, Left, t.text);
        self.button(p, rect(c.right() - 254.0, c.y + 10.0, 92.0, 28.0), "Look Again", false, Hit::Again, hits);
        self.button(p, rect(c.right() - 154.0, c.y + 10.0, 68.0, 28.0), "File…", false, Hit::Choose(false), hits);
        self.button(p, rect(c.right() - 78.0, c.y + 10.0, 68.0, 28.0), "Folder…", false, Hit::Choose(true), hits);
    }

    fn programs(&self, p: &Painter, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let t = &self.theme;
        let (r, high) = self.list(w, h);
        let all = self.apps.as_deref().unwrap_or_default();
        p.clipped(r, || {
            for (i, y) in self.seen(r, self.shown.len(), HOLDER) {
                let a = &all[self.shown[i]];
                if i % 2 == 0 {
                    p.fill(rect(16.0, y, w - 32.0, HOLDER - 2.0), 9.0, t.text.a(0.045));
                }
                self.tile(p, a.icon.as_ref(), rect(28.0, y + 11.0, 30.0, 30.0));
                let room = w - 70.0 - 268.0;
                let mark = match a.verdict {
                    _ if a.back => Some(("Came back", crate::views::WARN)),
                    Verdict::Safe => Some(("Safe to remove", GOOD)),
                    _ => None,
                };
                let wide = mark.map_or(0.0, |m| p.width(m.0, 10.5, 600) + 24.0);
                let name = shorten(&a.name, room - wide, |s| p.width(s, 13.5, 600));
                p.text(&name, rect(70.0, y + 7.0, room - wide + 4.0, 20.0), 13.5, 600, Left, t.text);
                if let Some((word, c)) = mark {
                    let m = rect(70.0 + p.width(&name, 13.5, 600) + 8.0, y + 9.0, wide - 8.0, 17.0);
                    p.fill(m, 8.5, c.a(0.18));
                    p.text(word, m, 10.5, 600, Center, if self.dark { c } else { t.text.a(0.75) });
                }
                p.text(if a.about.is_empty() { &a.by } else { a.about }, rect(70.0, y + 26.0, room, 18.0), 12.0, 400, Left, t.text.a(0.55));
                let c = rect(w - 262.0, y, 136.0, HOLDER - 2.0);
                p.text(&if a.size == 0 { String::new() } else { size(a.size) }, rect(c.x, c.y + 7.0, c.w, 20.0), 12.5, 500, Right, t.text.a(0.85));
                let used = match a.used {
                    _ if a.runs => "Running now".into(),
                    Some(at) => format!("Opened {}", crate::views::dated(at)),
                    None => "No record of use".into(),
                };
                p.text(&used, rect(c.x, c.y + 26.0, c.w, 18.0), 11.5, 400, Right, t.text.a(0.5));
                let b = rect(w - 112.0, y + 12.0, 84.0, 28.0);
                match () {
                    _ if self.busy.as_ref() == Some(&a.id) => p.text("Removing…", b, 12.0, 500, Center, t.text.a(0.6)),
                    _ if a.verdict == Verdict::Keep => {
                        p.symbol(0xE72E, rect(b.x + 10.0, b.y, 16.0, b.h), 11.0, t.text.a(0.4));
                        p.text("Needed", rect(b.x + 28.0, b.y, 56.0, b.h), 12.0, 400, Left, t.text.a(0.5));
                    }
                    _ => self.button(p, b, "Remove…", false, Hit::Remove(i), hits),
                }
            }
        });
        for i in hits.iter_mut() {
            let (top, end) = (i.0.y.max(r.y), i.0.bottom().min(r.bottom()));
            (i.0.y, i.0.h) = (top, (end - top).max(0.0));
        }
        hits.retain(|i| i.0.h > 0.0);
        if self.shown.is_empty() {
            let (a, b) = match () {
                _ if self.apps.is_none() => ("Looking…", ""),
                _ if !self.query.trim().is_empty() => ("Nothing like that is installed", ""),
                _ => ("Nothing here is surely useless", "Under All you see everything that is installed."),
            };
            self.empty(p, r, a, b);
        }
        self.thumb(p, r, high);
        p.fill(rect(0.0, TOP, w, 42.0), 0.0, self.page());
        let safe = all.iter().filter(|a| a.verdict == Verdict::Safe).count();
        let (a, b) = (format!("All {}", all.len()), format!("Safe to Remove {safe}"));
        self.segments(p, 16.0, TOP + 4.0, &[(&a, 76.0, !self.only, Hit::Only(false)), (&b, 136.0, self.only, Hit::Only(true))], t.text, hits);
        let by = [("Name", Order::Name), ("Size", Order::Size), ("Longest Unused", Order::Used)];
        let by: Vec<(&str, f32, bool, Hit)> = by.iter().map(|o| (o.0, if o.1 == Order::Used { 118.0 } else { 58.0 }, self.order == o.1, Hit::Order(o.1))).collect();
        self.segments(p, w - 16.0 - 238.0, TOP + 4.0, &by, t.text, hits);
    }

    fn sheet_away(&self, p: &Painter, a: &Program, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let mut words = vec![];
        if !a.about.is_empty() && a.verdict == Verdict::Yours {
            words.push(a.about.to_string());
        }
        match &a.way {
            Way::Store(_) => words.extend(["Its own settings and data go with it.".into(), "You can get it again from the Microsoft Store.".into()]),
            Way::Program { machine, .. } => {
                if *machine {
                    words.push("Windows asks for your permission: click Yes.".into());
                }
                words.push("Its own uninstaller opens and does the rest.".into());
            }
        }
        if a.runs {
            words.push("It is running. Save your work in it first.".into());
        }
        let r = self.frame(p, a.icon.as_ref(), &format!("Remove {}?", a.name), &words, w, h, hits);
        let y = r.bottom() - 48.0;
        self.button(p, rect(r.right() - 220.0, y, 90.0, 30.0), "Cancel", false, Hit::Cancel, hits);
        self.button(p, rect(r.right() - 120.0, y, 100.0, 30.0), "Remove", true, Hit::Away, hits);
    }

    /// A question over everything else.
    fn frame(&self, p: &Painter, icon: Option<&Image>, title: &str, words: &[String], w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) -> Rect {
        let t = &self.theme;
        hits.push((rect(0.0, 0.0, w, h), Hit::Nothing));
        p.fill(rect(0.0, 0.0, w, h), 0.0, Rgba::hex(0).a(if self.dark { 0.5 } else { 0.25 }));
        let r = rect((w - 440.0) / 2.0, ((h - 196.0) * 0.4).max(20.0), 440.0, 196.0);
        p.fill(r, 14.0, Rgba::hex(if self.dark { 0x2c2c2f } else { 0xf6f6f8 }));
        p.stroke(r, 14.0, t.text.a(0.14), 1.0);
        self.tile(p, icon, rect(r.x + 20.0, r.y + 22.0, 44.0, 44.0));
        let x = r.x + 80.0;
        p.text(title, rect(x, r.y + 20.0, r.right() - x - 16.0, 24.0), 15.0, 700, Left, t.text);
        for (i, l) in words.iter().enumerate() {
            // 2026-12: the end of the warning was cut off.
            debug_assert!(i < 5 && p.width(l, 12.5, 400) <= r.right() - x - 12.0, "no room for: {l}");
            p.text(l, rect(x, r.y + 48.0 + 20.0 * i as f32, r.right() - x - 12.0, 20.0), 12.5, 400, Left, t.text.a(0.7));
        }
        r
    }

    fn sheet(&self, p: &Painter, a: &Ask, w: f32, h: f32, hits: &mut Vec<(Rect, Hit)>) {
        let what = if a.all.len() > 1 { format!("its {} processes", a.all.len()) } else { "it".into() };
        let mut words = vec![
            if a.gentle { "Quit asks it to close, so it can save first." } else { "It has no window that could be asked to close." }.to_string(),
            format!("Force Quit ends {what} at once."),
            "What is not saved is lost then.".into(),
        ];
        if a.exe == "explorer.exe" {
            words.push("After Force Quit, Windows starts Explorer again by itself.".into());
        }
        let icon = self.known.get(&a.exe).and_then(|k| k.icon.as_ref());
        let r = self.frame(p, icon, &format!("Quit {}?", a.title), &words, w, h, hits);
        let y = r.bottom() - 48.0;
        self.button(p, rect(r.x + 20.0, y, 104.0, 30.0), "Force Quit", !a.gentle, Hit::Force, hits);
        self.button(p, rect(r.right() - 20.0 - 90.0 - if a.gentle { 100.0 } else { 0.0 }, y, 90.0, 30.0), "Cancel", false, Hit::Cancel, hits);
        if a.gentle {
            self.button(p, rect(r.right() - 110.0, y, 90.0, 30.0), "Quit", true, Hit::Quit, hits);
        }
    }
}

/// As Windows counts memory, so that it fits the "of 32 GB".
fn memory(v: u64) -> String {
    let mb = v as f64 / (1u64 << 20) as f64;
    if mb < 1000.0 { format!("{mb:.0} MB") } else { format!("{:.1} GB", mb / 1024.0) }
}

fn percent(v: f32) -> String {
    let v = v * 100.0;
    if v >= 9.95 { format!("{v:.0} %") } else { format!("{v:.1} %") }
}

/// A name for the middle of a sentence.
fn short(name: &str) -> String {
    if name.chars().count() <= 36 { name.into() } else { name.chars().take(34).collect::<String>().trim_end().to_string() + "…" }
}

/// The middle of a path goes first: the disk and the name say the most.
fn shorten(s: &str, room: f32, wide: impl Fn(&str) -> f32) -> String {
    if wide(s) <= room {
        return s.into();
    }
    let c: Vec<char> = s.chars().collect();
    let cut = |keep: usize| {
        let head = keep / 3;
        c[..head].iter().collect::<String>() + "…" + &c[c.len() - (keep - head)..].iter().collect::<String>()
    };
    let (mut lo, mut hi) = (1, c.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if wide(&cut(mid)) <= room { lo = mid } else { hi = mid - 1 }
    }
    cut(lo)
}

// ───── what other threads do ─────

static INBOX: Mutex<VecDeque<Ev>> = Mutex::new(VecDeque::new());
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Nobody sees the numbers: do not count.
static REST: AtomicBool = AtomicBool::new(false);
/// Count once all the same: there are programs without a name yet.
static ONCE: AtomicBool = AtomicBool::new(true);
static COUNTER: OnceLock<std::thread::Thread> = OnceLock::new();

fn send(e: Ev) {
    INBOX.lock().unwrap().push_back(e);
    unsafe {
        let _ = PostMessageW(Some(HWND(WINDOW.load(Relaxed) as _)), WAKE, WPARAM(0), LPARAM(0));
    }
}

/// Count now, not only when it is time again.
fn hurry() {
    if let Some(t) = COUNTER.get() {
        t.unpark();
    }
}

fn count() {
    let _ = COUNTER.set(std::thread::current());
    let (names, todo) = mpsc::channel::<(String, u32)>();
    std::thread::spawn(move || learn(todo));
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
    let (mut load, mut traffic) = (crate::sys::Load::default(), crate::traffic::Traffic::default());
    let (mut was, mut asked) = ((Instant::now(), procs::Shot::new()), HashSet::new());
    let mut round = 0;
    loop {
        if ONCE.swap(false, Relaxed) || !REST.load(Relaxed) {
            let all = crate::memory::raw();
            let now = Instant::now();
            load.read();
            traffic.sample();
            let apps = procs::gather(&was.1, &all, (now - was.0).as_secs_f32(), cores, &procs::hung());
            was = (now, procs::shot(&all));
            // The large ones first: they are at the top.
            let mut new: Vec<&App> = apps.iter().filter(|a| asked.insert(a.exe.clone())).collect();
            new.sort_by_key(|a| std::cmp::Reverse(a.own));
            for a in new {
                let _ = names.send((a.exe.clone(), a.parts[0].id.0));
            }
            let mut m = windows::Win32::System::SystemInformation::MEMORYSTATUSEX { dwLength: size_of::<windows::Win32::System::SystemInformation::MEMORYSTATUSEX>() as u32, ..Default::default() };
            unsafe {
                let _ = windows::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut m);
            }
            send(Ev::Now(Now { apps, cpu: load.cpu, mem: (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys), net: traffic.points.back().copied().unwrap_or_default() }));
            round += 1;
        }
        // The second look comes soon: only then is there any work to tell about.
        std::thread::park_timeout(if round < 2 { Duration::from_millis(350) } else { PACE });
    }
}

/// Names and icons of programs, one after the other.
fn learn(todo: mpsc::Receiver<(String, u32)>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    while let Ok((exe, pid)) = todo.recv() {
        let Some(path) = procs::path(pid) else { continue };
        let told = || unsafe {
            let i: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(path.as_str()), None).ok()?;
            let s = i.GetString(&PKEY_FileDescription).ok()?;
            let text = s.to_string().ok();
            CoTaskMemFree(Some(s.0 as _));
            text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
        };
        let name = crate::memory::known(&exe).map(String::from).or_else(told).unwrap_or_else(|| crate::memory::words(&exe));
        let icon = crate::apps::icon(&path);
        send(Ev::Known(exe, Known { name, path, icon }));
    }
}

fn look_back(range: usize) {
    std::thread::spawn(move || {
        let now = crate::ai::now() / 60;
        let from = past::start(range, now);
        send(Ev::Past(range, from, past::read(&past::folder(), from, now)));
    });
}

fn look_for(path: PathBuf) {
    std::thread::spawn(move || {
        let f = crate::locks::find(&path);
        let all = crate::memory::raw();
        let who = f.who.iter().filter_map(|(pid, n, first)| all.iter().find(|p| p.pid == *pid).map(|p| Holder { id: (p.pid, p.born), exe: p.name.to_lowercase(), files: *n, first: first.first().cloned().unwrap_or_default() })).collect();
        send(Ev::Found(path, f, who));
    });
}

/// What is installed: first the list, then what takes longer, one after the other.
/// `known`: those whose icon and size need not be fetched again.
fn look_for_apps(known: HashSet<String>) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if crate::demo::on() || BUSY.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        let all = remove::list();
        let todo: Vec<_> = all.iter().filter(|p| !known.contains(&p.id)).map(|p| (p.id.clone(), p.face.clone(), p.place.clone(), p.size)).collect();
        send(Ev::Apps(all));
        for (id, face, place, size) in todo {
            // Some name a size that is much too small.
            let size = size.max(place.as_deref().map_or(0, remove::weigh));
            send(Ev::Face(id, face.and_then(|f| crate::apps::icon(&f)), size));
        }
        BUSY.store(false, Relaxed);
    });
}

fn take_away(p: Program) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        let how = remove::remove(&p);
        send(Ev::Gone(p.id, p.name, how));
    });
}

/// The window of Windows that asks for a file; it has its own loop, so it gets its own thread.
fn choose(folder: bool, owner: isize) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let pick = || -> Result<String> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT | if folder { FOS_PICKFOLDERS } else { Default::default() })?;
            d.Show(Some(HWND(owner as _)))?;
            let s = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let text = s.to_string();
            CoTaskMemFree(Some(s.0 as _));
            text.map_err(|_| Error::from(E_FAIL))
        };
        if let Ok(p) = pick() {
            send(Ev::Dropped(p.into()));
        }
    });
}

// ───── the window ─────

struct Window {
    hwnd: HWND,
    gfx: Rc<Gfx>,
    scale: f32,
    layer: Layer,
    page: SpriteVisual,
    page_brush: CompositionColorBrush,
    v: View,
    hits: Vec<(Rect, Hit)>,
    pressed: Option<Hit>,
    /// Programs somebody wanted to remove, id and name, until they are gone.
    waits: Vec<(String, String)>,
    tracking: bool,
    dirty: bool,
    _root: ContainerVisual,
    _target: DesktopWindowTarget,
    _queue: DispatcherQueueController,
}

thread_local! {
    static APP: RefCell<Option<Window>> = const { RefCell::new(None) };
    static EVENTS: RefCell<VecDeque<Ev>> = RefCell::default();
}

unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
    let p = (x as f32 / s, y as f32 / s);
    let mut answer = LRESULT(0);
    let ev = match m {
        // Only the title bar goes; the edges stay, to be pulled.
        WM_NCCALCSIZE if w.0 != 0 => {
            let top = (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0].top;
            DefWindowProcW(h, m, w, l);
            let r = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
            r.top = top;
            if IsZoomed(h).as_bool() {
                let dpi = GetDpiForWindow(h);
                r.top += GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let d = DefWindowProcW(h, m, w, l);
            if d.0 != HTCLIENT as isize {
                return d;
            }
            let mut p = POINT { x, y };
            let _ = ScreenToClient(h, &mut p);
            let (x, y) = (p.x as f32 / s, p.y as f32 / s);
            if !IsZoomed(h).as_bool() && y < 5.0 {
                return LRESULT(HTTOP as isize);
            }
            let free = APP.with(|a| a.try_borrow().is_ok_and(|a| a.as_ref().is_some_and(|a| !a.hits.iter().any(|i| i.0.has(x, y)))));
            return LRESULT(if y < TOP && free { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_GETMINMAXINFO => {
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (LEAST.0 * s) as i32 + 16, y: (LEAST.1 * s) as i32 };
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            return LRESULT(0);
        }
        WAKE => {
            pump();
            return LRESULT(0);
        }
        SHOW_APPS => Ev::ShowApps,
        WM_TIMER => Ev::Quiet,
        WM_SIZE => Ev::Size,
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            Ev::Size
        }
        WM_ACTIVATE => {
            answer = DefWindowProcW(h, m, w, l);
            Ev::Focus(w.0 as u16 != 0)
        }
        WM_SETTINGCHANGE => Ev::Theme,
        WM_CHAR => match char::from_u32(w.0 as u32) {
            Some(c) => Ev::Char(c),
            None => return LRESULT(0),
        },
        WM_KEYDOWN => Ev::Key(VIRTUAL_KEY(w.0 as u16), GetKeyState(VK_CONTROL.0 as i32) < 0),
        WM_LBUTTONDOWN => Ev::Down(p.0, p.1),
        WM_LBUTTONDBLCLK => Ev::Twice(p.0, p.1),
        WM_LBUTTONUP => Ev::Up(p.0, p.1),
        WM_RBUTTONUP => Ev::Menu(p.0, p.1),
        WM_MOUSEMOVE => Ev::Move(p.0, p.1),
        WM_MOUSELEAVE => Ev::Leave,
        WM_MOUSEWHEEL => Ev::Wheel((w.0 >> 16) as i16 as f32 / 120.0),
        WM_DROPFILES => {
            let d = HDROP(w.0 as _);
            let mut buf = vec![0u16; DragQueryFileW(d, 0, None) as usize + 1];
            let n = DragQueryFileW(d, 0, Some(&mut buf)) as usize;
            DragFinish(d);
            Ev::Dropped(String::from_utf16_lossy(&buf[..n]).into())
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => return DefWindowProcW(h, m, w, l),
    };
    EVENTS.with(|q| q.borrow_mut().push_back(ev));
    pump();
    answer
}

/// Handles what has come in; what arrives during that waits for its turn.
fn pump() {
    APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return };
        let Some(w) = a.as_mut() else { return };
        loop {
            let next = EVENTS.with(|q| q.borrow_mut().pop_front()).or_else(|| INBOX.lock().unwrap().pop_front());
            match next {
                Some(e) => w.event(e),
                None => break,
            }
        }
        w.paint();
    });
}

impl Window {
    fn new() -> Result<Window> {
        unsafe {
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
            crate::files::allow_dark(None);
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            let hwnd = CreateWindowExW(Default::default(), CLASS, &HSTRING::from(NAME), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 900, 640, None, None, Some(module), None)?;
            crate::files::allow_dark(Some(hwnd));
            if let Ok(s) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
                let _ = s.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(ID));
            }
            DragAcceptFiles(hwnd, true);
            WINDOW.store(hwnd.0 as isize, Relaxed);
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let _ = SetWindowPos(hwnd, None, 0, 0, (900.0 * scale) as i32, (640.0 * scale) as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED);
            let gfx = Gfx::new()?;
            let c = &gfx.compositor;
            let target = gfx.target(hwnd)?;
            let root = c.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let (page, page_brush) = (c.CreateSpriteVisual()?, c.CreateColorBrush()?);
            page.SetBrush(&page_brush)?;
            let layer = Layer::new(&gfx)?;
            root.Children()?.InsertAtTop(&page)?;
            root.Children()?.InsertAtTop(&layer.visual)?;
            let mut w = Window { hwnd, gfx, scale, layer, page, page_brush, v: View::new(true), hits: vec![], pressed: None, waits: vec![], tracking: false, dirty: true, _root: root, _target: target, _queue: queue };
            w.read_theme();
            w.fit();
            Ok(w)
        }
    }

    fn read_theme(&mut self) {
        let dark = registry(PERSONAL, w!("AppsUseLightTheme")) != Some(1);
        let c = Config::load();
        self.v.dark = dark;
        self.v.theme = Theme::new(dark, true, crate::views::accent(c.accent, c.tone));
        self.v.remember = c.remember;
        let _ = self.page_brush.SetColor(self.v.page().ui());
        let on = BOOL(dark as i32);
        unsafe {
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4);
        }
        self.dirty = true;
    }

    fn client(&self) -> (f32, f32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right as f32 / self.scale, r.bottom as f32 / self.scale)
    }

    fn fit(&mut self) {
        self.scale = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0;
        self.rest();
        let (w, h) = self.client();
        if w < 1.0 || h < 1.0 {
            return;
        }
        let _ = self.page.SetSize(windows_numerics::Vector2 { X: w * self.scale, Y: h * self.scale });
        self.v.keep_scroll(w, h);
        self.dirty = true;
    }

    /// Counts only while somebody can see it.
    fn rest(&self) {
        let rest = self.v.tab != Tab::Processes || unsafe { IsIconic(self.hwnd) }.as_bool() || crate::demo::on();
        if REST.swap(rest, Relaxed) && !rest {
            hurry();
        }
    }

    fn say(&mut self, text: String) {
        self.v.note = Some(text);
        unsafe { SetTimer(Some(self.hwnd), NOTE, 5000, None) };
        self.dirty = true;
    }

    fn go(&mut self, tab: Tab) {
        let new = self.v.tab != tab;
        self.v.tab = tab;
        self.v.typing &= tab != Tab::Files;
        if new {
            self.v.scroll = 0.0;
            self.rest();
        }
        if tab == Tab::History {
            self.v.remember = Config::load().remember;
            self.range(self.v.range);
        } else {
            // Thirty days need not stay in memory.
            self.v.past = None;
            self.v.sum = Sum::default();
        }
        if tab == Tab::Apps {
            self.v.apps_again();
            self.look_for_apps();
        }
    }

    fn range(&mut self, i: usize) {
        (self.v.range, self.v.bar, self.v.scroll) = (i, None, 0.0);
        if !crate::demo::on() {
            look_back(i);
        }
    }

    fn look_at(&mut self, path: PathBuf) {
        self.go(Tab::Files);
        self.v.scroll = 0.0;
        self.v.found = None;
        self.v.file = Some(path.clone());
        look_for(path);
    }

    fn ask(&mut self, exe: String, title: String, all: Vec<Id>) {
        if let Some(why) = procs::never(&exe) {
            return self.say(why.into());
        }
        let gentle = !procs::windows_of(&all).is_empty();
        self.v.ask = Some(Ask { exe, title, all, gentle });
    }

    fn ask_picked(&mut self) {
        let Some(i) = self.v.picked() else { return };
        let (a, part) = self.v.lines[i];
        let app = &self.v.now.apps[a];
        let name = self.v.name(&app.exe);
        let (title, all) = match part {
            None => (name, app.parts.iter().map(|p| p.id).collect()),
            Some(p) => (format!("process {} of {name}", app.parts[p].id.0), vec![app.parts[p].id]),
        };
        self.ask(app.exe.clone(), title, all);
    }

    fn search_again(&mut self) {
        self.v.scroll = 0.0;
        match self.v.tab {
            Tab::History => self.v.sum_again(),
            Tab::Apps => self.v.apps_again(),
            _ => self.v.sort_again(),
        }
    }

    fn act(&mut self, h: Hit) {
        self.dirty = true;
        match h {
            Hit::Close => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Minimise => {
                if !crate::genie::ask(self.hwnd) {
                    crate::genie::minimise(self.hwnd);
                }
            }
            Hit::Zoom => unsafe {
                let _ = ShowWindowAsync(self.hwnd, if IsZoomed(self.hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::Tab(t) => {
                self.go(t);
                self.v.sort_again();
            }
            Hit::End => self.ask_picked(),
            Hit::Search => self.v.typing = true,
            Hit::Clear => {
                self.v.query.clear();
                self.v.typing = false;
                self.search_again();
            }
            Hit::Sort(c) => {
                self.v.sort = if self.v.sort.0 == c { (c, !self.v.sort.1) } else { (c, true) };
                self.v.scroll = 0.0;
                self.v.sort_again();
            }
            Hit::Fold(i) => {
                if let Some(l) = self.v.lines.get(i) {
                    let exe = self.v.now.apps[l.0].exe.clone();
                    if !self.v.open.remove(&exe) {
                        self.v.open.insert(exe);
                    }
                    self.v.sort_again();
                }
            }
            Hit::Range(i) => self.range(i),
            Hit::Bar(i) => {
                self.v.bar = if self.v.bar == Some(i) { None } else { Some(i) };
                self.v.scroll = 0.0;
                self.v.sum_again();
            }
            Hit::Choose(folder) => choose(folder, self.hwnd.0 as isize),
            Hit::Again => {
                if let Some(p) = self.v.file.clone() {
                    self.look_at(p);
                }
            }
            Hit::EndHolder(i) => {
                if let Some((exe, id)) = self.v.found.as_ref().and_then(|f| f.1.get(i)).map(|h| (h.exe.clone(), h.id)) {
                    self.ask(exe.clone(), self.v.name(&exe), vec![id]);
                }
            }
            Hit::Only(on) => {
                (self.v.only, self.v.scroll) = (on, 0.0);
                self.v.apps_again();
            }
            Hit::Order(o) => {
                (self.v.order, self.v.scroll) = (o, 0.0);
                self.v.apps_again();
            }
            Hit::Remove(i) => {
                if self.v.busy.is_some() {
                    return self.say("One after the other: something is being removed.".into());
                }
                let p = self.v.shown.get(i).and_then(|i| self.v.apps.as_ref()?.get(*i)).cloned();
                self.v.away = p.filter(|p| p.verdict != Verdict::Keep);
            }
            Hit::Away => {
                if let Some(p) = self.v.away.take() {
                    self.v.busy = Some(p.id.clone());
                    self.waits.retain(|w| w.0 != p.id);
                    self.waits.push((p.id.clone(), p.name.clone()));
                    take_away(p);
                }
            }
            Hit::Cancel => (self.v.ask, self.v.away) = (None, None),
            Hit::Quit => {
                if let Some(a) = self.v.ask.take() {
                    for w in procs::windows_of(&a.all) {
                        unsafe {
                            let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    self.look_soon();
                }
            }
            Hit::Force => {
                if let Some(a) = self.v.ask.take() {
                    std::thread::spawn(move || send(Ev::Ended(a.all.into_iter().map(procs::end).collect())));
                }
            }
            Hit::Row(_) | Hit::Nothing => {}
        }
        let (w, h) = self.client();
        self.v.keep_scroll(w, h);
    }

    fn look_for_apps(&self) {
        look_for_apps(self.v.apps.iter().flatten().filter(|p| p.size > 0 && (p.icon.is_some() || p.face.is_none())).map(|p| p.id.clone()).collect());
    }

    /// It is really gone.
    fn gone(&mut self, id: String, name: String) {
        self.waits.retain(|w| w.0 != id);
        remove::remember(&id, &name);
        if let Some(all) = &mut self.v.apps {
            all.retain(|p| p.id != id);
        }
        self.v.apps_again();
        self.say(format!("{} is removed.", short(&name)));
    }

    /// Something ended or will: the lists are old in a moment.
    fn look_soon(&mut self) {
        let file = self.v.file.clone().filter(|_| self.v.tab == Tab::Files);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            hurry();
            if let Some(f) = file {
                look_for(f);
            }
        });
    }

    fn under(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| h.1)
    }

    fn choose_row(&mut self, x: f32, y: f32) -> bool {
        match self.under(x, y) {
            Some(Hit::Row(i)) if i < self.v.lines.len() => {
                self.v.pick = Some(self.v.pick_of(self.v.lines[i]));
                self.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// The menu of a line.
    fn menu(&mut self) {
        let Some(i) = self.v.picked() else { return };
        let (exe, one) = (self.v.now.apps[self.v.lines[i].0].exe.clone(), self.v.lines[i].1.is_some());
        let path = self.v.known.get(&exe).map(|k| k.path.clone());
        self.paint();
        let what = unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(m, MF_STRING, 1, w!("Quit…\tDel"));
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(m, if path.is_some() { MF_STRING } else { MF_STRING | MF_GRAYED }, 2, w!("Show the File"));
            let _ = AppendMenuW(m, if path.is_some() { MF_STRING } else { MF_STRING | MF_GRAYED }, 3, w!("Copy the Path"));
            if !one {
                let _ = AppendMenuW(m, MF_STRING, 4, w!("Search the Web for It"));
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, self.hwnd, None).0;
            let _ = DestroyMenu(m);
            r
        };
        match (what, path) {
            (1, _) => self.ask_picked(),
            (2, Some(p)) => drop(crate::apps::run("explorer.exe", &format!("/select,\"{p}\""), false)),
            (3, Some(p)) => crate::app::copy(self.hwnd, &p),
            // Only the name of the file goes out, and only because somebody chose this line.
            (4, _) => drop(crate::apps::run(&format!("{}{}", Config::load().search_url, exe.replace(' ', "+").replace('&', "%26")), "", false)),
            _ => {}
        }
        self.dirty = true;
    }

    fn event(&mut self, e: Ev) {
        let (w, h) = self.client();
        match e {
            Ev::Move(x, y) => {
                if !self.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    self.tracking = unsafe { TrackMouseEvent(&mut t) }.is_ok();
                }
                // Lines do not light up, so nothing has to be drawn for them.
                let to = self.under(x, y).filter(|h| !matches!(h, Hit::Row(_) | Hit::Nothing));
                self.dirty |= to != self.v.hover;
                self.v.hover = to;
            }
            Ev::Leave => {
                self.tracking = false;
                self.dirty |= self.v.hover.take().is_some();
            }
            Ev::Down(x, y) => {
                self.pressed = self.under(x, y);
                self.choose_row(x, y);
            }
            Ev::Twice(x, y) => match self.under(x, y) {
                Some(Hit::Row(i)) if self.v.lines.get(i).is_some_and(|l| l.1.is_none() && self.v.now.apps[l.0].parts.len() > 1) => self.act(Hit::Fold(i)),
                h => self.pressed = h,
            },
            Ev::Up(x, y) => {
                if let Some(h) = self.pressed.take().filter(|p| self.under(x, y).as_ref() == Some(p)) {
                    self.act(h);
                }
            }
            Ev::Menu(x, y) => {
                if self.choose_row(x, y) {
                    self.menu();
                }
            }
            Ev::Wheel(d) => {
                if self.v.ask.is_none() && self.v.away.is_none() {
                    self.v.scroll -= d * ROW * 3.0;
                    self.v.keep_scroll(w, h);
                    self.dirty = true;
                }
            }
            Ev::Key(k, ctrl) => self.key(k, ctrl),
            Ev::Char(c) => {
                if self.v.ask.is_some() || self.v.away.is_some() || self.v.tab == Tab::Files || (c.is_control() && c != '\u{8}') || (!self.v.typing && c == ' ') {
                    return;
                }
                // Typing anywhere is searching.
                self.v.typing = true;
                match c {
                    '\u{8}' => drop(self.v.query.pop()),
                    c => self.v.query.push(c),
                }
                self.search_again();
                self.dirty = true;
            }
            Ev::Size => self.fit(),
            Ev::Focus(on) => {
                self.v.active = on;
                // An uninstaller may have ended meanwhile.
                if on && self.v.tab == Tab::Apps && self.v.apps.is_some() {
                    self.look_for_apps();
                }
                self.dirty = true;
            }
            Ev::Theme => self.read_theme(),
            Ev::ShowApps => self.go(Tab::Apps),
            Ev::Apps(mut all) => {
                // What was learnt before stays until it is learnt again.
                for p in &mut all {
                    if let Some(old) = self.v.apps.iter().flatten().find(|o| o.id == p.id) {
                        (p.icon, p.size) = (old.icon.clone(), old.size);
                    }
                }
                // Somebody finished an uninstaller after Glide stopped waiting.
                let gone: Vec<_> = self.waits.iter().filter(|w| self.v.busy.as_ref() != Some(&w.0) && !all.iter().any(|p| p.id == w.0)).cloned().collect();
                self.v.apps = Some(all);
                for (id, name) in gone {
                    self.gone(id, name);
                }
                self.v.apps_again();
                self.v.keep_scroll(w, h);
                self.pressed.take_if(|p| matches!(p, Hit::Remove(_)));
                self.dirty = true;
            }
            Ev::Face(id, icon, size) => {
                if let Some(p) = self.v.apps.iter_mut().flatten().find(|p| p.id == id) {
                    // Lines may only move when they are in the order of their size.
                    let moves = p.size != size && self.v.order == Order::Size;
                    (p.icon, p.size) = (icon.or(p.icon.take()), size);
                    if moves {
                        self.v.apps_again();
                        self.pressed.take_if(|p| matches!(p, Hit::Remove(_)));
                    }
                    self.dirty |= self.v.tab == Tab::Apps;
                }
            }
            Ev::Gone(id, name, how) => {
                self.v.busy = None;
                self.dirty = true;
                match how {
                    Gone::Removed => self.gone(id, name),
                    // It stays among those that are waited for.
                    Gone::Still => self.say(format!("{} is still there. If its uninstaller is open, go on there.", short(&name))),
                    Gone::Refused => {
                        self.waits.retain(|w| w.0 != id);
                        self.say("Nothing was removed: Windows did not get your Yes.".into());
                    }
                    Gone::Failed(why) => {
                        self.waits.retain(|w| w.0 != id);
                        self.say(format!("{} was not removed. {}", short(&name), why.trim()));
                    }
                }
                self.look_for_apps();
            }
            Ev::Dropped(p) => self.look_at(p),
            Ev::Quiet => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), NOTE);
                }
                self.v.note = None;
                self.dirty = true;
            }
            Ev::Now(n) => {
                self.v.points.push_back((n.cpu, n.mem.0 as f32 / n.mem.1.max(1) as f32));
                if self.v.points.len() > POINTS {
                    self.v.points.pop_front();
                }
                self.v.now = n;
                self.v.sort_again();
                self.v.keep_scroll(w, h);
                // A line under the finger may be another one now.
                self.pressed.take_if(|p| matches!(p, Hit::Fold(_)));
                self.dirty |= self.v.tab == Tab::Processes;
            }
            Ev::Known(exe, k) => {
                self.v.known.insert(exe, k);
                self.dirty = true;
            }
            Ev::Past(range, from, all) => {
                if self.v.tab == Tab::History && self.v.range == range {
                    (self.v.from, self.v.past) = (from, Some(all));
                    self.v.sum_again();
                    self.dirty = true;
                }
            }
            Ev::Found(path, f, who) => {
                if self.v.file.as_ref() == Some(&path) {
                    if who.iter().any(|h| !self.v.known.contains_key(&h.exe)) {
                        ONCE.store(true, Relaxed);
                        hurry();
                    }
                    self.v.found = Some((f, who));
                    self.v.keep_scroll(w, h);
                    self.dirty = true;
                }
            }
            Ev::Ended(all) => {
                if all.contains(&Ended::Denied) {
                    self.say("Windows did not allow that. It belongs to Windows or to an administrator.".into());
                }
                self.look_soon();
            }
        }
    }

    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) {
        let (w, h) = self.client();
        self.dirty = true;
        if self.v.away.is_some() {
            // Enter does nothing here: it has to be meant.
            return if k == VK_ESCAPE { self.act(Hit::Cancel) };
        }
        if self.v.ask.is_some() {
            let gentle = self.v.ask.as_ref().is_some_and(|a| a.gentle);
            return match k {
                VK_ESCAPE => self.act(Hit::Cancel),
                // Enter never does the hard one.
                VK_RETURN if gentle => self.act(Hit::Quit),
                _ => {}
            };
        }
        let step = |v: &View, d: isize| {
            let last = v.lines.len().checked_sub(1)?;
            Some(v.picked().map_or(0, |i| (i as isize + d).clamp(0, last as isize) as usize))
        };
        let page = ((self.v.list(w, h).0.h / ROW) as isize - 1).max(1);
        match (k, ctrl) {
            (VK_W, true) => self.act(Hit::Close),
            (VK_F, true) => self.act(Hit::Search),
            (VK_1, true) => self.act(Hit::Tab(Tab::Processes)),
            (VK_2, true) => self.act(Hit::Tab(Tab::History)),
            (VK_3, true) => self.act(Hit::Tab(Tab::Files)),
            (VK_4, true) => self.act(Hit::Tab(Tab::Apps)),
            (VK_ESCAPE, _) => self.act(Hit::Clear),
            (VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END, _) if self.v.tab == Tab::Apps => {
                let r = self.v.list(w, h).0.h;
                self.v.scroll += match k {
                    VK_UP => -HOLDER,
                    VK_DOWN => HOLDER,
                    VK_PRIOR => HOLDER - r,
                    VK_NEXT => r - HOLDER,
                    VK_HOME => -1e9,
                    _ => 1e9,
                };
                self.v.keep_scroll(w, h);
            }
            (VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END, _) if self.v.tab == Tab::Processes => {
                let d = match k {
                    VK_UP => -1,
                    VK_DOWN => 1,
                    VK_PRIOR => -page,
                    VK_NEXT => page,
                    VK_HOME => isize::MIN / 2,
                    _ => isize::MAX / 2,
                };
                if let Some(i) = step(&self.v, d) {
                    self.v.pick = Some(self.v.pick_of(self.v.lines[i]));
                    self.v.see(i, w, h);
                }
            }
            (VK_LEFT | VK_RIGHT, _) if self.v.tab == Tab::Processes => {
                if let Some(i) = self.v.picked().filter(|i| self.v.lines[*i].1.is_none()) {
                    let open = self.v.open.contains(&self.v.now.apps[self.v.lines[i].0].exe);
                    if open == (k == VK_LEFT) {
                        self.act(Hit::Fold(i));
                    }
                }
            }
            (VK_DELETE, _) if self.v.tab == Tab::Processes => self.ask_picked(),
            _ => {}
        }
    }

    fn paint(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let (w, h) = self.client();
        if w < 1.0 || h < 1.0 {
            return;
        }
        let mut hits = vec![];
        let (v, gfx) = (&self.v, self.gfx.clone());
        let _ = self.layer.paint(&gfx, (w, h), self.scale, |p| v.draw(p, w, h, &mut hits));
        self.hits = hits;
    }
}

/// Opens it, or brings the one that is open to the front. If all fails, the one of Windows comes.
pub fn call() {
    open(false);
}

/// The same, with the programs that can be removed.
pub fn call_apps() {
    open(true);
}

fn open(apps: bool) {
    std::thread::spawn(move || unsafe {
        if !crate::rules::testing() {
            if let Ok(h) = FindWindowW(CLASS, None) {
                if !IsHungAppWindow(h).as_bool() {
                    if apps {
                        let _ = PostMessageW(Some(h), SHOW_APPS, WPARAM(0), LPARAM(0));
                    }
                    return crate::app::to_front(h);
                }
            }
        }
        use std::os::windows::process::CommandExt;
        // Before all others: it is for the moment when the computer is busy.
        const HIGH: u32 = 0x80;
        let ours = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--tasks").args(apps.then_some(APPS)).creation_flags(HIGH).spawn());
        if ours.is_err() {
            crate::apps::run(if apps { "ms-settings:appsfeatures" } else { "taskmgr.exe" }, "", false);
        }
    });
}

/// `path`: a file or folder to look after at once.
pub fn main(path: Option<&str>) {
    unsafe {
        use windows::Win32::System::Threading::*;
        let _ = SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Glide.Tasks"));
        let mut w = match Window::new() {
            Ok(w) => w,
            Err(_) => {
                crate::apps::run("taskmgr.exe", "", false);
                return;
            }
        };
        let h = w.hwnd;
        if crate::demo::on() {
            let dark = w.v.dark;
            w.v = invented(dark);
        }
        let tab = std::env::var("GLIDE_TAB").ok().and_then(|t| TABS.get(t.parse::<usize>().ok()?).map(|t| t.0));
        match path {
            Some(APPS) => w.go(Tab::Apps),
            Some(p) => w.look_at(p.into()),
            None => w.go(tab.unwrap_or(Tab::Processes)),
        }
        w.rest();
        w.paint();
        APP.with(|a| *a.borrow_mut() = Some(w));
        // Nothing of this computer gets into pictures.
        if !crate::demo::on() {
            std::thread::spawn(count);
        }
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        crate::app::to_front(h);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // Taken apart by the end of the process, as in `files.rs`.
        std::mem::forget(APP.with(|a| a.borrow_mut().take()));
    }
}

// ───── made up, for pictures ─────

pub fn invented(dark: bool) -> View {
    let mut v = View::new(dark);
    let all: [(&str, &str, f32, u64, f32, usize); 14] = [
        ("browser.exe", "Browser", 0.083, 2310, 1.4e6, 14),
        ("video.exe", "Video Calls", 0.061, 612, 3.1e6, 5),
        ("code.exe", "Visual Studio Code", 0.024, 1480, 2.2e5, 11),
        ("dwm.exe", "Windows on the screen", 0.018, 143, 0.0, 1),
        ("music.exe", "Music Player", 0.009, 288, 9.0e4, 4),
        ("photos.exe", "Photos", 0.004, 356, 0.0, 1),
        ("svchost.exe", "Windows services", 0.003, 734, 4.1e4, 78),
        ("backup.exe", "Cloud Backup", 0.002, 97, 7.9e5, 2),
        ("mail.exe", "Mail", 0.001, 204, 1.0e3, 3),
        ("glide.exe", "Glide", 0.001, 48, 0.0, 3),
        ("notes.exe", "Notes", 0.0, 61, 0.0, 1),
        ("updater.exe", "Old Updater with a name that is much too long for a list like this one here", 0.0, 22, 0.0, 1),
        ("weather.exe", "Weather", 0.0, 74, 0.0, 1),
        ("calculator.exe", "Calculator", 0.0, 31, 0.0, 1),
    ];
    for (i, (exe, name, cpu, mb, data, n)) in all.into_iter().enumerate() {
        let part = |k: usize| {
            let share = if n == 1 { 1.0 } else if k == 0 { 0.5 } else { 0.5 / (n - 1) as f32 };
            procs::Part { id: (1000 + 137 * i as u32 + 4 * k as u32, 1), cpu: cpu * share, own: ((mb << 20) as f32 * share) as u64, data: data * share, hung: exe == "photos.exe" }
        };
        v.now.apps.push(App { exe: exe.into(), cpu, own: mb << 20, data, parts: (0..n).map(part).collect() });
        let c = [40 + 13 * i as u8, 230 - 14 * i as u8, 90 + 55 * (i as u8 % 3), 255];
        let icon = (i % 5 != 3).then(|| Image { w: 32, h: 32, px: std::sync::Arc::new(c.repeat(32 * 32)), shape: Shape::Full });
        v.known.insert(exe.into(), Known { name: name.into(), path: String::new(), icon });
    }
    (v.now.cpu, v.now.mem, v.now.net) = (0.21, (13 << 30, 32 << 30), (2.4e6, 3.1e5));
    v.points = (0..POINTS).map(|i| (0.08 + crate::demo::point(i).0 / 1.6e7, 0.38 + 0.04 * (i as f32 / 9.0).sin())).collect();
    (v.from, v.range) = (past::start(1, crate::ai::now() / 60), 1);
    let past = (0..96i64).filter(|i| !(36..58).contains(i)).map(|i| {
        let busy = 0.06 + crate::demo::point(i as usize).0 / 1.4e7;
        let apps = all.iter().enumerate().map(|(k, a)| past::Used { exe: a.0.into(), cpu: busy * a.2 * 5.0 * (0.6 + 0.4 * ((i as f32 + k as f32 * 7.0) / 6.0).sin()), mb: a.3 as u32, kb: (a.4 / 40.0) as u32 }).collect();
        Minute { at: v.from + i * 15, cpu: busy, mem: 0.36 + 0.1 * (i as f32 / 20.0).sin(), apps }
    });
    v.past = Some(past.collect());
    let apps: [(&str, &str, u64, Option<i64>, Verdict, &str, bool); 9] = [
        ("Copilot", "Microsoft Corporation", 1900, Some(0), Verdict::Safe, "The AI chat of Microsoft.", true),
        ("Browser", "Somebody", 380, Some(-1), Verdict::Yours, "", true),
        ("Film Studio 2026 with a name that is much too long for a list like this one, Professional Edition", "Example Films", 48_200, Some(130), Verdict::Yours, "", false),
        ("Graphics Driver 610.78", "Example Graphics", 1300, None, Verdict::Keep, "For the parts of this computer: sound, graphics, keys, fans.", false),
        ("Microsoft Solitaire Collection", "Microsoft", 210, None, Verdict::Safe, "Card games with adverts.", false),
        ("Microsoft Store", "Microsoft", 113, Some(12), Verdict::Keep, "Without it no app could be had again.", false),
        ("News", "Microsoft", 1, None, Verdict::Safe, "News from Microsoft.", false),
        ("Notes", "Microsoft", 1, Some(140), Verdict::Yours, "Notes. What you wrote may be lost with it.", false),
        ("Python 3.12.10 (64-bit)", "Python Software Foundation", 163, None, Verdict::Yours, "Other programs may use it.", false),
    ];
    let apps = apps.into_iter().enumerate().map(|(i, (name, by, mb, days, verdict, about, runs))| {
        let c = [200 - 17 * i as u8, 60 + 20 * i as u8, 90 + 55 * (i as u8 % 3), 255];
        let way = if i % 2 == 0 && verdict == Verdict::Safe && i > 0 { Way::Store(name.into()) } else { Way::Program { line: String::new(), machine: true } };
        // A fixed day: the pictures are compared.
        Program { id: name.into(), name: name.into(), by: by.into(), size: mb * 1_000_000, used: days.filter(|d| *d >= 0).map(|d| 1_798_000_000 - d * 86_400), runs, way, verdict, about, back: name == "News", icon: (i % 4 != 3).then(|| Image { w: 32, h: 32, px: std::sync::Arc::new(c.repeat(32 * 32)), shape: Shape::Full }), place: None, face: None }
    });
    v.apps = Some(apps.collect());
    v.apps_again();
    v.sort_again();
    v.sum_again();
    v
}

/// Every state of the window for the test with pictures.
#[cfg(test)]
pub fn pictures(dark: bool) -> Vec<(&'static str, (f32, f32), View)> {
    let make = |f: fn(&mut View)| {
        let mut v = invented(dark);
        f(&mut v);
        v
    };
    let holders = |v: &mut View, n: usize| {
        let all = [("code.exe", 41, r"C:\Demo\website\node_modules\a very long name of a folder\another long name of a folder\index.js"), ("browser.exe", 1, r"C:\Demo\website\report.pdf"), ("svchost.exe", 2, r"C:\Demo\website")];
        v.tab = Tab::Files;
        v.file = Some(r"C:\Demo\website".into());
        v.found = Some((Found { looked: 900, ..Default::default() }, all[..n].iter().enumerate().map(|(i, a)| Holder { id: (i as u32, 1), exe: a.0.into(), files: a.1, first: a.2.into() }).collect()));
    };
    let size = (900.0, 640.0);
    let mut out = vec![
        ("tasks", size, make(|_| {})),
        ("tasks-small", LEAST, make(|v| {
            v.open.insert("browser.exe".into());
            v.sort = (Col::Memory, true);
            v.sort_again();
            v.pick = Some(v.pick_of(v.lines[2]));
            v.scroll = 10.0;
        })),
        ("tasks-picked", size, make(|v| {
            (v.query, v.typing, v.sort) = ("o".into(), true, (Col::Name, true));
            v.sort_again();
            v.pick = Some(Pick::App("photos.exe".into()));
        })),
        ("tasks-nothing", size, make(|v| {
            v.query = "zzz".into();
            v.sort_again();
            v.note = Some("Windows did not allow that. It belongs to Windows or to an administrator.".into());
        })),
        ("tasks-ask", size, make(|v| v.ask = Some(Ask { exe: "browser.exe".into(), title: "Browser".into(), all: vec![(1, 1); 128], gentle: true }))),
        ("tasks-ask-explorer", size, make(|v| v.ask = Some(Ask { exe: "explorer.exe".into(), title: "Explorer".into(), all: vec![(1, 1); 12], gentle: true }))),
        ("tasks-ask-hard", size, make(|v| v.ask = Some(Ask { exe: "mail.exe".into(), title: "process 2108 of Mail".into(), all: vec![(1, 1)], gentle: false }))),
        ("tasks-history", size, make(|v| v.tab = Tab::History)),
        ("tasks-history-moment", LEAST, make(|v| {
            (v.tab, v.bar) = (Tab::History, Some(20));
            v.sum_again();
        })),
        ("tasks-history-empty", size, make(|v| {
            (v.tab, v.past) = (Tab::History, Some(vec![]));
            v.sum_again();
        })),
        ("tasks-drop", size, make(|v| v.tab = Tab::Files)),
        ("tasks-apps", size, make(|v| v.tab = Tab::Apps)),
        ("tasks-apps-safe", LEAST, make(|v| {
            (v.tab, v.only, v.busy) = (Tab::Apps, true, Some("Copilot".into()));
            v.apps_again();
        })),
        ("tasks-apps-size", LEAST, make(|v| {
            (v.tab, v.order, v.scroll) = (Tab::Apps, Order::Size, 30.0);
            v.apps_again();
        })),
        ("tasks-apps-none", size, make(|v| {
            (v.tab, v.query) = (Tab::Apps, "zzz".into());
            v.apps_again();
        })),
        ("tasks-remove", size, make(|v| {
            v.tab = Tab::Apps;
            // Everything at once: the most lines there can be.
            v.away = v.apps.as_ref().unwrap().iter().find(|p| p.name == "Notes").cloned().map(|p| Program { runs: true, ..p });
        })),
        ("tasks-remove-store", size, make(|v| {
            v.tab = Tab::Apps;
            v.away = v.apps.as_ref().unwrap().iter().find(|p| p.name == "News").cloned();
        })),
    ];
    for (name, n) in [("tasks-files", 3), ("tasks-files-free", 0)] {
        let mut v = invented(dark);
        holders(&mut v, n);
        out.push((name, size, v));
    }
    out
}

/// What the test paints, and that all that can be clicked is inside.
#[cfg(test)]
pub fn picture(p: &Painter, v: &View, (w, h): (f32, f32)) {
    let mut hits = vec![];
    p.fill(rect(0.0, 0.0, w, h), 0.0, v.page());
    v.draw(p, w, h, &mut hits);
    for (r, a) in &hits {
        assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= w + 0.5 && r.bottom() <= h + 0.5 && r.w > 0.0 && r.h > 0.0, "{a:?} lies outside: {r:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_long_path_keeps_its_ends() {
        let wide = |s: &str| s.chars().count() as f32;
        assert_eq!(shorten("C:\\a.txt", 20.0, wide), "C:\\a.txt");
        let s = shorten("C:\\some folder\\another folder\\file.txt", 20.0, wide);
        assert!(s.starts_with("C:\\") && s.contains('…') && s.ends_with("file.txt") && wide(&s) == 20.0, "{s}");
        assert!(wide(&shorten("abcdefgh", 0.0, wide)) <= 2.0);
    }
    #[test]
    fn the_choice_stays_with_its_program() {
        let mut v = invented(true);
        v.pick = Some(Pick::App("mail.exe".into()));
        let before = v.picked().unwrap();
        // It works hard now and goes up; the choice goes along.
        v.now.apps.iter_mut().find(|a| a.exe == "mail.exe").unwrap().cpu = 0.9;
        v.sort_again();
        assert!(before > 0 && v.picked() == Some(0));
        // It is gone: nothing is chosen, not the one that is there now.
        v.now.apps.retain(|a| a.exe != "mail.exe");
        v.sort_again();
        assert_eq!(v.picked(), None);
    }
    #[test]
    fn installed_programs_are_found_and_sorted() {
        let mut v = invented(true);
        let first = |v: &View| v.apps.as_ref().unwrap()[v.shown[0]].name.clone();
        assert_eq!((v.shown.len(), first(&v)), (9, "Browser".into()));
        v.order = Order::Size;
        v.apps_again();
        assert!(first(&v).starts_with("Film Studio"));
        v.order = Order::Used;
        v.apps_again();
        // What runs is not unused, whatever Windows wrote down.
        assert_eq!(first(&v), "Notes");
        assert!(v.shown[7..].iter().all(|i| v.apps.as_ref().unwrap()[*i].runs));
        v.only = true;
        v.apps_again();
        assert!(v.shown.len() == 3 && v.shown.iter().all(|i| v.apps.as_ref().unwrap()[*i].verdict == Verdict::Safe));
        v.query = "adverts".into();
        v.apps_again();
        assert_eq!(first(&v), "Microsoft Solitaire Collection");
    }
    #[test]
    fn the_list_stays_in_its_place() {
        let mut v = invented(true);
        v.scroll = 9999.0;
        v.keep_scroll(900.0, 300.0);
        let (r, all) = v.list(900.0, 300.0);
        assert!((v.scroll - (all + 8.0 - r.h)).abs() < 0.01);
        v.keep_scroll(900.0, 2000.0);
        assert_eq!(v.scroll, 0.0);
        v.see(13, 900.0, 300.0);
        assert!(13.0 * ROW + ROW - v.scroll <= v.list(900.0, 300.0).0.h);
        v.see(0, 900.0, 300.0);
        assert_eq!(v.scroll, 0.0);
    }
}
