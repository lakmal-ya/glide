//! Clear glass with a thick round edge that bends what is behind it, as a drop of water does.
//!
//! Windows gives a program only a blurred picture of what lies behind it. But behind the widgets,
//! and mostly behind the dock, there is nothing but the wallpaper, and that is a file. So its
//! edge is worked out from there, once, and costs nothing afterwards. The middle is just clear.
use crate::app::{post, Msg};
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

/// A piece of the wallpaper, in pixels of the main screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// BGRX.
    px: Vec<u8>,
}

impl Part {
    /// One colour between the four pixels around.
    fn at(&self, x: f32, y: f32, c: usize) -> f32 {
        let (x, y) = ((x - self.x as f32 - 0.5).clamp(0.0, self.w as f32 - 1.001), (y - self.y as f32 - 0.5).clamp(0.0, self.h as f32 - 1.001));
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f32, y - j as f32);
        let p = |i: usize, j: usize| self.px[(j * self.w as usize + i) * 4 + c] as f32;
        (p(i, j) * (1.0 - u) + p(i + 1, j) * u) * (1.0 - v) + (p(i, j + 1) * (1.0 - u) + p(i + 1, j + 1) * u) * v
    }

    /// The edge of a piece of glass that lies there: premultiplied BGRA, empty in the middle.
    pub fn edge(&self, x: i32, y: i32, w: i32, h: i32, radius: f32, scale: f32) -> Vec<u8> {
        let mut out = vec![0u8; (w * h * 4).max(0) as usize];
        let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
        let r = radius.min(hw).min(hh);
        // How wide the round edge is, and how far it throws the light.
        let band = (20.0 * scale).min(r).min(hh * 0.8).max(1.0);
        let throw = 38.0 * scale;
        for j in 0..h {
            for i in 0..w {
                let (px, py) = (i as f32 + 0.5 - hw, j as f32 + 0.5 - hh);
                let (qx, qy) = (px.abs() - (hw - r), py.abs() - (hh - r));
                let (deep, n) = if qx > 0.0 && qy > 0.0 {
                    let l = qx.hypot(qy).max(0.001);
                    (r - l, (qx / l * px.signum(), qy / l * py.signum()))
                } else if qx > qy {
                    (r - qx, (px.signum(), 0.0))
                } else {
                    (r - qy, (0.0, py.signum()))
                };
                if deep >= band || deep < -1.0 {
                    continue;
                }
                let t = (1.0 - deep / band).clamp(0.0, 1.0);
                // The surface is a quarter of a circle: flat inside, steep at the rim.
                let bend = 1.0 - (1.0 - t * t).sqrt();
                // Light from the upper left; it leaves at the lower right.
                let light = (n.0 * 0.55 + n.1 * 0.83).abs().powi(3);
                let shine = light * t.powi(7) * 120.0 + t.powi(3) * 16.0;
                let solid = (t / 0.25).min(1.0);
                let o = ((j * w + i) * 4) as usize;
                // Blue is bent more than red.
                for (c, more) in [(0, 1.1), (1, 1.0), (2, 0.9)] {
                    let d = bend * throw * more;
                    let v = self.at((x + i) as f32 + 0.5 - n.0 * d, (y + j) as f32 + 0.5 - n.1 * d, c);
                    out[o + c] = ((v * 1.06 + shine).min(255.0) * solid) as u8;
                }
                out[o + 3] = (solid * 255.0) as u8;
            }
        }
        out
    }
}

/// Where a picture of this size goes to fill the screen: its size there, and what is cut off
/// at the left and at the top. Of the height Windows cuts a third at the top, not half.
fn cover((pw, ph): (u32, u32), (w, h): (i32, i32)) -> ((u32, u32), (i32, i32)) {
    let k = (w as f32 / pw as f32).max(h as f32 / ph as f32);
    let (sw, sh) = (((pw as f32 * k).round() as i32).max(w), ((ph as f32 * k).round() as i32).max(h));
    ((sw as u32, sh as u32), ((sw - w) / 2, (sh - h) / 3))
}

/// For a wallpaper without colours.
pub const PLAIN: [u32; 3] = [0x1e1e20, 0xf5f5f7, 0x0a84ff];

fn hsv(h: f32, s: f32, v: f32) -> u32 {
    let f = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u32
    };
    f(5.0) << 16 | f(3.0) << 8 | f(1.0)
}

/// Dark glass, light glass and an accent that go with a picture (BGRX): the glass in the colour
/// there is most of, the accent in the brightest strong one.
fn tone(px: &[u8]) -> [u32; 3] {
    const N: usize = 24;
    let (mut most, mut bright, mut n) = ([0f32; N], [0f32; N], 0f32);
    for p in px.chunks_exact(4) {
        let [b, g, r] = [p[0], p[1], p[2]].map(|c| c as f32 / 255.0);
        let (v, low) = (r.max(g).max(b), r.min(g).min(b));
        let d = v - low;
        n += 1.0;
        if d < 0.06 {
            continue;
        }
        let h = if v == r { ((g - b) / d).rem_euclid(6.0) } else if v == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } / 6.0;
        let i = (h * N as f32) as usize % N;
        most[i] += d / v;
        bright[i] += d * v * v;
    }
    // Colours next to each other count together.
    let top = |a: &[f32; N]| (0..N).map(|i| (i, a[(i + N - 1) % N] * 0.6 + a[i] + a[(i + 1) % N] * 0.6)).max_by(|x, y| x.1.total_cmp(&y.1)).unwrap_or_default();
    let ((glass, much), (accent, _)) = (top(&most), top(&bright));
    if much <= n * 0.04 {
        return PLAIN;
    }
    let hue = |i: usize| (i as f32 + 0.5) / N as f32;
    [hsv(hue(glass), 0.6, 0.24), hsv(hue(glass), 0.13, 0.98), hsv(hue(accent), 0.62, 0.98)]
}

/// These pieces of the wallpaper of the main screen; `None` if it lies there in a way not known here.
fn read((w, h): (i32, i32), want: &[RECT], toned: bool) -> Option<Vec<Part>> {
    unsafe {
        let desk: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let main = (0..desk.GetMonitorDevicePathCount().ok()?).filter_map(|i| desk.GetMonitorDevicePathAt(i).ok()).find(|id| {
            desk.GetMonitorRECT(PCWSTR(id.0)).is_ok_and(|r| r.left == 0 && r.top == 0)
        })?;
        let path = desk.GetWallpaper(PCWSTR(main.0));
        CoTaskMemFree(Some(main.0 as _));
        let path = path.ok().map(|p| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as _));
            s
        });
        // For pictures: over a window that shows another one.
        let path = std::env::var("GLIDE_WALL").ok().filter(|_| std::env::var_os("GLIDE_HOME").is_some()).or(path);
        let wants = want.iter().map(|r| (r.left.max(0), r.top.max(0), (r.right.min(w) - r.left.max(0)).max(2), (r.bottom.min(h) - r.top.max(0)).max(2)));
        let Some(path) = path.filter(|p| !p.is_empty()) else {
            let c = desk.GetBackgroundColor().ok()?.0;
            let one = [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255];
            return Some(wants.map(|(x, y, w, h)| Part { x, y, w, h, px: one.repeat((w * h) as usize) }).collect());
        };
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL).ok()?;
        let frame = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?.GetFrame(0).ok()?;
        let (mut pw, mut ph) = (0, 0);
        frame.GetSize(&mut pw, &mut ph).ok()?;
        if toned {
            let small = wic.CreateBitmapScaler().ok()?;
            small.Initialize(&frame, 64, 40, WICBitmapInterpolationModeFant).ok()?;
            let conv = wic.CreateFormatConverter().ok()?;
            conv.Initialize(&small, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let mut px = vec![0u8; 64 * 40 * 4];
            conv.CopyPixels(std::ptr::null(), 64 * 4, &mut px).ok()?;
            post(Msg::Tone(tone(&px)));
        }
        let (size, cut) = match desk.GetPosition().ok()? {
            DWPOS_FILL => cover((pw.max(1), ph.max(1)), (w, h)),
            DWPOS_STRETCH => ((w as u32, h as u32), (0, 0)),
            _ => return None,
        };
        let scale = wic.CreateBitmapScaler().ok()?;
        scale.Initialize(&frame, size.0, size.1, WICBitmapInterpolationModeFant).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&scale, &GUID_WICPixelFormat32bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        wants
            .map(|(x, y, w, h)| {
                let mut px = vec![0u8; (w * h * 4) as usize];
                let from = WICRect { X: x + cut.0, Y: y + cut.1, Width: w, Height: h };
                conv.CopyPixels(&from, w as u32 * 4, &mut px).ok()?;
                Some(Part { x, y, w, h, px })
            })
            .collect()
    }
}

/// Read them in the background; they come as `Msg::Wall`, and its colours as `Msg::Tone`.
pub fn ask(screen: (i32, i32), want: Vec<RECT>, toned: bool) {
    let _ = std::thread::Builder::new().name("wallpaper".into()).spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        post(Msg::Wall(read(screen, &want, toned).unwrap_or_default().into_iter().map(Arc::new).collect()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_the_screen() {
        assert_eq!(cover((3840, 2400), (1920, 1080)), ((1920, 1200), (0, 40)));
        assert_eq!(cover((1000, 1000), (1920, 1080)), ((1920, 1920), (0, 280)));
        assert_eq!(cover((3840, 2160), (1920, 1080)), ((1920, 1080), (0, 0)));
    }

    #[test]
    fn the_colours_of_a_wallpaper() {
        let (purple, orange, grey) = ([150u8, 30, 90, 255], [60u8, 150, 255, 255], [90u8, 90, 90, 255]);
        let t = tone(&[purple.repeat(700), orange.repeat(300)].concat());
        let [_, r, g, b] = t[0].to_be_bytes();
        assert!(b > r && r > g && b < 70, "purple and dark: {:06x}", t[0]);
        let [_, r, g, b] = t[2].to_be_bytes();
        assert!(r > g && g > b && r > 240, "orange: {:06x}", t[2]);
        assert_eq!(tone(&grey.repeat(500)), PLAIN);
        assert_eq!(tone(&[]), PLAIN);
        assert_eq!((hsv(0.0, 1.0, 1.0), hsv(1.0 / 3.0, 1.0, 1.0), hsv(2.0 / 3.0, 1.0, 1.0)), (0xff0000, 0x00ff00, 0x0000ff));
    }

    #[test]
    fn only_the_edge_is_bent() {
        // It gets brighter to the right.
        let px = (0..100 * 100).flat_map(|i| [(i % 100 * 2) as u8, (i % 100 * 2) as u8, (i % 100 * 2) as u8, 255]).collect();
        let wall = Part { x: 0, y: 0, w: 100, h: 100, px };
        let e = wall.edge(10, 10, 80, 80, 24.0, 1.0);
        let at = |x: usize, y: usize| &e[(y * 80 + x) * 4..][..4];
        assert_eq!(at(40, 40), [0, 0, 0, 0]);
        assert_eq!(at(0, 0)[3], 0); // outside the round corner
        assert_eq!(at(0, 40)[3], 255);
        // At the left edge one sees what lies further right, blue further than red.
        assert!(at(4, 40)[1] as i32 > 2 * 14 + 10);
        assert!(at(4, 40)[0] > at(4, 40)[2]);
    }
}
