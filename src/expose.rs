//! App Exposé: the windows of one program side by side, alive, until one is chosen. The window
//! for it is only there while it is needed.
use crate::apps::Image;
use crate::gfx::{rect, Align::*, Gfx, Glass, Kind, Look, Rect};
use crate::spring::Spring;
use crate::views::Theme;
use windows::core::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const MOST: usize = 12;
const GAP: f32 = 34.0;
/// For the title below each window.
const TITLE: f32 = 30.0;

struct Card {
    hwnd: isize,
    title: String,
    /// The living picture. A minimised window has none.
    thumb: Option<isize>,
    from: Rect,
    to: Rect,
}

pub struct Expose {
    pub hwnd: HWND,
    cards: Vec<Card>,
    glass: Glass,
    /// 0: every window in its place, 1: side by side.
    t: Spring,
    leaving: bool,
    hover: Option<usize>,
    pub dirty: bool,
    icon: Option<Image>,
    scale: f32,
    size: (f32, f32),
    _root: ContainerVisual,
    _target: DesktopWindowTarget,
}

/// Places for windows of these sizes in rows, as large as they fit and never enlarged.
fn arrange(sizes: &[(f32, f32)], area: Rect) -> Vec<Rect> {
    let n = sizes.len();
    let fit = |rows: usize| {
        let per = n.div_ceil(rows);
        let each = (area.h - GAP * (rows - 1) as f32) / rows as f32 - TITLE;
        let mut k = 1.0f32;
        for row in sizes.chunks(per) {
            let wide: f32 = row.iter().map(|s| s.0).sum();
            k = k.min((area.w - GAP * (row.len() - 1) as f32) / wide);
            row.iter().for_each(|s| k = k.min(each / s.1));
        }
        (k, per)
    };
    let Some((k, per)) = (1..=n).map(fit).filter(|f| f.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0)) else { return vec![area; n] };
    // A little air around a window that would fill the screen.
    let k = k.min(0.86);
    let high = |row: &[(f32, f32)]| row.iter().map(|s| s.1 * k).fold(0.0, f32::max) + TITLE;
    let rows = sizes.chunks(per).count();
    let all: f32 = sizes.chunks(per).map(high).sum::<f32>() + GAP * (rows - 1) as f32;
    let mut y = area.y + (area.h - all) / 2.0;
    let mut out = vec![];
    for row in sizes.chunks(per) {
        let wide: f32 = row.iter().map(|s| s.0 * k).sum::<f32>() + GAP * (row.len() - 1) as f32;
        let (h, mut x) = (high(row), area.x + (area.w - wide) / 2.0);
        for s in row {
            out.push(rect(x, y + (h - TITLE - s.1 * k) / 2.0, s.0 * k, s.1 * k));
            x += s.0 * k + GAP;
        }
        y += h + GAP;
    }
    out
}

impl Expose {
    pub fn new(gfx: &Gfx, class: PCWSTR, screen: RECT, scale: f32, theme: &Theme, wins: &[(isize, String)], icon: Option<Image>, calm: bool) -> Result<Expose> {
        unsafe {
            let (w, h) = (screen.right - screen.left, screen.bottom - screen.top);
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            let hwnd = CreateWindowExW(ex, class, w!("Glide windows"), WS_POPUP, screen.left, screen.top, w, h, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
            let made = (|| {
                let target = gfx.target(hwnd)?;
                let root = gfx.compositor.CreateContainerVisual()?;
                target.SetRoot(&root)?;
                let size = (w as f32 / scale, h as f32 / scale);
                let all = rect(0.0, 0.0, size.0, size.1);
                let mut glass = Glass::new(gfx, all, Kind::Bar)?;
                glass.go(all, 0.0, true);
                glass.look(&Look { tint: theme.thin, rim: theme.rim, shiny: false })?;
                root.Children()?.InsertAtTop(&glass.root)?;
                Ok::<_, Error>((target, root, glass, size))
            })();
            let (_target, _root, glass, size) = match made {
                Ok(m) => m,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            let mut cards: Vec<Card> = wins
                .iter()
                .take(MOST)
                .map(|(h, title)| {
                    let source = HWND(*h as _);
                    let thumb = (!IsIconic(source).as_bool()).then(|| DwmRegisterThumbnail(hwnd, source).ok()).flatten();
                    let mut r = RECT::default();
                    let _ = GetWindowRect(source, &mut r);
                    let mut s = ((r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale);
                    let mid = ((r.left + r.right) as f32 / 2.0 / scale - screen.left as f32 / scale, (r.top + r.bottom) as f32 / 2.0 / scale - screen.top as f32 / scale);
                    // Without the invisible frame around it.
                    if let Some(real) = thumb.and_then(|t| DwmQueryThumbnailSourceSize(t).ok()).filter(|s| s.cx > 0 && s.cy > 0) {
                        s = (real.cx as f32 / scale, real.cy as f32 / scale);
                    }
                    if thumb.is_none() {
                        s = (380.0, 240.0);
                    }
                    let from = rect(mid.0 - s.0 / 2.0, mid.1 - s.1 / 2.0, s.0.max(1.0), s.1.max(1.0));
                    Card { hwnd: *h, title: title.clone(), thumb, from, to: from }
                })
                .collect();
            let sizes: Vec<_> = cards.iter().map(|c| (c.from.w, c.from.h)).collect();
            // Below the menu bar and above the dock.
            let area = rect(70.0, 60.0, size.0 - 140.0, size.1 - 170.0);
            for (c, to) in cards.iter_mut().zip(arrange(&sizes, area)) {
                c.to = to;
                if c.thumb.is_none() {
                    c.from = to;
                }
            }
            let mut t = Spring::new(0.0, 17.0, 1.0);
            t.to(1.0);
            if calm {
                t.jump(1.0);
            }
            let mut e = Expose { hwnd, cards, glass, t, leaving: false, hover: None, dirty: true, icon, scale, size, _root, _target };
            e.apply();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(e)
        }
    }

    pub fn moving(&self) -> bool {
        !self.t.resting() || self.glass.moving()
    }
    pub fn step(&mut self, dt: f32) {
        self.t.step(dt, 0.0015);
        self.glass.step(dt);
        self.apply();
    }
    /// Back in their places: the window can go.
    pub fn over(&self) -> bool {
        self.leaving && self.t.resting()
    }
    /// Everything goes back; what was chosen lies on top on the way.
    pub fn leave(&mut self, chosen: Option<isize>, calm: bool) {
        self.leaving = true;
        self.t.to(0.0);
        if calm {
            self.t.jump(0.0);
        }
        if let Some(c) = self.cards.iter_mut().find(|c| Some(c.hwnd) == chosen && c.thumb.is_some()) {
            unsafe {
                // The one registered last is the one on top.
                if let Ok(new) = DwmRegisterThumbnail(self.hwnd, HWND(c.hwnd as _)) {
                    if let Some(old) = c.thumb.replace(new) {
                        let _ = DwmUnregisterThumbnail(old);
                    }
                }
            }
        }
        self.apply();
    }
    pub fn leaving(&self) -> bool {
        self.leaving
    }

    fn apply(&mut self) {
        let _ = self.glass.apply(self.scale);
        let t = self.t.pos.clamp(0.0, 1.0);
        let _ = self.glass.root.SetOpacity(t);
        for c in &self.cards {
            let Some(id) = c.thumb else { continue };
            let mix = |a: f32, b: f32| (a + (b - a) * t) * self.scale;
            let (x, y) = (mix(c.from.x, c.to.x), mix(c.from.y, c.to.y));
            let (r, b) = (mix(c.from.right(), c.to.right()), mix(c.from.bottom(), c.to.bottom()));
            let p = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: RECT { left: x.round() as i32, top: y.round() as i32, right: r.round() as i32, bottom: b.round() as i32 },
                opacity: 255,
                fVisible: true.into(),
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(id, &p);
            }
        }
    }

    pub fn paint(&mut self, gfx: &Gfx, theme: Theme) {
        self.dirty = false;
        let (cards, hover, icon) = (&self.cards, self.hover, &self.icon);
        let _ = self.glass.paint(gfx, 0, self.size, self.scale, |p| {
            for (i, c) in cards.iter().enumerate() {
                let r = c.to;
                if c.thumb.is_none() {
                    p.fill(r, 12.0, theme.tint);
                    let (x, y) = r.mid();
                    let s = (r.h * 0.4).min(72.0);
                    if let Some(i) = icon {
                        p.image(i, rect(x - s / 2.0, y - s / 2.0, s, s), 0.0, 0.75);
                    }
                }
                if hover == Some(i) {
                    p.stroke(r.inset(-4.0), 10.0, theme.accent, 4.0);
                }
                let w = (p.width(&c.title, 13.0, 600) + 24.0).min(r.w.max(120.0));
                let label = rect(r.mid().0 - w / 2.0, r.bottom() + 8.0, w, TITLE - 6.0);
                p.fill(label, label.h / 2.0, theme.tint);
                p.text(&c.title, label.inset(0.0), 13.0, if hover == Some(i) { 700 } else { 500 }, Center, theme.text);
            }
        });
        self.apply();
    }
    pub fn forget(&mut self, gfx: &Gfx) {
        let _ = self.glass.forget(gfx);
        self.dirty = true;
    }

    fn at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        self.cards.iter().position(|c| rect(c.to.x, c.to.y, c.to.w, c.to.h + TITLE).has(x, y))
    }
    pub fn point(&mut self, x: i32, y: i32) {
        let to = self.at(x, y);
        self.dirty |= to != self.hover;
        self.hover = to;
    }
    pub fn under(&self, x: i32, y: i32) -> Option<isize> {
        self.at(x, y).map(|i| self.cards[i].hwnd)
    }
    /// With the arrow keys.
    pub fn turn(&mut self, by: i32) {
        let n = self.cards.len() as i32;
        self.hover = Some(self.hover.map_or(if by > 0 { 0 } else { n - 1 }, |i| (i as i32 + by).rem_euclid(n)) as usize);
        self.dirty = true;
    }
    pub fn chosen(&self) -> Option<isize> {
        self.hover.map(|i| self.cards[i].hwnd)
    }
}

impl Drop for Expose {
    fn drop(&mut self) {
        unsafe {
            for t in self.cards.iter().filter_map(|c| c.thumb) {
                let _ = DwmUnregisterThumbnail(t);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_side_by_side() {
        let area = rect(70.0, 70.0, 1780.0, 940.0);
        for n in 1..=MOST {
            for size in [(1920.0, 1030.0), (300.0, 200.0), (500.0, 1000.0), (1900.0, 60.0)] {
                let all = arrange(&vec![size; n], area);
                assert_eq!(all.len(), n);
                for (i, r) in all.iter().enumerate() {
                    assert!(r.w > 10.0 && r.w <= size.0 && (r.w / r.h - size.0 / size.1).abs() < 0.01 * size.0 / size.1, "{n} {size:?} {r:?}");
                    assert!(r.x >= area.x - 0.5 && r.right() <= area.right() + 0.5 && r.y >= area.y - 0.5 && r.bottom() + TITLE <= area.bottom() + 0.5, "{n} {size:?} {r:?}");
                    for o in &all[..i] {
                        assert!(r.x >= o.right() || r.y >= o.bottom() + TITLE - 0.5, "{n} {size:?}");
                    }
                }
            }
        }
        // Two wide windows go below each other or side by side, whichever is larger.
        let two = arrange(&[(1920.0, 1030.0); 2], area);
        assert!(two[0].w > 800.0);
    }
}
