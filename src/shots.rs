//! Regression test with pictures: every panel is painted into memory with invented data and
//! compared with the picture in `tests/pictures` that somebody looked at and found right.
//!
//! Fonts and the way a time is written differ from one computer to the next, so this is not part
//! of a plain `cargo test`. `tools\check.ps1` runs it; `tools\check.ps1 -Accept` keeps the new ones.
use crate::app::{self, draw, Group, Panel, Shot, State, Toast, DOCK, ISLAND, MENU, PANEL, PREVIEW};
use crate::apps::{Entry, Image, Shape, Win};
use crate::config::Config;
use crate::gfx::{rect, Gfx, Rgba};
use crate::spring::Spring;
use crate::sys::Battery;
use crate::views::{self, Theme, Ui, BAR};
use crate::{ai, demo, memory, menus, notify, stack, todo, widgets};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::*;

/// Monday, 28 December 2026, 10:00.
const NOW: i64 = 1_798_452_000;
/// So much may a colour differ, and in so many pixels: nobody would see it.
const COLOUR: u8 = 12;
const PIXELS: usize = 6;

type Picture = (u32, u32, Vec<u8>);

fn invented(dark: bool) -> State {
    let mut s = State::empty(Config { glass: views::LIQUID, ..Config::default() });
    let names = ["Files", "Terminal", "Browser", "Settings", "Calculator", "Notes", "Paint", "Photos", "Clock", "Camera", "Mail", "Music"];
    s.dark = dark;
    s.entries = names.iter().map(|n| Entry { name: n.to_string(), id: n.to_string(), exe: String::new() }).collect();
    for (i, n) in names.iter().enumerate() {
        let c = [40 + 17 * i as u8, 230 - 15 * i as u8, 90 + 60 * (i as u8 % 3), 255];
        // The last one has no picture.
        s.icons.insert(n.to_string(), (i + 1 < names.len()).then(|| Image { w: 32, h: 32, px: Arc::new(c.repeat(32 * 32)), shape: [Shape::Full, Shape::OnLight, Shape::OnDark][i % 3] }));
    }
    s.cfg.pins = names[..7].iter().map(|n| n.to_string()).collect();
    s.wins = names[..3].iter().enumerate().map(|(i, n)| Win { hwnd: i as isize + 1, key: n.to_string(), title: format!("{n} window") }).collect();
    s.front = 1;
    s.groups = names[..8].iter().enumerate().map(|(i, n)| Group { key: n.to_string(), wins: if i < 3 { vec![i as isize + 1] } else { vec![] }, scale: app::icon_spring(), hop: Spring::new(0.0, 16.0, 0.4), calls: i == 5, going: false }).collect();
    s.menus = menus::of(HWND::default(), "", "GlideFiles");
    (s.time, s.date, s.clock) = ("10:00".into(), "Mon 28 Dec".into(), (10, 0));
    (s.today, s.day, s.month) = ((2026, 12, 28), (2026, 12, 28), (2026, 12));
    s.battery = Battery { present: true, percent: 68, plugged: false, charging: false, watts: -9.5, minutes: Some(312), full_mwh: 50_000 };
    s.design = Some(53_000);
    (s.load.cpu, s.load.mem, s.disk) = (0.23, 0.47, 0.61);
    (s.brightness, s.mode, s.refresh, s.volume) = (Some(70), Some(1), Some((144, 60, 144)), 0.4);
    let item = |id: u32, text: &str, day: i32, time: Option<todo::Time>, done: bool| todo::Item { id, text: text.into(), day: (2026, 12, day), time, done, told: false };
    s.todo.items = vec![item(1, "Send the invoice", 28, Some((14, 30)), false), item(2, "Buy bread and something that has a very long name so that it is cut", 28, None, false), item(3, "Call the bank", 28, None, true), item(4, "Late since yesterday", 27, None, false), item(5, "Party", 31, Some((20, 0)), false)];
    s.memory.total = 32 << 30;
    s.memory.used = 15 << 30;
    s.memory.users = (0..9).map(|i| memory::User { exe: format!("app{i}.exe"), name: names[i].into(), bytes: (2800 - 290 * i as u64) << 20, count: 1 + (i as u32 * 5) % 7, cpu: 0.09 / (i + 1) as f32 }).collect();
    s.memory.starters = vec![memory::invented("Old Updater", true), memory::invented("Music", false), memory::invented("Cloud Backup", true)];
    s.memory.why = Some(vec!["Nothing is wrong: the processor and the memory have room.".into()]);
    s.idle = vec![(1, "Browser window".into(), 95), (3, "Notes window".into(), 240)];
    s.calm = (0..crate::calm::KINDS.len()).map(|i| i % 3 != 0).collect();
    s.calmed = true;
    s.light = true;
    s.replaced = true;
    s.traffic.points = (0..crate::traffic::POINTS - 40).map(demo::point).collect();
    s.traffic.total = (734 << 20, 81 << 20);
    demo::fill(&mut s);
    s
}

/// As Windows would give them: sheets, a photo, a film.
fn files(n: usize) -> stack::Stack {
    let mut s = stack::invented(&FILES[..n]);
    for (i, f) in s.items.iter_mut().enumerate().filter(|(i, _)| i % 5 != 4) {
        let (w, h) = [(48, 36), (36, 48), (44, 40), (40, 48)][i % 4];
        let c = [230 - 20 * (i % 6) as u8, 120 + 25 * (i % 5) as u8, 60 + 40 * (i % 4) as u8, 255];
        f.pic = Some(Image { w, h, px: Arc::new(c.repeat((w * h) as usize)), shape: Shape::Full });
    }
    s
}
const FILES: [&str; 14] = ["Holiday.jpg", "Report number 41 with a very long name.pdf", "Pictures", "music.mp3", "table.xlsx", "setup.exe", "notes.txt", "archive.zip", "film.mp4", "Letter.docx", "page.html", "font.ttf", "Old", "code.rs"];

/// Name, which glass, and what is different from an ordinary day.
type Case = (&'static str, usize, fn(&mut State));
const CASES: [Case; 48] = [
    ("dock", DOCK, |_| {}),
    ("dock-pile", DOCK, |s| s.stack = files(14)),
    ("dock-folder", DOCK, |s| (s.stack, s.cfg.stack_look) = (files(14), 1)),
    ("dock-downloads-running", DOCK, |s| (s.stack.coming, s.fresh) = ((2, 5 << 20), 3)),
    ("bar", MENU, |_| {}),
    ("bar-everything", MENU, |s| (s.cfg.show_load, s.cfg.show_network, s.unseen, s.mute) = (true, true, true, true)),
    ("preview", PREVIEW, |s| {
        let shot = |i: usize, x: f32| Shot { hwnd: i as isize, key: "Files".into(), title: format!("Window {i}"), at: rect(x, 34.0, 220.0, 140.0), alive: i == 1 };
        s.preview = vec![shot(1, 16.0), shot(2, 252.0)];
    }),
    ("island-says", ISLAND, |s| s.toast = Some(Toast { symbol: views::BELL, text: "Timer is over".into(), value: None, color: Some(views::WARN), width: 90.0 })),
    ("island-volume", ISLAND, |s| s.toast = Some(Toast { symbol: views::VOLUME[2], text: String::new(), value: Some(0.6), color: None, width: 0.0 })),
    ("island-notice", ISLAND, |s| s.notices = vec![notify::Notice { id: 7, app: "Mail".into(), name: "Mail".into(), title: "A letter from Ann".into(), body: vec!["Shall we meet at the station?".into(), "The train leaves at nine.".into()], ..Default::default() }]),
    ("island-remind", ISLAND, |s| s.notices = vec![asking("Can we meet tomorrow at 15:00 to talk about the garden?", false)]),
    ("island-remind-named", ISLAND, |s| s.notices = vec![asking("Can we meet tomorrow at 15:00 to talk about the garden?", true)]),
    ("island-music", ISLAND, |s| s.isle_width = 92.0),
    ("island-open", ISLAND, |s| s.isle_open = true),
    ("home", PANEL, |s| s.panel = Some(Panel::Home)),
    ("home-no-music", PANEL, |s| (s.panel, s.media, s.todo) = (Some(Panel::Home), None, Default::default())),
    ("start", PANEL, |s| (s.panel, s.found) = (Some(Panel::Start), app::search("", &s.entries, &s.cfg))),
    ("start-search", PANEL, |s| (s.panel, s.query, s.query_width, s.found) = (Some(Panel::Start), "ca".into(), 22.0, app::search("ca", &s.entries, &s.cfg))),
    ("quick", PANEL, |s| s.panel = Some(Panel::Quick)),
    ("system-menu", PANEL, |s| s.panel = Some(Panel::System)),
    ("settings", PANEL, |s| s.panel = Some(Panel::Settings)),
    ("settings-dunes", PANEL, |s| (s.panel, s.cfg.glass, s.cfg.accent) = (Some(Panel::Settings), 8, 8)),
    ("quick-aurora", PANEL, |s| (s.panel, s.cfg.glass, s.cfg.accent) = (Some(Panel::Quick), 9, 9)),
    ("chat-empty", PANEL, |s| (s.panel, s.chat.who) = (Some(Panel::Chat), crate::chat::Who::Claude)),
    ("chat", PANEL, |s| {
        let said = |me: bool, l: &[&str]| crate::chat::Said { me, text: l.join(" "), lines: l.iter().map(|t| t.to_string()).collect(), failed: false };
        s.panel = Some(Panel::Chat);
        s.chat.all = vec![said(true, &["Is a tomato a fruit?"]), said(false, &["Yes. It grows from the flower and holds the seeds, so for a", "botanist it is a fruit. In the kitchen it counts as a vegetable."]), said(true, &["And a cucumber?"])];
        s.chat.busy = true;
    }),
    ("chat-listening", PANEL, |s| (s.panel, s.ear) = (Some(Panel::Chat), crate::hear::Now::Listening(0.7))),
    ("start-selected", PANEL, |s| (s.panel, s.query, s.query_width, s.picked, s.found) = (Some(Panel::Start), "ca".into(), 22.0, true, app::search("ca", &s.entries, &s.cfg))),
    ("start-ask", PANEL, |s| (s.panel, s.query, s.query_width, s.found) = (Some(Panel::Start), "is a tomato a fruit?".into(), 180.0, vec![app::Found::Ask(crate::chat::Who::Small), app::Found::Web, app::Found::Ask(crate::chat::Who::Claude)])),
    ("weather", PANEL, |s| s.panel = Some(Panel::Weather)),
    ("weather-no-town", PANEL, |s| (s.panel, s.weather, s.cfg.weather_at) = (Some(Panel::Weather), None, None)),
    ("weather-towns", PANEL, |s| {
        let town = |name: &str, more: &str| crate::weather::Town { name: name.into(), more: more.into(), at: [0.0; 2] };
        (s.panel, s.town_draft, s.town_width, s.cfg.fahrenheit) = (Some(Panel::Weather), "Springfield".into(), 74.0, true);
        s.towns = vec![town("Springfield", "Illinois, United States"), town("Springfield", "Missouri, United States"), town("Springfield", "Canterbury, New Zealand")];
    }),
    ("memory", PANEL, |s| s.panel = Some(Panel::Memory)),
    ("clean-up", PANEL, |s| s.panel = Some(Panel::Calm)),
    ("activity", PANEL, |s| s.panel = Some(Panel::Activity)),
    ("activity-no-tokens", PANEL, |s| (s.panel, s.ai) = (Some(Panel::Activity), None)),
    ("network-traffic", PANEL, |s| (s.panel, s.tab) = (Some(Panel::Network), 0)),
    ("network-map", PANEL, |s| (s.panel, s.tab) = (Some(Panel::Network), 1)),
    ("network-devices", PANEL, |s| (s.panel, s.tab) = (Some(Panel::Network), 2)),
    ("network-alerts", PANEL, |s| (s.panel, s.tab) = (Some(Panel::Network), 3)),
    ("app-menu", PANEL, |s| s.panel = Some(Panel::Menu("Files".into()))),
    ("downloads-menu", PANEL, |s| s.panel = Some(Panel::Menu(views::DOWNLOADS.into()))),
    ("bar-menu", PANEL, |s| s.panel = Some(Panel::Bar(1, None))),
    ("downloads-empty", PANEL, |s| s.panel = Some(Panel::Downloads)),
    ("downloads-fan", PANEL, |s| (s.panel, s.stack, s.stack_pick) = (Some(Panel::Downloads), files(6), Some(1))),
    ("downloads-fan-full", PANEL, |s| (s.panel, s.stack) = (Some(Panel::Downloads), files(14))),
    ("downloads-fan-flying", PANEL, |s| (s.panel, s.stack, s.stack_out) = (Some(Panel::Downloads), files(14), Spring::new(0.6, 15.0, 0.8))),
    ("downloads-grid", PANEL, |s| (s.panel, s.cfg.stack_view, s.stack) = (Some(Panel::Downloads), 2, files(14))),
    ("downloads-list", PANEL, |s| (s.panel, s.stack, s.cfg.stack_view) = (Some(Panel::Downloads), files(14), 3)),
];

/// A message with buttons.
fn asking(text: &str, named: bool) -> notify::Notice {
    let mut hint = crate::hint::weigh("Ann", text, invented(true).today, (9, 30));
    if let Some(h) = hint.as_mut().filter(|_| named) {
        h.name = "Meet Ann about the garden".into();
    }
    notify::Notice { id: 8, app: "Mail".into(), name: "Mail".into(), title: "Ann".into(), body: vec![text.into()], hint, named }
}

fn ground(dark: bool) -> Rgba {
    Rgba::hex(if dark { 0x2a2d3a } else { 0xe4e7ee })
}

fn one(gfx: &Gfx, dark: bool, i: usize, change: fn(&mut State)) -> Result<Picture> {
    let mut s = invented(dark);
    change(&mut s);
    let size = match i {
        DOCK => views::dock_size(&s),
        PREVIEW => views::preview_size(&s).unwrap(),
        ISLAND => views::isle_size(&s, views::isle(&s).unwrap()).0,
        MENU => (1280.0, BAR),
        _ => views::panel_size(&s).unwrap(),
    };
    let t = Theme::of(&s.cfg, dark, true);
    let px = (size.0.ceil() as u32, size.1.ceil() as u32);
    let all = gfx.picture(px, 1.0, |p| {
        p.fill(rect(0.0, 0.0, size.0 + 1.0, size.1 + 1.0), 0.0, if i == ISLAND { Rgba::hex(0) } else { ground(dark) });
        let mut ui = Ui { p, s: &s, t: if i == ISLAND { t.island() } else { t }, hits: vec![], hover: None };
        draw(&mut ui, i, size);
        // What can be clicked has to be on the panel, or nobody could.
        for (r, a) in &ui.hits {
            assert!(r.right() > 0.0 && r.bottom() > 0.0 && r.x < size.0 && r.y < size.1, "{a:?} lies outside: {r:?}");
        }
    })?;
    Ok((px.0, px.1, all))
}

/// All widgets, as they lie on the desktop.
fn desktop(gfx: &Gfx, dark: bool) -> Result<Picture> {
    let s = invented(dark);
    let t = Theme::of(&s.cfg, dark, true);
    let places = widgets::places(widgets::wanted(&s), s.todo.next().len());
    let end = places.iter().flatten().fold((0.0f32, 0.0f32), |m, r| (m.0.max(r.right()), m.1.max(r.bottom())));
    let (w, h) = (end.0 as u32 + 22, end.1 as u32 + 22);
    let mut all = ground(dark).ui();
    all.A = 255;
    let mut px = [all.B, all.G, all.R, 255].repeat((w * h) as usize);
    for (i, r) in places.iter().enumerate().filter_map(|(i, r)| Some((i, (*r)?))) {
        let part = gfx.picture((r.w as u32, r.h as u32), 1.0, |p| {
            p.fill(rect(0.0, 0.0, r.w, r.h), 0.0, ground(dark));
            p.fill(rect(0.0, 0.0, r.w, r.h), 24.0, t.tint);
            widgets::draw(&mut Ui { p, s: &s, t, hits: vec![], hover: None }, i);
        })?;
        for (y, line) in part.chunks_exact(r.w as usize * 4).enumerate() {
            let at = ((r.y as usize + y) * w as usize + r.x as usize) * 4;
            px[at..at + line.len()].copy_from_slice(line);
        }
    }
    Ok((w, h, px))
}

fn wic() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL) }
}

fn save(path: &Path, (w, h, px): &Picture) -> Result<()> {
    unsafe {
        let wic = wic()?;
        let to = wic.CreateStream()?;
        to.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let png = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        png.Initialize(&to, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        png.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(Error::from(E_FAIL))?;
        frame.Initialize(None)?;
        let from = wic.CreateBitmapFromMemory(*w, *h, &GUID_WICPixelFormat32bppBGR, w * 4, px)?;
        frame.WriteSource(&from, std::ptr::null())?;
        frame.Commit()?;
        png.Commit()
    }
}

fn load(path: &Path) -> Result<Picture> {
    unsafe {
        let wic = wic()?;
        let frame = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h)?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok((w, h, px))
    }
}

/// How many pixels are different. Another size: all of them.
fn differ(a: &Picture, b: &Picture) -> usize {
    if (a.0, a.1) != (b.0, b.1) {
        return usize::MAX;
    }
    a.2.chunks_exact(4).zip(b.2.chunks_exact(4)).filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > COLOUR)).count()
}

/// As it was, as it is, and in red what is not the same.
fn beside(a: &Picture, b: &Picture) -> Picture {
    const GAP: u32 = 12;
    let (w, h) = (a.0.max(b.0), a.1.max(b.1));
    let all = 3 * w + 2 * GAP;
    let mut px = [255u8; 4].repeat((all * h) as usize);
    let get = |p: &Picture, x: u32, y: u32| (x < p.0 && y < p.1).then(|| { let i = ((y * p.0 + x) * 4) as usize; [p.2[i], p.2[i + 1], p.2[i + 2]] });
    for y in 0..h {
        for x in 0..w {
            let (c, d) = (get(a, x, y), get(b, x, y));
            let same = match (c, d) { (Some(c), Some(d)) => (0..3).all(|i| c[i].abs_diff(d[i]) <= COLOUR), (c, d) => c == d };
            let faint = d.map(|d| d.map(|v| 200 + v / 5));
            for (nr, c) in [c, d, if same { faint } else { Some([40, 40, 240]) }].into_iter().enumerate() {
                let i = ((y * all + x + nr as u32 * (w + GAP)) * 4) as usize;
                px[i..i + 3].copy_from_slice(&c.unwrap_or([255; 3]));
            }
        }
    }
    (all, h, px)
}

#[test]
#[ignore = "fonts differ from computer to computer; tools/check.ps1 runs it"]
fn pictures() {
    let _queue = unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }) }.unwrap();
    ai::STOPPED.set(Some(NOW));
    let gfx = Gfx::new().unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (good, out) = (root.join("tests\\pictures"), root.join("target\\pictures"));
    let accept = std::env::var("PICTURES").is_ok_and(|v| v == "accept");
    std::fs::create_dir_all(&good).unwrap();
    // Only what this test made itself lies there.
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let mut wrong = vec![];
    for dark in [true, false] {
        let look = if dark { "dark" } else { "light" };
        let panels = CASES.iter().map(|c| (c.0, one(&gfx, dark, c.1, c.2)));
        let tasks = crate::tasks::pictures(dark).into_iter().map(|(name, size, v)| {
            let px = (size.0 as u32, size.1 as u32);
            (name, gfx.picture(px, 1.0, |p| crate::tasks::picture(p, &v, size)).map(|all| (px.0, px.1, all)))
        });
        for (name, new) in panels.chain([("widgets", desktop(&gfx, dark))]).chain(tasks) {
            let (name, new) = (format!("{name}-{look}.png"), new.unwrap());
            assert!(new.2.chunks_exact(4).any(|p| p[..3] != new.2[..3]), "{name} is empty");
            let old = load(&good.join(&name)).ok();
            let n = old.as_ref().map_or(usize::MAX, |o| differ(o, &new));
            if n <= PIXELS {
                continue;
            }
            if accept {
                save(&good.join(&name), &new).unwrap();
                println!("accepted {name}");
                continue;
            }
            save(&out.join(&name), &old.as_ref().map_or_else(|| new.clone(), |o| beside(o, &new))).unwrap();
            wrong.push(match (old, n) {
                (None, _) => format!("{name}: there is no good one yet"),
                (_, usize::MAX) => format!("{name}: another size"),
                _ => format!("{name}: {n} pixels"),
            });
        }
    }
    assert!(wrong.is_empty(), "{} pictures changed (before, now, difference in {}):\n  {}", wrong.len(), out.display(), wrong.join("\n  "));
}

#[test]
fn a_small_change_is_seen() {
    let a: Picture = (10, 10, vec![100; 400]);
    let mut b = a.clone();
    assert_eq!(differ(&a, &b), 0);
    b.2.iter_mut().for_each(|v| *v += COLOUR);
    assert_eq!(differ(&a, &b), 0);
    b.2[8] = 255;
    assert_eq!(differ(&a, &b), 1);
    assert_eq!(differ(&a, &(20, 5, vec![100; 400])), usize::MAX);
}
