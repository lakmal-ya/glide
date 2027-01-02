//! The live wallpaper: rain, snow, clouds, sun and stars over the wallpaper somebody has, below
//! the widgets and every window. The mouse goes through it.
//!
//! Everything is a picture painted once. Where it is now follows from one clock, which Glide moves
//! on 20 to 30 times a second; the compositor of Windows does the rest. It is taken away whenever
//! nobody can see it, and while the laptop runs on battery.
use crate::gfx::*;
use crate::weather::{sky, Sky};
use crate::widgets;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::{Vector2, Vector3};

/// What can be chosen, `Config::live`.
pub const NAMES: [&str; 9] = ["Off", "Weather", "Rain", "Snow", "Sun", "Stars", "Clouds", "Fog", "Storm"];
pub const WEATHER: u8 = 1;

/// What is to be seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scene {
    /// The wallpaper gets so much darker.
    pub shade: f32,
    pub sun: bool,
    pub stars: usize,
    /// How many, how bright and how solid they are.
    pub clouds: (usize, f32, f32),
    pub fog: bool,
    pub rain: usize,
    pub snow: usize,
    pub flash: bool,
}

pub fn of_sky(s: Sky, day: bool) -> Scene {
    let (none, light) = (Scene::default(), if day { 1.0 } else { 0.45 });
    match s {
        Sky::Clear if day => Scene { sun: true, ..none },
        Sky::Clear => Scene { stars: 90, shade: 0.28, ..none },
        Sky::Partly if day => Scene { sun: true, clouds: (4, 1.0, 0.8), ..none },
        Sky::Partly => Scene { stars: 50, shade: 0.28, clouds: (4, 0.45, 0.45), ..none },
        Sky::Clouds => Scene { clouds: (8, light * 0.9, 0.7), shade: 0.10, ..none },
        Sky::Fog => Scene { fog: true, shade: 0.06, ..none },
        Sky::Drizzle => Scene { rain: 45, clouds: (6, light * 0.7, 0.55), shade: 0.14, ..none },
        Sky::Rain | Sky::Ice => Scene { rain: 90, clouds: (7, light * 0.6, 0.65), shade: 0.20, ..none },
        Sky::Downpour => Scene { rain: 150, clouds: (8, light * 0.5, 0.7), shade: 0.28, ..none },
        Sky::Snow => Scene { snow: 90, clouds: (6, light * 0.9, 0.5), shade: 0.12, ..none },
        Sky::Storm => Scene { rain: 130, flash: true, clouds: (9, 0.36, 0.75), shade: 0.36, ..none },
    }
}

/// For a choice; `now`: the weather there is, and whether it is day.
pub fn scene(live: u8, now: Option<(u8, bool)>) -> Option<Scene> {
    let s = match live {
        1 => return now.map(|(code, day)| of_sky(sky(code), day)),
        2 => of_sky(Sky::Rain, true),
        3 => of_sky(Sky::Snow, true),
        4 => of_sky(Sky::Clear, true),
        5 => of_sky(Sky::Clear, false),
        6 => of_sky(Sky::Partly, true),
        7 => of_sky(Sky::Fog, true),
        8 => of_sky(Sky::Storm, true),
        _ => return None,
    };
    Some(s)
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Its window, which belongs below the widgets.
pub fn window() -> HWND {
    HWND(WINDOW.load(Relaxed) as _)
}

/// The same numbers every time.
struct Dice(u32);
impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}
fn secs(s: f32) -> windows::Foundation::TimeSpan {
    Duration::from_secs_f32(s).into()
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A picture from a rule: how solid it is at a point, both from -1 to 1. It is stretched to any size.
fn picture(gfx: &Gfx, size: (u32, u32), color: [f32; 3], solid: impl Fn(f32, f32) -> f32) -> Result<CompositionSurfaceBrush> {
    shaded(gfx, size, color, |x, y| (solid(x, y), 1.0))
}
/// The same, with how bright it is there.
fn shaded(gfx: &Gfx, (w, h): (u32, u32), color: [f32; 3], look: impl Fn(f32, f32) -> (f32, f32)) -> Result<CompositionSurfaceBrush> {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let at = |v: u32, n: u32| (v as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let (a, light) = look(at(x, w), at(y, h));
            let (a, l) = (a.clamp(0.0, 1.0), light.clamp(0.0, 1.0));
            px.extend([color[2] * l * a, color[1] * l * a, color[0] * l * a, a].map(|c| (c * 255.0).round() as u8));
        }
    }
    let mut l = Layer::new(gfx)?;
    l.paint(gfx, (w as f32, h as f32), 1.0, |p| p.pixels(&px, w, h, rect(0.0, 0.0, w as f32, h as f32)))?;
    l.brush().SetStretch(CompositionStretch::Fill)?;
    Ok(l.brush().clone())
}

/// Smooth noise between 0 and 1, rougher with each layer.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let dot = |x: i32, y: i32, s: u32| {
        let mut n = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ s.wrapping_mul(2_246_822_519);
        n = (n ^ n >> 13).wrapping_mul(1_274_126_177);
        ((n ^ n >> 16) & 0xffff) as f32 / 65_535.0
    };
    let (mut sum, mut much, mut size) = (0.0, 0.5, 1.0);
    for i in 0..5 {
        let (fx, fy) = (x * size, y * size);
        let (ix, iy) = (fx.floor(), fy.floor());
        let (tx, ty) = (smooth(fx - ix), smooth(fy - iy));
        let (ix, iy, s) = (ix as i32, iy as i32, seed + i);
        let row = |y: i32| dot(ix, y, s) * (1.0 - tx) + dot(ix + 1, y, s) * tx;
        sum += much * (row(iy) * (1.0 - ty) + row(iy + 1) * ty);
        (much, size) = (much / 2.0, size * 2.0);
    }
    sum / 0.97
}

/// Milliseconds from one picture to the next. Rain is quick, everything else is slow.
///
/// An animation of its own makes Windows draw the whole screen at its full rate, 144 times a second
/// perhaps. Here all things follow one clock, and Windows draws only when Glide moves that on.
fn pace(s: &Scene) -> u32 {
    if s.rain > 0 { 30 } else { 50 }
}

/// How much of its time is over, from 0 to 1, again and again.
fn part(long: f32, done: f32) -> String {
    format!("Mod(c.t / {long:.3} + {done:.4}, 1)")
}

struct Maker<'a> {
    c: &'a Compositor,
    root: &'a ContainerVisual,
    /// Holds `t`, the seconds that have passed.
    clock: &'a CompositionPropertySet,
}

impl Maker<'_> {
    fn follow(&self, v: &Visual, what: &HSTRING, rule: String) -> Result<()> {
        let e = self.c.CreateExpressionAnimationWithExpression(&HSTRING::from(rule))?;
        e.SetReferenceParameter(h!("c"), self.clock)?;
        v.StartAnimation(what, &e)
    }
    /// From one point to the other for ever, already on its way: `done` of it is behind it.
    /// Both ends lie outside of the screen, so nobody sees the way back.
    fn travel(&self, v: &Visual, a: (f32, f32), b: (f32, f32), long: f32, done: f32) -> Result<()> {
        self.follow(v, h!("Offset"), format!("Lerp(Vector3({:.2}, {:.2}, 0), Vector3({:.2}, {:.2}, 0), {})", a.0, a.1, b.0, b.1, part(long, done)))
    }
    /// Gently from one to the other and back.
    fn swing(&self, v: &Visual, what: &HSTRING, (a, b): (f32, f32), long: f32, from: f32) -> Result<()> {
        self.follow(v, what, format!("{:.4} + {:.4} * Cos(c.t * {:.5} + {:.3})", (a + b) / 2.0, (a - b) / 2.0, std::f32::consts::TAU / long, from * std::f32::consts::TAU))
    }
    fn add(&self, v: &impl Interface) -> Result<()> {
        self.root.Children()?.InsertAtTop(&v.cast::<Visual>()?)
    }
}

fn build(gfx: &Gfx, s: &Scene, (w, h): (f32, f32), scale: f32, clock: &CompositionPropertySet) -> Result<ContainerVisual> {
    let c = &gfx.compositor;
    let root = c.CreateContainerVisual()?;
    root.SetSize(Vector2 { X: w, Y: h })?;
    let m = Maker { c, root: &root, clock };
    let mut d = Dice(7);
    let whole = |r: u32, much: f32| -> Result<SpriteVisual> {
        let v = c.CreateSpriteVisual()?;
        v.SetSize(Vector2 { X: w, Y: h })?;
        v.SetBrush(&c.CreateColorBrushWithColor(Rgba::hex(r).a(much).ui())?)?;
        Ok(v)
    };
    let make = |b: &CompositionSurfaceBrush, w: f32, h: f32| -> Result<SpriteVisual> {
        let v = c.CreateSpriteVisual()?;
        v.SetSize(Vector2 { X: w, Y: h })?;
        v.SetBrush(b)?;
        Ok(v)
    };
    if s.shade > 0.0 {
        m.add(&whole(0x070b1a, s.shade)?)?;
    }
    if s.sun {
        let side = h * 1.9;
        let (x, y) = (w * 0.16, -h * 0.03);
        let glow = picture(gfx, (192, 192), [1.0, 0.86, 0.58], |x, y| {
            let r = x.hypot(y);
            0.62 * (1.0 - smooth(r)).powi(2) + 0.38 * (1.0 - smooth(r * 5.0))
        })?;
        let g = make(&glow, side, side)?;
        g.SetOffset(v3(x - side / 2.0, y - side / 2.0))?;
        m.swing(&g.cast()?, h!("Opacity"), (0.78, 1.0), 14.0, 0.0)?;
        m.add(&g)?;
        // Beams that turn very slowly, one set this way and one the other.
        for (seed, long) in [(3, 300.0), (11, -420.0f32)] {
            let beams = picture(gfx, (320, 320), [1.0, 0.93, 0.78], |x, y| {
                let (r, a) = (x.hypot(y), y.atan2(x));
                // Around a circle, so that it closes.
                let n = noise(a.cos() * 3.0 + 9.0, a.sin() * 3.0 + 9.0, seed);
                0.34 * smooth((n - 0.47) * 5.0) * (1.0 - smooth(r)) * smooth(r * 5.0)
            })?;
            let v = make(&beams, side, side)?;
            v.SetOffset(v3(x - side / 2.0, y - side / 2.0))?;
            v.SetCenterPoint(v3(side / 2.0, side / 2.0))?;
            m.follow(&v.cast()?, h!("RotationAngleInDegrees"), format!("c.t * {:.4}", 360.0 / long))?;
            m.add(&v)?;
        }
    }
    if s.stars > 0 {
        let star = picture(gfx, (32, 32), [0.93, 0.95, 1.0], |x, y| {
            let r = x.hypot(y);
            (1.0 - smooth(r * 3.4)) + 0.35 * (1.0 - smooth(r)) + 0.5 * (1.0 - smooth(x.abs() * 14.0)) * (1.0 - smooth(y.abs() * 1.3)) + 0.5 * (1.0 - smooth(y.abs() * 14.0)) * (1.0 - smooth(x.abs() * 1.3))
        })?;
        for _ in 0..s.stars {
            // Most of them are small.
            let side = (4.0 + 11.0 * d.next().powi(3)) * scale;
            let v = make(&star, side, side)?;
            v.SetOffset(v3(d.next() * w, d.next().powf(1.3) * h * 0.85))?;
            m.swing(&v.cast()?, h!("Opacity"), (d.between(0.12, 0.4), d.between(0.65, 1.0)), d.between(2.5, 7.0), d.next())?;
            m.add(&v)?;
        }
        // Once in a while one falls.
        let tail = picture(gfx, (128, 8), [1.0, 1.0, 1.0], |x, y| smooth((x + 1.0) / 2.0).powi(2) * (1.0 - smooth(y.abs())))?;
        let v = make(&tail, 190.0 * scale, 2.6 * scale)?;
        v.SetRotationAngleInDegrees(24.0)?;
        let (a, b) = ((w * 0.30, h * 0.10), (w * 0.30 + h * 0.55, h * 0.10 + h * 0.245));
        // For one second of every 23.
        let on = format!("Clamp({} * 23 - 14, 0, 1)", part(23.0, 0.0));
        m.follow(&v.cast()?, h!("Offset"), format!("Lerp(Vector3({:.1}, {:.1}, 0), Vector3({:.1}, {:.1}, 0), {on})", a.0, a.1, b.0, b.1))?;
        m.follow(&v.cast()?, h!("Opacity"), format!("3.6 * {on} * (1 - {on})"))?;
        m.add(&v)?;
    }
    let (many, bright, solid) = s.clouds;
    if many > 0 || s.fog {
        let tone = if s.fog { [0.86, 0.88, 0.92] } else { [0.93, 0.965, 1.0].map(|c| (c * bright).min(1.0)) };
        // A sky that is closed has larger ones, further up.
        let closed = many > 4;
        let kinds = [1u32, 2, 3].map(|seed| {
            shaded(gfx, (384, 192), tone, |x, y| {
                let n = |y: f32| noise(x * 3.4 + 20.0, y * 2.2 + 20.0, seed * 31);
                let inside = 1.0 - smooth((x * x + y * y).sqrt() * 1.05);
                let here = n(y);
                // Light comes from above: where there is less cloud over it, it is brighter.
                let light = 0.80 + 1.5 * (here - n(y - 0.16)) - 0.16 * y;
                // Nothing at the edge of the picture.
                (smooth((here * 1.25 + inside * 0.62 - 0.78) * 1.5) * smooth(inside * 2.0), if s.fog { 1.0 } else { light })
            })
        });
        let n = if s.fog { 7 } else { many };
        for i in 0..n {
            let Ok(b) = &kinds[i % 3] else { continue };
            let cw = w * if s.fog { d.between(1.1, 1.6) } else if closed { d.between(0.75, 1.1) } else { d.between(0.42, 0.70) };
            let v = make(b, cw, if s.fog { cw * 0.42 } else { cw * 0.44 })?;
            let y = if s.fog { h * (0.02 + 0.13 * i as f32) - cw * 0.12 } else if closed { d.between(-0.40, -0.02) * h } else { d.between(-0.16, 0.20) * h };
            v.SetOpacity(if s.fog { 0.42 } else { solid * d.between(0.7, 1.0) })?;
            // The near ones are faster. Spread out, so there is always one.
            let long = if s.fog { d.between(110.0, 190.0) } else { d.between(150.0, 260.0) };
            let (a, e) = ((-cw, y), (w, y));
            let (a, e) = if s.fog && i % 2 == 1 { (e, a) } else { (a, e) };
            m.travel(&v.cast()?, a, e, long, (i as f32 + d.next() * 0.6) / n as f32)?;
            m.add(&v)?;
        }
    }
    if s.rain > 0 {
        let drop = picture(gfx, (4, 64), [0.80, 0.88, 1.0], |x, y| (1.0 - smooth(x.abs())) * smooth((y + 1.0) / 2.0))?;
        // How far the wind carries one on its way down.
        let lean = 0.13 * h;
        for _ in 0..s.rain {
            let near = d.next();
            let long = (26.0 + 58.0 * near) * scale;
            let v = make(&drop, (1.1 + 1.3 * near) * scale, long)?;
            v.SetOpacity(0.16 + 0.34 * near)?;
            v.SetRotationAngle((lean / h).atan())?;
            let x = d.between(0.0, w + lean);
            m.travel(&v.cast()?, (x, -long - 8.0), (x - lean * (1.0 + 2.0 * long / h), h + long), 1.25 - 0.65 * near, d.next())?;
            m.add(&v)?;
        }
    }
    if s.snow > 0 {
        let flake = picture(gfx, (32, 32), [1.0, 1.0, 1.0], |x, y| (1.0 - smooth(x.hypot(y) * 1.05)).powf(0.8))?;
        for _ in 0..s.snow {
            let near = d.next().powi(2);
            let side = (3.5 + 11.0 * near) * scale;
            let v = make(&flake, side, side)?;
            v.SetOpacity(0.4 + 0.5 * near)?;
            let swing = d.between(10.0, 34.0) * scale;
            m.swing(&v.cast()?, h!("Offset.X"), (-swing, swing), d.between(4.0, 9.0), d.next())?;
            // One falls, and the picture in it swings.
            let fall = c.CreateContainerVisual()?;
            fall.Children()?.InsertAtTop(&v)?;
            let x = d.next() * w;
            m.travel(&fall.cast()?, (x, -side - 4.0), (x + d.between(-0.06, 0.10) * h, h + 4.0), 21.0 - 12.0 * near.sqrt(), d.next())?;
            m.add(&fall)?;
        }
    }
    if s.flash {
        // One soft flash and then a long pause: nothing that flickers.
        let v = whole(0xdfe6ff, 1.0)?;
        let on = format!("Clamp({} * 16 - 9, 0, 1)", part(16.0, 0.0));
        m.follow(&v.cast()?, h!("Opacity"), format!("{on} < 0.1 ? 2 * {on} : 0.222 * (1 - {on})"))?;
        m.add(&v)?;
    }
    Ok(root)
}

pub struct Live {
    hwnd: HWND,
    root: ContainerVisual,
    _target: DesktopWindowTarget,
    clock: CompositionPropertySet,
    began: Instant,
    now: Option<(Scene, ContainerVisual)>,
    /// Fades away, since then.
    old: Vec<(ContainerVisual, Instant)>,
    size: (i32, i32),
}

const FADE: f32 = 1.2;

impl Live {
    pub fn new(gfx: &Gfx) -> Result<Live> {
        unsafe {
            // As the window with the dock: it shows something and the mouse goes through it.
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let hwnd = CreateWindowExW(ex, w!("Static"), w!("Glide live wallpaper"), WS_POPUP, 0, 0, 10, 10, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            let target = gfx.target(hwnd)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            WINDOW.store(hwnd.0 as isize, Relaxed);
            let clock = gfx.compositor.CreatePropertySet()?;
            clock.InsertScalar(h!("t"), 0.0)?;
            Ok(Live { hwnd, root, _target: target, clock, began: Instant::now(), now: None, old: vec![], size: (0, 0) })
        }
    }
    /// Milliseconds to the next `step`; `None`: nothing moves.
    pub fn pace(&self) -> Option<u32> {
        self.now.as_ref().map(|n| pace(&n.0))
    }
    /// Everything moves on to where it is now.
    pub fn step(&mut self) {
        // Counted from anew after some hours, before the numbers get coarse.
        if self.began.elapsed().as_secs() > 4 * 3600 {
            self.began = Instant::now();
        }
        let _ = self.clock.InsertScalar(h!("t"), self.began.elapsed().as_secs_f32());
    }
    pub fn empty(&self) -> bool {
        self.now.is_none() && self.old.is_empty()
    }
    /// Another scene fades in over the one before; `None`: nothing. Cheap if it is the same one.
    pub fn show(&mut self, gfx: &Gfx, want: Option<Scene>, screen: RECT, scale: f32) -> Result<()> {
        let size = (screen.right - screen.left, screen.bottom - screen.top);
        self.old.retain(|(v, at)| {
            let over = at.elapsed().as_secs_f32() > FADE;
            if over {
                let _ = self.root.Children().and_then(|c| c.Remove(v));
            }
            !over
        });
        if self.now.as_ref().map(|n| n.0) != want || (want.is_some() && self.size != size) {
            if let Some((_, v)) = self.now.take() {
                self.fade(gfx, &v, 0.0)?;
                self.old.push((v, Instant::now()));
            }
            if let Some(s) = want {
                self.size = size;
                unsafe { SetWindowPos(self.hwnd, None, screen.left, screen.top, size.0, size.1, SWP_NOACTIVATE | SWP_NOZORDER)? };
                let v = build(gfx, &s, (size.0 as f32, size.1 as f32), scale, &self.clock)?;
                v.SetOpacity(0.0)?;
                self.root.Children()?.InsertAtTop(&v)?;
                self.fade(gfx, &v, 1.0)?;
                self.now = Some((s, v));
                // What painting needed is of no use any more.
                gfx.trim();
            }
        }
        let show = !self.empty();
        unsafe {
            if show != IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
        if show {
            widgets::sink(self.hwnd, HWND::default());
        }
        Ok(())
    }
    fn fade(&self, gfx: &Gfx, v: &ContainerVisual, to: f32) -> Result<()> {
        let k = gfx.compositor.CreateScalarKeyFrameAnimation()?;
        k.InsertKeyFrame(1.0, to)?;
        k.SetDuration(secs(FADE))?;
        v.StartAnimation(h!("Opacity"), &k)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        WINDOW.store(0, Relaxed);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_follows_the_weather() {
        assert_eq!(scene(0, Some((61, true))), None);
        // No town yet, or no answer: the wallpaper stays as it is.
        assert_eq!(scene(WEATHER, None), None);
        let s = |code, day| scene(WEATHER, Some((code, day))).unwrap();
        assert!(s(61, true).rain > 0 && s(73, true).snow > 0 && s(95, false).flash && s(45, true).fog);
        assert!(s(0, true).sun && s(0, true).stars == 0 && s(0, false).stars > 0 && !s(0, false).sun);
        for code in 0..=99 {
            for day in [true, false] {
                assert_ne!(s(code, day), Scene::default(), "{code}");
            }
        }
        for i in 2..NAMES.len() as u8 {
            assert!(scene(i, None).is_some());
        }
        assert_eq!(scene(NAMES.len() as u8, None), None);
    }

    #[test]
    fn noise_is_even() {
        let all: Vec<f32> = (0..4000).map(|i| noise(i as f32 * 0.37, i as f32 * 0.11, 5)).collect();
        assert!(all.iter().all(|v| (0.0..=1.0).contains(v)));
        let mid = all.iter().sum::<f32>() / all.len() as f32;
        assert!((0.4..0.6).contains(&mid), "{mid}");
    }
}
