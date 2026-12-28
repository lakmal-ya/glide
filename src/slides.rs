//! Three fingers to the side: the open windows as pages next to each other, moved by the
//! fingers. The window for it lies over everything only while it moves.
use crate::gfx::Gfx;
use crate::spring::Spring;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::SpriteVisual;

/// So much of the width of the touchpad moves one page.
const REACH: f32 = 0.30;
/// Between two pages, as a part of the screen.
const GAP: f32 = 0.03;

/// Which page is where, without any windows.
struct Strip {
    first: usize,
    last: usize,
    start: usize,
    /// In pages.
    pos: Spring,
}

impl Strip {
    fn new(count: usize, start: usize) -> Strip {
        Strip { first: start.saturating_sub(1), last: (start + 1).min(count - 1), start, pos: Spring::new(start as f32, 17.0, 1.0) }
    }
    /// `dx`: how far the fingers are from where they began. To the left brings what is right.
    fn drag(&mut self, dx: f32) {
        let to = self.start as f32 - dx / REACH;
        let (lo, hi) = (self.first as f32, self.last as f32);
        // It gives a little where there is nothing more.
        let soft = |over: f32| 0.12 * (1.0 - (-over * 1.5).exp());
        self.pos.jump(if to < lo { lo - soft(lo - to) } else if to > hi { hi + soft(to - hi) } else { to });
    }
    /// `speed` of the fingers per second. The page it comes to rest on.
    fn end(&mut self, speed: f32) -> usize {
        let v = (-speed / REACH).clamp(-12.0, 12.0);
        let d = self.pos.pos - self.start as f32 + v * 0.12;
        let to = if d > 0.4 { self.start + 1 } else if d < -0.4 { self.start.saturating_sub(1) } else { self.start }.clamp(self.first, self.last);
        self.pos.to(to as f32);
        if (to as f32 - self.pos.pos) * v > 0.0 {
            self.pos.kick(v);
        }
        to
    }
}

struct Page {
    index: usize,
    thumb: isize,
    at: RECT,
}

pub struct Slides {
    hwnd: HWND,
    all: Vec<isize>,
    pages: Vec<Page>,
    wall: Option<isize>,
    strip: Strip,
    width: i32,
    ended: bool,
    pub heard: Instant,
    _back: SpriteVisual,
    _target: DesktopWindowTarget,
}

fn show(thumb: isize, at: RECT, on: bool) {
    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY, rcDestination: at, opacity: 255, fVisible: on.into(), ..Default::default() };
    unsafe {
        let _ = DwmUpdateThumbnailProperties(thumb, &p);
    }
}

/// The new order of the pages: what was there keeps its place, new windows come last.
pub fn order(old: &[isize], open: &[isize]) -> Vec<isize> {
    let mut out: Vec<isize> = old.iter().copied().filter(|h| open.contains(h)).collect();
    let mut new: Vec<isize> = open.iter().copied().filter(|h| !old.contains(h)).collect();
    new.sort();
    out.extend(new);
    out
}

impl Slides {
    pub fn new(gfx: &Gfx, class: PCWSTR, screen: RECT, all: Vec<isize>, start: usize) -> Result<Slides> {
        unsafe {
            let (w, h) = (screen.right - screen.left, screen.bottom - screen.top);
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(ex, class, w!("Glide pages"), WS_POPUP, screen.left, screen.top, w, h, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            let made = (|| {
                let target = gfx.target(hwnd)?;
                let back = gfx.compositor.CreateSpriteVisual()?;
                back.SetBrush(&gfx.compositor.CreateColorBrushWithColor(Color { A: 255, R: 0, G: 0, B: 0 })?)?;
                back.SetSize(windows_numerics::Vector2 { X: w as f32, Y: h as f32 })?;
                target.SetRoot(&back)?;
                Ok::<_, Error>((target, back))
            })();
            let (_target, _back) = match made {
                Ok(m) => m,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            // The wallpaper stays where it is, behind all pages.
            let wall = FindWindowW(w!("Progman"), None).and_then(|p| DwmRegisterThumbnail(hwnd, p)).ok();
            if let Some(t) = wall {
                show(t, RECT { left: 0, top: 0, right: w, bottom: h }, true);
            }
            let strip = Strip::new(all.len(), start);
            let pages = (strip.first..=strip.last)
                .filter_map(|index| {
                    let source = HWND(all[index] as _);
                    let thumb = DwmRegisterThumbnail(hwnd, source).ok()?;
                    let mut r = RECT::default();
                    let _ = GetWindowRect(source, &mut r);
                    let s = DwmQueryThumbnailSourceSize(thumb).ok().filter(|s| s.cx > 0 && s.cy > 0).unwrap_or(SIZE { cx: r.right - r.left, cy: r.bottom - r.top });
                    let (left, top) = ((r.left + r.right - s.cx) / 2 - screen.left, (r.top + r.bottom - s.cy) / 2 - screen.top);
                    Some(Page { index, thumb, at: RECT { left, top, right: left + s.cx, bottom: top + s.cy } })
                })
                .collect();
            let s = Slides { hwnd, all, pages, wall, strip, width: w, ended: false, heard: Instant::now(), _back, _target };
            s.apply();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(s)
        }
    }
    fn apply(&self) {
        for p in &self.pages {
            let dx = ((p.index as f32 - self.strip.pos.pos) * self.width as f32 * (1.0 + GAP)).round() as i32;
            show(p.thumb, RECT { left: p.at.left + dx, right: p.at.right + dx, ..p.at }, dx.abs() < self.width + self.width / 10);
        }
    }
    pub fn drag(&mut self, dx: f32) {
        self.heard = Instant::now();
        if !self.ended {
            self.strip.drag(dx);
        }
    }
    /// The window it ends on.
    pub fn end(&mut self, speed: f32) -> isize {
        self.ended = true;
        self.all[self.strip.end(speed)]
    }
    pub fn ended(&self) -> bool {
        self.ended
    }
    pub fn over(&self) -> bool {
        self.ended && self.strip.pos.resting()
    }
    pub fn step(&mut self, dt: f32) {
        self.strip.pos.step(dt, 0.0006);
        self.apply();
    }
}

impl Drop for Slides {
    fn drop(&mut self) {
        unsafe {
            for t in self.pages.iter().map(|p| p.thumb).chain(self.wall) {
                let _ = DwmUnregisterThumbnail(t);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn swipe(count: usize, start: usize, dx: f32, speed: f32) -> usize {
        let mut s = Strip::new(count, start);
        s.drag(dx);
        s.end(speed)
    }
    #[test]
    fn one_swipe_is_one_page() {
        assert_eq!(swipe(5, 2, -0.2, 0.0), 3);
        assert_eq!(swipe(5, 2, 0.2, 0.0), 1);
        assert_eq!(swipe(5, 2, -0.9, -5.0), 3);
        // A short one goes back, a short but quick one does not.
        assert_eq!(swipe(5, 2, -0.05, 0.0), 2);
        assert_eq!(swipe(5, 2, -0.05, -1.0), 3);
        // Changed one's mind.
        assert_eq!(swipe(5, 2, -0.15, 1.0), 2);
    }
    #[test]
    fn it_ends_at_the_ends() {
        assert_eq!(swipe(3, 0, 0.5, 3.0), 0);
        assert_eq!(swipe(3, 2, -0.5, -3.0), 2);
        assert_eq!(swipe(1, 0, -0.5, -3.0), 0);
        let mut s = Strip::new(3, 0);
        s.drag(5.0);
        assert!(s.pos.pos < 0.0 && s.pos.pos > -0.13);
    }
    #[test]
    fn pages_keep_their_order() {
        assert_eq!(order(&[5, 3, 9], &[9, 5, 7, 1]), [5, 9, 1, 7]);
        assert_eq!(order(&[], &[2, 1]), [1, 2]);
    }
}
