//! A window pours into its icon in the dock, and comes out of it again.
//!
//! Its picture is cut into thin strips, and the compositor moves those: nothing is painted while
//! it flows. The picture of a minimised window is kept, small and only in memory, because Windows
//! has none of it, until the window is back or gone.
use crate::apps::Image;
use crate::gfx::{Gfx, Layer};
use crate::lights::Picture;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{GdiFlush, GetMonitorInfoW, IntersectRect, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::{ContainerVisual, InsetClip, SpriteVisual};
use windows_numerics::{Matrix4x4, Vector2};

/// So many windows are remembered.
pub const MOST: usize = 8;
/// Height of a strip, in pixels.
const STRIP: i32 = 8;
const DOWN: f32 = 0.44;
const UP: f32 = 0.36;
/// A window that has not gone or come after this long will not.
const PATIENCE: f32 = 0.5;

/// Another part of Glide wants this window minimised. False if there is no dock to pour it into.
pub fn ask(h: HWND) -> bool {
    unsafe {
        let Ok(dock) = FindWindowW(crate::app::CLASS, None) else { return false };
        PostMessageW(Some(dock), message(), WPARAM(h.0 as usize), LPARAM(0)).is_ok()
    }
}

pub fn message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("GlideMinimise")) }
}

/// Without a picture that flows.
pub fn minimise(h: HWND) {
    unsafe {
        // Some programs want to be asked, because they go somewhere else than the taskbar.
        if !WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32).contains(WS_MINIMIZEBOX) {
            let _ = ShowWindowAsync(h, SW_MINIMIZE);
            return;
        }
        let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
    }
    // And some never hear of it.
    let h = h.0 as isize;
    std::thread::spawn(move || unsafe {
        let h = HWND(h as _);
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(12));
            if away(h) {
                return;
            }
        }
        let _ = ShowWindowAsync(h, SW_MINIMIZE);
    });
}

/// Not on the screen, wherever it went.
fn away(h: HWND) -> bool {
    unsafe { IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() }
}

/// What a window looks like, and where on the main screen. Opaque BGRA.
pub struct Shot {
    at: RECT,
    round: i32,
    px: Vec<u8>,
}

/// The same, small.
pub struct Kept {
    at: RECT,
    round: i32,
    jpeg: Vec<u8>,
}

impl Shot {
    fn size(&self) -> (i32, i32) {
        (self.at.right - self.at.left, self.at.bottom - self.at.top)
    }
    /// Empty where the corners of the window are round.
    fn cut(mut self) -> Shot {
        let ((w, h), r) = (self.size(), self.round);
        for y in 0..r.min(h) {
            for x in 0..r.min(w) {
                let (dx, dy) = ((r - x) as f32 - 0.5, (r - y) as f32 - 0.5);
                let much = (r as f32 - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                for (x, y) in [(x, y), (w - 1 - x, y), (x, h - 1 - y), (w - 1 - x, h - 1 - y)] {
                    let o = ((y * w + x) * 4) as usize;
                    self.px[o..o + 4].iter_mut().for_each(|v| *v = (*v as f32 * much) as u8);
                }
            }
        }
        self
    }
}

/// `None` if there is nothing to see, or it is not for others to see.
fn take(h: HWND, screen: RECT, scale: f32) -> Option<Shot> {
    unsafe {
        let mut secret = 0;
        let hides = GetWindowDisplayAffinity(h, &mut secret).is_ok() && secret != 0;
        if hides || IsHungAppWindow(h).as_bool() || IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() {
            return None;
        }
        let (mut r, mut f, mut at) = (RECT::default(), RECT::default(), RECT::default());
        GetWindowRect(h, &mut r).ok()?;
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut f as *mut _ as _, size_of::<RECT>() as u32).ok()?;
        if !IntersectRect(&mut at, &f, &screen).as_bool() {
            return None;
        }
        let (w, high) = (at.right - at.left, at.bottom - at.top);
        // Mostly on another screen, or too small to be a window.
        if w < 60 || high < 40 || w * 2 < f.right - f.left {
            return None;
        }
        let p = Picture::new(r.right - r.left, r.bottom - r.top)?;
        PrintWindow(h, p.dc, PRINT_WINDOW_FLAGS(2)).ok().ok()?;
        let _ = GdiFlush();
        let (x, y) = (at.left - r.left, at.top - r.top);
        if x < 0 || y < 0 || x + w > p.w || y + high > p.h {
            return None;
        }
        let mut px = Vec::with_capacity((w * high * 4) as usize);
        for j in 0..high {
            let row = std::slice::from_raw_parts(p.px.add(((y + j) * p.w + x) as usize), w as usize);
            row.iter().for_each(|c| px.extend_from_slice(&(c | 0xff00_0000).to_le_bytes()));
        }
        // Some windows do not let themselves be printed and leave it black.
        if px.chunks_exact(4).step_by(997).all(|c| c[..3] == [0; 3]) {
            return None;
        }
        let round = if IsZoomed(h).as_bool() { 0 } else { (8.0 * scale) as i32 };
        let at = RECT { left: at.left - screen.left, top: at.top - screen.top, right: at.right - screen.left, bottom: at.bottom - screen.top };
        Some(Shot { at, round, px })
    }
}

fn wic() -> Result<IWICImagingFactory> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)
    }
}

fn pack(s: &Shot) -> Result<Kept> {
    unsafe {
        let ((w, h), wic) = (s.size(), wic()?);
        let all = SHCreateMemStream(None).ok_or(Error::from(E_FAIL))?;
        let to = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        to.Initialize(&all, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        to.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(Error::from(E_FAIL))?;
        frame.Initialize(None)?;
        let from = wic.CreateBitmapFromMemory(w as u32, h as u32, &GUID_WICPixelFormat32bppBGR, w as u32 * 4, &s.px)?;
        frame.WriteSource(&from, std::ptr::null())?;
        frame.Commit()?;
        to.Commit()?;
        let mut size = 0;
        all.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        all.Seek(0, STREAM_SEEK_SET, None)?;
        let mut jpeg = vec![0u8; size as usize];
        all.Read(jpeg.as_mut_ptr() as _, size as u32, None).ok()?;
        Ok(Kept { at: s.at, round: s.round, jpeg })
    }
}

fn unpack(k: &Kept) -> Result<Shot> {
    unsafe {
        let wic = wic()?;
        let all = SHCreateMemStream(Some(&k.jpeg)).ok_or(Error::from(E_FAIL))?;
        let frame = wic.CreateDecoderFromStream(&all, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let to = wic.CreateFormatConverter()?;
        to.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut s = Shot { at: k.at, round: k.round, px: vec![] };
        let (w, h) = s.size();
        s.px = vec![0; (w * h * 4) as usize];
        to.CopyPixels(std::ptr::null(), w as u32 * 4, &mut s.px)?;
        Ok(s)
    }
}

/// Take its picture in the background: first `Msg::Pour`, then `Msg::Kept`.
pub fn pour(h: isize, screen: RECT, scale: f32) {
    use crate::app::{post, Msg};
    std::thread::spawn(move || {
        let shot = take(HWND(h as _), screen, scale);
        let kept = shot.as_ref().map(|s| Shot { at: s.at, round: s.round, px: s.px.clone() });
        post(Msg::Pour(h, shot.map(|s| Box::new(s.cut()))));
        if let Some(k) = kept.and_then(|s| pack(&s).ok()) {
            post(Msg::Kept(h, Box::new(k)));
        }
    });
}

/// What a window without a kept picture comes back as: a sheet with the icon of its program.
pub struct Sheet {
    pub dark: bool,
    pub icon: Option<Image>,
}

/// In the background: `Msg::Rise`. Whoever was not minimised by Glide has no picture.
pub fn rise(h: isize, k: Option<Kept>, sheet: Sheet, screen: RECT, scale: f32) {
    use crate::app::{post, Msg};
    std::thread::spawn(move || {
        let shot = k.and_then(|k| unpack(&k).ok()).or_else(|| {
            let (at, round) = place(HWND(h as _), screen, scale)?;
            Some(blank(at, round, scale, &sheet))
        });
        post(Msg::Rise(h, shot.map(|s| Box::new(s.cut()))));
    });
}

/// Where a minimised window will be again, on the main screen, and how round its corners are.
fn place(h: HWND, screen: RECT, scale: f32) -> Option<(RECT, i32)> {
    unsafe {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(h, &mut p).ok()?;
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromRect(&p.rcNormalPosition, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() || m.rcMonitor != screen {
            return None;
        }
        let whole = p.flags.contains(WPF_RESTORETOMAXIMIZED);
        // Windows with an edge to pull at are larger than what is seen of them.
        let edge = if WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32).contains(WS_THICKFRAME) { (7.0 * scale).round() as i32 } else { 0 };
        let at = back(p.rcNormalPosition, whole, m.rcWork, screen, edge)?;
        Some((at, if whole { 0 } else { (8.0 * scale) as i32 }))
    }
}

/// `normal`: as Windows keeps it, counted from the corner of `work`. `None`: too little is seen.
fn back(normal: RECT, whole: bool, work: RECT, screen: RECT, edge: i32) -> Option<RECT> {
    if whole {
        return Some(work);
    }
    let (dx, dy) = (work.left - screen.left, work.top - screen.top);
    let r = RECT { left: normal.left + dx + edge, top: normal.top + dy, right: normal.right + dx - edge, bottom: normal.bottom + dy - edge };
    let at = RECT { left: r.left.max(screen.left), top: r.top.max(screen.top), right: r.right.min(screen.right), bottom: r.bottom.min(screen.bottom) };
    let (w, h) = (at.right - at.left, at.bottom - at.top);
    (w >= 60 && h >= 40 && w * 2 >= r.right - r.left).then_some(at)
}

fn blank(at: RECT, round: i32, scale: f32, sheet: &Sheet) -> Shot {
    let (w, h) = ((at.right - at.left) as usize, (at.bottom - at.top) as usize);
    let (bar, body) = if sheet.dark { ([0x2a, 0x27, 0x26, 255], [0x20, 0x1e, 0x1d, 255]) } else { ([0xf0, 0xeb, 0xe9, 255], [0xfb, 0xf9, 0xf8, 255]) };
    let top = ((32.0 * scale) as usize).min(h) * w;
    let mut px: Vec<u8> = bar.repeat(top);
    px.extend(body.repeat(w * h - top));
    if let Some(i) = sheet.icon.as_ref().filter(|i| (i.w as usize) < w && (i.h as usize) < h) {
        let (iw, ih) = (i.w as usize, i.h as usize);
        for y in 0..ih {
            for x in 0..iw {
                let from = &i.px[(y * iw + x) * 4..][..4];
                let to = (((h - ih) / 2 + y) * w + (w - iw) / 2 + x) * 4;
                for c in 0..3 {
                    px[to + c] = (from[c] as u32 + px[to + c] as u32 * (255 - from[3] as u32) / 255).min(255) as u8;
                }
            }
        }
    }
    Shot { at, round, px }
}

/// The own animation of Windows for this is off as long as this lives. Nothing is written down,
/// so at the worst it is back with the next login.
struct Still(bool);

fn animates() -> bool {
    let mut a = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    let ok = unsafe { SystemParametersInfoW(SPI_GETANIMATION, a.cbSize, Some(&mut a as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    ok.is_ok() && a.iMinAnimate != 0
}
fn animate(on: bool) {
    let mut a = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: on as i32 };
    let _ = unsafe { SystemParametersInfoW(SPI_SETANIMATION, a.cbSize, Some(&mut a as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
}
impl Still {
    fn new() -> Still {
        let was = animates();
        animate(false);
        Still(was)
    }
}
impl Drop for Still {
    fn drop(&mut self) {
        if self.0 {
            animate(true);
        }
    }
}

/// If a copy of Glide ended in the middle of it.
pub fn heal() {
    use windows::Win32::System::Registry::*;
    let (mut v, mut n) = ([0u16; 8], 16u32);
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop\\WindowMetrics"), w!("MinAnimate"), RRF_RT_REG_SZ, None, Some(v.as_mut_ptr() as _), Some(&mut n)) };
    if ok.is_ok() && v[0] == b'1' as u16 && !animates() {
        animate(true);
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// From the place of the window to its icon, in pixels.
#[derive(Clone, Copy)]
struct Way {
    /// Left, top, width, height.
    from: [f32; 4],
    /// Middle, top, width.
    to: [f32; 3],
}

impl Way {
    /// Where the line at `v` (0 the top of the window, 1 the bottom) is after `p` of the way:
    /// its height on the screen, its middle and its width.
    fn line(&self, p: f32, v: f32) -> (f32, f32, f32) {
        let ([x, y, w, h], [tx, ty, tw]) = (self.from, self.to);
        // First the lower edge reaches for the icon and a funnel forms, then it all runs down.
        let funnel = smooth(p / 0.5);
        let run = ((p - 0.22) / 0.78).clamp(0.0, 1.0).powf(1.7);
        let at = mix(mix(y, ty, run), mix(y + h, ty, funnel), v);
        let deep = if ty > y { ((at - y) / (ty - y)).clamp(0.0, 1.0) } else { 1.0 };
        let narrow = funnel * smooth(deep);
        (at, mix(x + w / 2.0, tx, narrow), mix(w, tw, narrow))
    }
}

#[derive(PartialEq)]
enum Stage {
    /// The picture lies on the window; the window has been told to go.
    Told(f32),
    Flows,
    /// The window has been told to come; the picture lies on it.
    Comes(f32),
    Over,
}

pub struct Flow {
    pub hwnd: isize,
    pub down: bool,
    stage: Stage,
    /// 0: a window, 1: in the dock.
    p: f32,
    way: Way,
    size: (i32, i32),
    root: ContainerVisual,
    parent: ContainerVisual,
    strips: Vec<(SpriteVisual, InsetClip)>,
    still: Option<Still>,
    seen: bool,
    _picture: Layer,
}

impl Flow {
    /// `icon`: middle, top and width of the icon in pixels. It lies below everything in `parent`.
    pub fn new(gfx: &Gfx, parent: &ContainerVisual, hwnd: isize, down: bool, shot: Shot, icon: [f32; 3]) -> Result<Flow> {
        let c = &gfx.compositor;
        let (w, h) = shot.size();
        let mut picture = Layer::new(gfx)?;
        picture.paint(gfx, (w as f32, h as f32), 1.0, |p| p.pixels(&shot.px, w as u32, h as u32, crate::gfx::rect(0.0, 0.0, w as f32, h as f32)))?;
        let brush = picture.brush();
        let root = c.CreateContainerVisual()?;
        let mut strips = vec![];
        for i in 0..(h + STRIP - 1) / STRIP {
            let s = c.CreateSpriteVisual()?;
            s.SetBrush(brush)?;
            s.SetSize(Vector2 { X: w as f32, Y: h as f32 })?;
            // The lower ones lie on the upper ones, which reach below them: no gaps.
            root.Children()?.InsertAtTop(&s)?;
            let clip = c.CreateInsetClipWithInsets(0.0, (i * STRIP) as f32, 0.0, 0.0)?;
            s.SetClip(&clip)?;
            strips.push((s, clip));
        }
        let way = Way { from: [shot.at.left as f32, shot.at.top as f32, w as f32, h as f32], to: icon };
        let (stage, p) = if down { (Stage::Told(0.0), 0.0) } else { (Stage::Flows, 1.0) };
        let f = Flow { hwnd, down, stage, p, way, size: (w, h), root, parent: parent.clone(), strips, still: None, seen: false, _picture: picture };
        f.apply()?;
        parent.Children()?.InsertAtBottom(&f.root)?;
        Ok(f)
    }
    pub fn over(&self) -> bool {
        self.stage == Stage::Over
    }
    /// True once, when the window has to come to the front now.
    pub fn step(&mut self, dt: f32) -> bool {
        let h = HWND(self.hwnd as _);
        let away = away(h);
        let mut call = false;
        self.stage = match self.stage {
            // The picture has to be on the screen before the window leaves.
            Stage::Told(_) if !self.seen => {
                self.seen = true;
                Stage::Told(0.0)
            }
            Stage::Told(t) => {
                if self.still.is_none() {
                    self.still = Some(Still::new());
                    minimise(h);
                }
                if away {
                    Stage::Flows
                } else if t > PATIENCE {
                    Stage::Over
                } else {
                    Stage::Told(t + dt)
                }
            }
            Stage::Flows if self.down => {
                self.p = (self.p + dt / DOWN).min(1.0);
                if self.p >= 1.0 { Stage::Over } else { Stage::Flows }
            }
            Stage::Flows => {
                self.p = (self.p - dt / UP).max(0.0);
                if self.p <= 0.0 {
                    self.still = Some(Still::new());
                    call = true;
                    Stage::Comes(0.0)
                } else {
                    Stage::Flows
                }
            }
            // It paints itself again while the picture fades over it.
            Stage::Comes(t) if away && t < PATIENCE => Stage::Comes(t + dt),
            Stage::Comes(t) if t < PATIENCE + 0.16 => Stage::Comes(t.max(PATIENCE) + dt),
            _ => Stage::Over,
        };
        let _ = self.apply();
        call
    }
    fn apply(&self) -> Result<()> {
        let solid = match self.stage {
            Stage::Comes(t) => 1.0 - ((t - PATIENCE - 0.06) / 0.1).clamp(0.0, 1.0),
            _ => 1.0 - ((self.p - 0.93) / 0.07).clamp(0.0, 1.0),
        };
        self.root.SetOpacity(solid)?;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        for (i, (s, clip)) in self.strips.iter().enumerate() {
            let (a, b) = ((i as i32 * STRIP) as f32, ((i as i32 + 1) * STRIP).min(self.size.1) as f32);
            let ((ya, xa, wa), (yb, xb, wb)) = (self.way.line(self.p, a / h), self.way.line(self.p, b / h));
            let tall = ((yb - ya) / (b - a)).max(0.001);
            // Each strip is narrower below than above. A projection does exactly that: it divides
            // by `1 + (k - 1) t`, where `t` runs from 0 at the upper to 1 at the lower edge.
            let (k, n) = (wa / wb, 1.0 / (b - a));
            let (la, lb) = (xa - wa / 2.0, xb - wb / 2.0);
            let mut m = Matrix4x4::translation(0.0, 0.0, 0.0);
            (m.M24, m.M44) = ((k - 1.0) * n, 1.0 - (k - 1.0) * n * a);
            (m.M11, m.M21, m.M41) = (wa / w, (lb * k - la) * n, la - (lb * k - la) * n * a);
            (m.M22, m.M42) = ((yb * k - ya) * n, ya - (yb * k - ya) * n * a);
            s.SetTransformMatrix(m)?;
            let more = if self.p == 0.0 { 0.0 } else { (1.0 / tall).min(h) };
            clip.SetBottomInset((h - b - more).max(0.0))?;
        }
        Ok(())
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        let _ = self.parent.Children().and_then(|c| c.Remove(&self.root));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAY: Way = Way { from: [100.0, 50.0, 1200.0, 700.0], to: [900.0, 1010.0, 44.0] };

    #[test]
    fn begins_as_the_window_and_ends_in_the_icon() {
        for v in [0.0, 0.3, 1.0] {
            assert_eq!(WAY.line(0.0, v), (50.0 + 700.0 * v, 700.0, 1200.0));
            let (y, x, w) = WAY.line(1.0, v);
            assert!((y - 1010.0).abs() < 0.01 && (x - 900.0).abs() < 0.01 && (w - 44.0).abs() < 0.01);
        }
    }

    #[test]
    fn never_folds_over_itself() {
        // Also a window that reaches below the icon.
        for from in [WAY.from, [0.0, 26.0, 1920.0, 1054.0]] {
            let way = Way { from, ..WAY };
            for p in 0..=100 {
                let mut last = f32::MIN;
                for v in 0..=100 {
                    let (y, _, w) = way.line(p as f32 / 100.0, v as f32 / 100.0);
                    assert!(y >= last - 0.001 && w >= 43.9, "{p} {v}");
                    last = y;
                }
            }
        }
    }

    /// 2026-12: a window that Glide had not minimised itself jumped back without any animation.
    #[test]
    fn a_window_without_a_picture_knows_its_place() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let (screen, work) = (r(0, 0, 1920, 1080), r(0, 30, 1920, 1010));
        assert_eq!(back(r(5, 5, 90, 90), true, work, screen, 7), Some(work));
        // Windows counts from the corner of the free part, and with an edge nobody sees.
        assert_eq!(back(r(100, 100, 900, 700), false, work, screen, 7), Some(r(107, 130, 893, 723)));
        // Only what is on the screen.
        assert_eq!(back(r(-100, 100, 900, 1200), false, screen, screen, 0), Some(r(0, 100, 900, 1080)));
        assert_eq!(back(r(1700, 100, 2700, 700), false, screen, screen, 0), None);
    }
    #[test]
    fn a_sheet_shows_the_icon_in_its_middle() {
        let icon = Image { w: 10, h: 10, px: std::sync::Arc::new([1, 2, 200, 255].repeat(100)), shape: crate::apps::Shape::Full };
        let at = RECT { left: 10, top: 20, right: 310, bottom: 220 };
        for (dark, icon) in [(true, Some(icon)), (false, None)] {
            let has = icon.is_some();
            let s = blank(at, 8, 1.0, &Sheet { dark, icon });
            assert_eq!((s.size(), s.px.len()), ((300, 200), 300 * 200 * 4));
            let mid = &s.px[(100 * 300 + 150) * 4..][..4];
            assert_eq!(mid == [1, 2, 200, 255], has);
            assert!(s.px.chunks_exact(4).all(|p| p[3] == 255));
        }
    }
    #[test]
    fn a_kept_picture_comes_back() {
        let (w, h) = (64, 48);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [40, (i % w * 3) as u8, 200, 255]).collect();
        let s = Shot { at: RECT { left: 5, top: 6, right: 5 + w, bottom: 6 + h }, round: 8, px };
        let b = unpack(&pack(&s).unwrap()).unwrap();
        assert_eq!((b.size(), b.round, b.at.left), ((w, h), 8, 5));
        assert!(s.px.iter().zip(&b.px).all(|(a, b)| a.abs_diff(*b) < 12));
        let c = b.cut();
        assert_eq!((c.px[3], c.px[(20 * w as usize + 30) * 4 + 3]), (0, 255));
    }
}
