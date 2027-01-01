//! Drawing. Glass lives in the system compositor; what is on it is painted with Direct2D,
//! and only when it changes.
//!
//! Direct2D runs on WARP, the software rasteriser of Windows: the pictures are small, and a
//! hardware device could wake the NVIDIA card and keep it awake, which costs battery.
use crate::apps::Image;
use crate::spring::Spring;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::*;
use windows::Foundation::Size;
use windows::Graphics::DirectX::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows::UI::Color;
use windows_numerics::{Matrix3x2, Vector2, Vector3};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn mid(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn inset(&self, by: f32) -> Rect {
        rect(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub fn hex(v: u32) -> Rgba {
        let c = |s: u32| (v >> s & 255) as f32 / 255.0;
        Rgba(c(16), c(8), c(0), 1.0)
    }
    pub fn a(self, a: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, self.3 * a)
    }
    fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0, g: self.1, b: self.2, a: self.3 }
    }
    pub fn ui(self) -> Color {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color { A: b(self.3), R: b(self.0), G: b(self.1), B: b(self.2) }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Face {
    size: u32,
    weight: i32,
    align: u8,
    symbols: bool,
}

pub struct Gfx {
    pub compositor: Compositor,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    surfaces: RefCell<(CompositionGraphicsDevice, ID3D11Device)>,
    formats: RefCell<HashMap<Face, IDWriteTextFormat>>,
    bitmaps: RefCell<HashMap<usize, (ID2D1Bitmap1, Image)>>,
}

fn device(factory: &ID2D1Factory1, c: &Compositor) -> Result<(CompositionGraphicsDevice, ID3D11Device)> {
    unsafe {
        let mut d3d = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None)?;
        let d3d = d3d.ok_or(Error::from(E_FAIL))?;
        let d2d = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
        Ok((c.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&d2d)?, d3d))
    }
}

impl Gfx {
    pub fn new() -> Result<Rc<Gfx>> {
        unsafe {
            let compositor = Compositor::new()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            Ok(Rc::new(Gfx {
                surfaces: RefCell::new(device(&factory, &compositor)?),
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                compositor,
                factory,
                formats: RefCell::default(),
                bitmaps: RefCell::default(),
            }))
        }
    }
    /// True if the device was lost and everything has to be painted again.
    pub fn recover(&self) -> bool {
        if unsafe { self.surfaces.borrow().1.GetDeviceRemovedReason() }.is_ok() {
            return false;
        }
        self.bitmaps.borrow_mut().clear();
        device(&self.factory, &self.compositor).map(|d| *self.surfaces.borrow_mut() = d).is_ok()
    }
    /// Give back what was only needed while something moved.
    pub fn trim(&self) {
        let s = self.surfaces.borrow();
        let _ = s.0.Trim();
        if let Ok(d) = s.1.cast::<IDXGIDevice3>() {
            unsafe { d.Trim() };
        }
    }
    pub fn target(&self, hwnd: HWND) -> Result<DesktopWindowTarget> {
        unsafe { self.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, false) }
    }
    fn format(&self, f: Face) -> Result<IDWriteTextFormat> {
        if let Some(t) = self.formats.borrow().get(&f) {
            return Ok(t.clone());
        }
        unsafe {
            let family = if f.symbols { w!("Segoe Fluent Icons") } else { w!("Segoe UI Variable Text") };
            let t = self.write.CreateTextFormat(family, None, DWRITE_FONT_WEIGHT(f.weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, f.size as f32 / 4.0, w!(""))?;
            t.SetTextAlignment([DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING][f.align as usize])?;
            t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if !f.symbols {
                let dots = self.write.CreateEllipsisTrimmingSign(&t)?;
                t.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            }
            self.formats.borrow_mut().insert(f, t.clone());
            Ok(t)
        }
    }
    /// The first of these families that is installed, in the given size.
    pub fn mono(&self, families: &[&str], size: f32, bold: bool, italic: bool) -> Result<IDWriteTextFormat> {
        unsafe {
            let mut all = None;
            self.write.GetSystemFontCollection(&mut all, false)?;
            let there = |name: &str| {
                let (mut i, mut yes) = (0, BOOL(0));
                let _ = all.as_ref().map(|a| a.FindFamilyName(&HSTRING::from(name), &mut i, &mut yes));
                yes.as_bool()
            };
            let name = HSTRING::from(families.iter().copied().find(|f| there(f)).unwrap_or("Consolas"));
            let (w, s) = (if bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL }, if italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL });
            let t = self.write.CreateTextFormat(&name, None, w, s, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
            t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(t)
        }
    }
    /// Width of one character and height of a line.
    pub fn cell(&self, f: &IDWriteTextFormat) -> (f32, f32) {
        let s: Vec<u16> = "MMMMMMMMMM".encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { self.write.CreateTextLayout(&s, f, 4000.0, 100.0).and_then(|l| l.GetMetrics(&mut m)) };
        (m.width / 10.0, m.height)
    }
    /// Frees what was made for a picture that is not shown any more.
    pub fn drop_image(&self, i: &Image) {
        self.bitmaps.borrow_mut().remove(&(std::sync::Arc::as_ptr(&i.px) as usize));
    }
    pub fn text_width(&self, s: &str, size: f32, weight: i32) -> f32 {
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        let f = Face { size: (size * 4.0) as u32, weight, align: 0, symbols: false };
        let _ = self.format(f).and_then(|f| unsafe { self.write.CreateTextLayout(&s, &f, 4000.0, 100.0)?.GetMetrics(&mut m) });
        m.widthIncludingTrailingWhitespace
    }
}

#[cfg(test)]
impl Gfx {
    /// Painted into memory instead of a window: BGRA, `w` * `h` pixels.
    pub fn picture(&self, (w, h): (u32, u32), scale: f32, draw: impl FnOnce(&Painter)) -> Result<Vec<u8>> {
        unsafe {
            let d2d = self.factory.CreateDevice(&self.surfaces.borrow().1.cast::<IDXGIDevice>()?)?;
            let dc: ID2D1DeviceContext = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?.cast()?;
            let size = D2D_SIZE_U { width: w, height: h };
            let kind = |o| D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: o, ..Default::default() };
            let to = dc.CreateBitmap(size, None, 0, &kind(D2D1_BITMAP_OPTIONS_TARGET))?;
            dc.SetTarget(&to);
            dc.BeginDraw();
            dc.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: 0.0, M32: 0.0 });
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            draw(&Painter { dc: dc.clone(), gfx: self });
            dc.EndDraw(None, None)?;
            let read = dc.CreateBitmap(size, None, 0, &kind(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
            read.CopyFromBitmap(None, &to, None)?;
            let m = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let px = (0..h as usize).flat_map(|y| std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), w as usize * 4)).copied().collect();
            read.Unmap()?;
            // Bitmaps belong to the device they were made with.
            self.bitmaps.borrow_mut().clear();
            Ok(px)
        }
    }
}

/// Paints in units of the interface; the scale of the screen is taken care of.
pub struct Painter<'a> {
    dc: ID2D1DeviceContext,
    gfx: &'a Gfx,
}

impl Painter<'_> {
    fn brush(&self, c: Rgba) -> Option<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&c.d2d(), None).ok() }
    }
    pub fn fill(&self, r: Rect, radius: f32, c: Rgba) {
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
        if let Some(b) = self.brush(c) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &b) }
        }
    }
    pub fn stroke(&self, r: Rect, radius: f32, c: Rgba, width: f32) {
        if let Some(b) = self.brush(c) {
            unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &b, width, None) }
        }
    }
    fn write(&self, s: &str, r: Rect, face: Face, c: Rgba) {
        let s: Vec<u16> = s.encode_utf16().collect();
        if let (Some(b), Ok(f)) = (self.brush(c), self.gfx.format(face)) {
            unsafe { self.dc.DrawText(&s, &f, &r.d2d(), &b, D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL) }
        }
    }
    /// Text of a terminal: no clipping, starts exactly at `x`, `y`.
    pub fn run(&self, s: &str, x: f32, y: f32, f: &IDWriteTextFormat, c: Rgba) {
        let s: Vec<u16> = s.encode_utf16().collect();
        if let Some(b) = self.brush(c) {
            let r = D2D_RECT_F { left: x, top: y, right: x + 10_000.0, bottom: y + 100.0 };
            unsafe { self.dc.DrawText(&s, f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL) }
        }
    }
    /// What `f` paints is turned clockwise around a point.
    pub fn turned(&self, angle: f32, (x, y): (f32, f32), f: impl FnOnce()) {
        let (s, c) = angle.sin_cos();
        let mut was = Matrix3x2::default();
        unsafe {
            self.dc.GetTransform(&mut was);
            // Turned first, then put where everything else goes.
            let t = [c, s, -s, c, x - c * x + s * y, y - s * x - c * y];
            let m = |a: f32, b: f32| (a * was.M11 + b * was.M21, a * was.M12 + b * was.M22);
            let (p, q, o) = (m(t[0], t[1]), m(t[2], t[3]), m(t[4], t[5]));
            self.dc.SetTransform(&Matrix3x2 { M11: p.0, M12: p.1, M21: q.0, M22: q.1, M31: o.0 + was.M31, M32: o.1 + was.M32 });
        }
        f();
        unsafe { self.dc.SetTransform(&was) };
    }
    /// What `f` paints is seen only in `r`.
    pub fn clipped(&self, r: Rect, f: impl FnOnce()) {
        unsafe { self.dc.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        f();
        unsafe { self.dc.PopAxisAlignedClip() };
    }
    pub fn width(&self, s: &str, size: f32, weight: i32) -> f32 {
        self.gfx.text_width(s, size, weight)
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: i32, align: Align, c: Rgba) {
        self.write(s, r, Face { size: (size * 4.0) as u32, weight, align: align as u8, symbols: false }, c);
    }
    /// A glyph of Segoe Fluent Icons in the middle of `r`.
    pub fn symbol(&self, code: u32, r: Rect, size: f32, c: Rgba) {
        let s = char::from_u32(code).map(String::from).unwrap_or_default();
        self.write(&s, r, Face { size: (size * 4.0) as u32, weight: 400, align: 1, symbols: true }, c);
    }
    /// With round ends.
    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgba) {
        let round = D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, ..Default::default() };
        if let (Some(brush), Ok(style)) = (self.brush(c), unsafe { self.gfx.factory.CreateStrokeStyle(&round, None) }) {
            unsafe { self.dc.DrawLine(v2(a.0, a.1), v2(b.0, b.1), &brush, width, &style) }
        }
    }
    /// Part of a circle, clockwise from the top.
    pub fn arc(&self, (cx, cy): (f32, f32), radius: f32, part: f32, width: f32, c: Rgba) {
        let part = part.clamp(0.0, 0.9999);
        if part <= 0.0 {
            return;
        }
        let at = |t: f32| {
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            Vector2 { X: cx + radius * s, Y: cy - radius * c }
        };
        let _ = (|| -> Result<()> {
            unsafe {
                let g = self.gfx.factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(at(0.0), D2D1_FIGURE_BEGIN_HOLLOW);
                s.AddArc(&D2D1_ARC_SEGMENT {
                    point: at(part),
                    size: D2D_SIZE_F { width: radius, height: radius },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if part > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                let round = D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, ..Default::default() };
                let style = self.gfx.factory.CreateStrokeStyle(&round, None)?;
                if let Some(b) = self.brush(c) {
                    self.dc.DrawGeometry(&g, &b, width, &style);
                }
                Ok(())
            }
        })();
    }
    /// Pixels as they are, used once: premultiplied BGRA.
    pub fn pixels(&self, px: &[u8], w: u32, h: u32, to: Rect) {
        let p = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        if let Ok(b) = unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as _), w * 4, &p) } {
            unsafe { self.dc.DrawBitmap(&b, Some(&to.d2d()), 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None) };
        }
    }
    pub fn image(&self, i: &Image, r: Rect, radius: f32, opacity: f32) {
        let _ = (|| -> Result<()> {
            unsafe {
                let key = std::sync::Arc::as_ptr(&i.px) as usize;
                let mut all = self.gfx.bitmaps.borrow_mut();
                if !all.contains_key(&key) {
                    if all.len() > 120 {
                        all.clear();
                    }
                    let p = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
                    let b = self.dc.CreateBitmap(D2D_SIZE_U { width: i.w, height: i.h }, Some(i.px.as_ptr() as _), i.w * 4, &p)?;
                    // The picture is kept too, so its address cannot be given to another one.
                    all.insert(key, (b, i.clone()));
                }
                let b = &all[&key].0;
                if radius <= 0.0 {
                    self.dc.DrawBitmap(b, Some(&r.d2d()), opacity, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
                    return Ok(());
                }
                let m = Matrix3x2 { M11: r.w / i.w as f32, M12: 0.0, M21: 0.0, M22: r.h / i.h as f32, M31: r.x, M32: r.y };
                let how = D2D1_BITMAP_BRUSH_PROPERTIES1 { interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, ..Default::default() };
                let brush = self.dc.CreateBitmapBrush(b, Some(&how), Some(&D2D1_BRUSH_PROPERTIES { opacity, transform: m }))?;
                self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &brush);
                Ok(())
            }
        })();
    }
}

/// One painted picture in the compositor.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    surface: Option<CompositionDrawingSurface>,
    px: (i32, i32),
    pub size: (f32, f32),
    pub fade: Spring,
}

impl Layer {
    pub fn new(gfx: &Gfx) -> Result<Layer> {
        let brush = gfx.compositor.CreateSurfaceBrush()?;
        brush.SetStretch(CompositionStretch::None)?;
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&brush)?;
        Ok(Layer { visual, brush, surface: None, px: (0, 0), size: (0.0, 0.0), fade: Spring::new(0.0, 28.0, 1.0) })
    }
    pub fn brush(&self) -> &CompositionSurfaceBrush {
        &self.brush
    }
    pub fn paint(&mut self, gfx: &Gfx, (w, h): (f32, f32), scale: f32, draw: impl FnOnce(&Painter)) -> Result<()> {
        let px = ((w * scale).ceil().max(1.0) as i32, (h * scale).ceil().max(1.0) as i32);
        let new = match &self.surface {
            Some(s) if self.px == px => s.clone(),
            _ => {
                let size = Size { Width: px.0 as f32, Height: px.1 as f32 };
                gfx.surfaces.borrow().0.CreateDrawingSurface(size, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?
            }
        };
        unsafe {
            let s: ICompositionDrawingSurfaceInterop = new.cast()?;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = s.BeginDraw(None, &mut at)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: at.x as f32, M32: at.y as f32 });
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.Clear(None);
            draw(&Painter { dc, gfx });
            s.EndDraw()?;
        }
        if self.px != px || self.surface.is_none() {
            self.brush.SetSurface(&new)?;
            self.visual.SetSize(Vector2 { X: px.0 as f32, Y: px.1 as f32 })?;
            self.px = px;
            self.surface = Some(new);
        }
        self.size = (w, h);
        Ok(())
    }
}

pub struct Look {
    pub tint: Rgba,
    pub rim: Rgba,
    /// Light from above lies on it.
    pub shiny: bool,
}

/// A piece of glass: shadow, blurred background, tint, rim and what is written on it.
/// All of them follow springs.
pub struct Glass {
    pub root: ContainerVisual,
    shadow: SpriteVisual,
    body: ContainerVisual,
    clip: RectangleClip,
    back: SpriteVisual,
    tint: SpriteVisual,
    tint_brush: CompositionColorBrush,
    shine: SpriteVisual,
    slot: ContainerVisual,
    rim: ShapeVisual,
    rim_shape: CompositionRoundedRectangleGeometry,
    /// Bright where the light comes from and where it leaves.
    rim_stops: [CompositionColorGradientStop; 4],
    x: Spring,
    y: Spring,
    w: Spring,
    h: Spring,
    r: Spring,
    layer: Option<(u32, Layer)>,
    leaving: Vec<Layer>,
    kind: Kind,
    seen: Spring,
    /// Something on it moves, so it must not jump from pixel to pixel.
    pub live: bool,
    /// The point it grows out of and goes back into, such as an icon in the dock.
    pub from: Option<(f32, f32)>,
    /// How small it is when it begins to come.
    pub least: f32,
    /// Pressed: it gives way and lights up from inside, around this point.
    press: Spring,
    glow: Option<(SpriteVisual, (f32, f32))>,
    /// Not even blurred, though without an edge that bends.
    pub clear: bool,
    /// No glass at all, only what is written on it.
    pub bare: bool,
    beat: Option<Beat>,
    /// The bent edge, and for which place it was made: left, top, width, height, corner.
    lens: Option<(Layer, [i32; 5])>,
}

/// Small bars that dance while music plays. The compositor moves them; Glide sleeps meanwhile.
struct Beat {
    root: ContainerVisual,
    /// From the right edge and from the top, to the middle.
    at: (f32, f32),
    color: Rgba,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// What is on it may stand out over the top edge.
    Dock,
    /// Along the edge of the screen: no shadow, no rim.
    Bar,
    /// Comes and goes.
    Panel,
}

const SHADOW: f32 = 28.0;
const SHADOW_CORNER: f32 = 26.0;

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn shadow_brush(gfx: &Gfx) -> Result<CompositionNineGridBrush> {
    // Rings of black that add up to a soft edge; drawn once and stretched from the middle.
    let side = (SHADOW + SHADOW_CORNER) * 2.0 + 4.0;
    let mut l = Layer::new(gfx)?;
    l.paint(gfx, (side, side), 1.0, |p| {
        let rings = SHADOW as i32;
        for i in 0..rings {
            let t = i as f32 / rings as f32;
            p.fill(rect(0.0, 0.0, side, side).inset(i as f32), SHADOW + SHADOW_CORNER - i as f32, Rgba(0.0, 0.0, 0.0, 0.028 * t * t));
        }
    })?;
    let b = gfx.compositor.CreateNineGridBrush()?;
    l.brush.SetStretch(CompositionStretch::Fill)?;
    b.SetSource(&l.brush)?;
    b.SetInsets(SHADOW + SHADOW_CORNER)?;
    Ok(b)
}

impl Glass {
    pub fn new(gfx: &Gfx, at: Rect, kind: Kind) -> Result<Glass> {
        let c = &gfx.compositor;
        let (root, body, slot) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let (shadow, back, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        shadow.SetBrush(&shadow_brush(gfx)?)?;
        back.SetBrush(&c.CreateHostBackdropBrush()?)?;
        let tint_brush = c.CreateColorBrush()?;
        tint.SetBrush(&tint_brush)?;
        let shine = c.CreateSpriteVisual()?;
        let light = c.CreateLinearGradientBrush()?;
        light.SetStartPoint(v2(0.0, 0.0))?;
        light.SetEndPoint(v2(0.0, 1.0))?;
        for (at, much) in [(0.0, 0.13), (0.45, 0.025), (0.8, 0.0), (1.0, 0.05)] {
            light.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, Rgba(1.0, 1.0, 1.0, much).ui())?)?;
        }
        shine.SetBrush(&light)?;
        shine.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        shine.SetIsVisible(false)?;
        tint.Children()?.InsertAtTop(&shine)?;
        let clip = c.CreateRectangleClip()?;
        body.SetClip(&clip)?;
        let rim = c.CreateShapeVisual()?;
        let rim_shape = c.CreateRoundedRectangleGeometry()?;
        let rim_brush = c.CreateLinearGradientBrush()?;
        rim_brush.SetStartPoint(v2(0.0, 0.0))?;
        rim_brush.SetEndPoint(v2(1.0, 1.0))?;
        let stop = |at: f32| -> Result<CompositionColorGradientStop> {
            let s = c.CreateColorGradientStopWithOffsetAndColor(at, Color::default())?;
            rim_brush.ColorStops()?.Append(&s)?;
            Ok(s)
        };
        let rim_stops = [stop(0.0)?, stop(0.38)?, stop(0.62)?, stop(1.0)?];
        let line = c.CreateSpriteShapeWithGeometry(&rim_shape)?;
        line.SetStrokeBrush(&rim_brush)?;
        line.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&line)?;
        for v in [&back.cast::<Visual>()?, &tint.cast()?] {
            body.Children()?.InsertAtTop(v)?;
        }
        if kind != Kind::Bar {
            root.Children()?.InsertAtTop(&shadow)?;
        }
        root.Children()?.InsertAtTop(&body)?;
        if kind == Kind::Dock {
            body.Children()?.InsertAtTop(&rim)?;
            root.Children()?.InsertAtTop(&slot)?;
        } else {
            body.Children()?.InsertAtTop(&slot)?;
            if kind == Kind::Panel {
                body.Children()?.InsertAtTop(&rim)?;
            }
        }
        let seen = Spring::new(if kind == Kind::Panel { 0.0 } else { 1.0 }, 26.0, 1.0);
        let s = |v| Spring::new(v, 19.0, 0.82);
        Ok(Glass { root, shadow, body, clip, back, tint, tint_brush, shine, slot, rim, rim_shape, rim_stops, x: s(at.x), y: s(at.y), w: s(at.w), h: s(at.h), r: s(at.h / 2.0), layer: None, leaving: vec![], kind, seen, live: false, from: None, least: 0.88, press: Spring::new(0.0, 24.0, 0.62), glow: None, clear: false, bare: false, beat: None, lens: None })
    }
    pub fn look(&self, l: &Look) -> Result<()> {
        self.tint_brush.SetColor(l.tint.ui())?;
        self.shine.SetIsVisible(l.shiny)?;
        for (s, much) in self.rim_stops.iter().zip([2.6, 0.75, 0.6, 1.9]) {
            s.SetColor(l.rim.a(much).ui())?;
        }
        Ok(())
    }
    pub fn go(&mut self, r: Rect, radius: f32, now: bool) {
        for (s, v) in [(&mut self.x, r.x), (&mut self.y, r.y), (&mut self.w, r.w), (&mut self.h, r.h), (&mut self.r, radius)] {
            if now {
                s.jump(v);
            } else {
                s.to(v);
            }
        }
    }
    /// Clear, with an edge that bends the wallpaper; `None`: blurred, as Windows does it.
    /// `at` is where the window begins on the screen.
    pub fn bend(&mut self, gfx: &Gfx, wall: Option<&crate::lens::Part>, at: (i32, i32), scale: f32) -> Result<()> {
        let Some(wall) = wall else {
            if let Some((l, _)) = &mut self.lens {
                l.fade.to(0.0);
            }
            return Ok(());
        };
        // It is made for where the glass will rest, except for one that follows the pointer.
        let px = |v: f32| (v * scale).round() as i32;
        let (x, w) = if self.live { (self.x.pos, self.w.pos) } else { (self.x.target(), self.w.target()) };
        let key = [px(x) + at.0, px(self.y.target()) + at.1, px(w).max(1), px(self.h.target()).max(1), px(self.r.target())];
        if self.lens.is_none() {
            let l = Layer::new(gfx)?;
            self.body.Children()?.InsertAbove(&l.visual, &self.back)?;
            self.lens = Some((l, [0; 5]));
        }
        let (l, was) = self.lens.as_mut().unwrap();
        l.fade.to(1.0);
        if *was != key {
            let [x, y, w, h, r] = key;
            let edge = wall.edge(x, y, w, h, r as f32, scale);
            let size = (w as f32 / scale, h as f32 / scale);
            l.paint(gfx, size, scale, |p| p.pixels(&edge, w as u32, h as u32, rect(0.0, 0.0, size.0, size.1)))?;
            *was = key;
        }
        Ok(())
    }
    /// The wallpaper is another one.
    pub fn unbend(&mut self) {
        if let Some(l) = &mut self.lens {
            l.1 = [0; 5];
        }
    }
    /// The dancing bars: where, and in which colour; `None`: away with them.
    pub fn beat(&mut self, gfx: &Gfx, want: Option<((f32, f32), Rgba)>, scale: f32) -> Result<()> {
        if self.beat.as_ref().map(|b| b.color) != want.map(|w| w.1) {
            if let Some(b) = self.beat.take() {
                self.body.Children()?.Remove(&b.root)?;
            }
        }
        let Some((at, color)) = want else { return Ok(()) };
        if let Some(b) = &mut self.beat {
            b.at = at;
            return Ok(());
        }
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        let brush = c.CreateColorBrushWithColor(color.ui())?;
        let (w, h) = (2.6 * scale, 14.0 * scale);
        for (i, (long, ups)) in [(0.93, [0.3, 0.9, 0.45, 0.75]), (0.71, [0.8, 0.35, 1.0, 0.5]), (0.83, [0.45, 1.0, 0.3, 0.85]), (1.03, [0.7, 0.3, 0.8, 0.4])].into_iter().enumerate() {
            let v = c.CreateSpriteVisual()?;
            v.SetBrush(&brush)?;
            v.SetSize(v2(w, h))?;
            v.SetCenterPoint(Vector3 { X: 0.0, Y: h / 2.0, Z: 0.0 })?;
            v.SetOffset(Vector3 { X: (i as f32 - 1.5) * 4.6 * scale - w / 2.0, Y: -h / 2.0, Z: 0.0 })?;
            let a = c.CreateScalarKeyFrameAnimation()?;
            for (k, u) in ups.iter().chain(&ups[..1]).enumerate() {
                a.InsertKeyFrame(k as f32 / 4.0, *u)?;
            }
            a.SetDuration(std::time::Duration::from_secs_f32(long * 1.6).into())?;
            a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            v.StartAnimation(h!("Scale.Y"), &a)?;
            root.Children()?.InsertAtTop(&v)?;
        }
        self.body.Children()?.InsertAtTop(&root)?;
        self.beat = Some(Beat { root, at, color });
        Ok(())
    }
    /// Follow something that has springs of its own.
    pub fn follow(&mut self, x: f32, w: f32) {
        self.x.jump(x);
        self.w.jump(w);
    }
    pub fn show(&mut self, on: bool) {
        // It pops open with a little swing, and goes without one.
        if on {
            self.seen.tune(if self.least < 0.5 { 16.0 } else { 19.0 }, 0.74);
        } else {
            self.seen.tune(if self.least < 0.5 { 20.0 } else { 27.0 }, 1.0);
        }
        self.seen.to(on as u32 as f32);
    }
    /// How quickly it goes from one place and size to another, and how much it swings.
    pub fn tune(&mut self, omega: f32, damping: f32) {
        for s in [&mut self.x, &mut self.y, &mut self.w, &mut self.h, &mut self.r] {
            s.tune(omega, damping);
        }
    }
    /// A finger on the glass, at a point of the window it is in; `None`: it is gone again.
    pub fn press(&mut self, gfx: &Gfx, at: Option<(f32, f32)>) -> Result<()> {
        let at = at.filter(|_| !self.bare);
        self.press.to(at.is_some() as u32 as f32);
        let Some((x, y)) = at else { return Ok(()) };
        let at = (x - self.x.pos, y - self.y.pos);
        if let Some(g) = &mut self.glow {
            g.1 = at;
            return Ok(());
        }
        let c = &gfx.compositor;
        let (v, b) = (c.CreateSpriteVisual()?, c.CreateRadialGradientBrush()?);
        for (at, much) in [(0.0, 0.34), (0.45, 0.13), (1.0, 0.0)] {
            b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(at, Rgba(1.0, 1.0, 1.0, much).ui())?)?;
        }
        v.SetBrush(&b)?;
        v.SetOpacity(0.0)?;
        // Below what is written on it.
        self.body.Children()?.InsertAbove(&v, &self.tint)?;
        self.glow = Some((v, at));
        Ok(())
    }
    pub fn shown(&self) -> bool {
        self.seen.target() > 0.5
    }
    /// Nothing of it can be seen.
    pub fn gone(&self) -> bool {
        self.seen.pos < 0.02
    }
    /// How large it is on its way in or out, around which point, and how solid.
    fn way(&self) -> (f32, (f32, f32), f32) {
        let (seen, solid) = (self.seen.pos.max(0.0), (self.seen.pos * 1.8).clamp(0.0, 1.0));
        match self.from {
            Some(p) => (mix(self.least, 1.0, seen), p, solid),
            None => (mix(self.least, 1.0, seen), (self.x.pos + self.w.pos / 2.0, self.y.pos + self.h.pos / 2.0), solid),
        }
    }
    /// Where a part of the content is on the screen right now, and how solid.
    pub fn now(&self, r: Rect) -> (Rect, f32) {
        let ((s, p, o), at) = (self.way(), self.origin());
        (rect(p.0 + (at.0 + r.x - p.0) * s, p.1 + (at.1 + r.y - p.1) * s, r.w * s, r.h * s), o)
    }
    pub fn target(&self) -> Rect {
        rect(self.x.target(), self.y.target(), self.w.target(), self.h.target())
    }
    /// Its left edge right now.
    pub fn left(&self) -> f32 {
        self.x.pos
    }
    pub fn radius(&self) -> f32 {
        self.r.target()
    }
    /// Where the content starts right now: centred, hanging from the top edge or, in the dock,
    /// standing on the bottom edge.
    pub fn origin(&self) -> (f32, f32) {
        let (w, h) = self.layer.as_ref().map_or((0.0, 0.0), |l| l.1.size);
        (self.x.pos + (self.w.pos - w) / 2.0, if self.kind == Kind::Dock { self.y.pos + self.h.pos - h } else { self.y.pos })
    }
    /// Paint the content. Another `kind` fades in over the one before.
    pub fn paint(&mut self, gfx: &Gfx, kind: u32, size: (f32, f32), scale: f32, draw: impl FnOnce(&Painter)) -> Result<()> {
        if self.layer.as_ref().map(|l| l.0) != Some(kind) {
            let mut new = Layer::new(gfx)?;
            new.fade.to(1.0);
            self.slot.Children()?.InsertAtTop(&new.visual)?;
            if let Some((_, mut old)) = self.layer.replace((kind, new)) {
                old.fade.to(0.0);
                self.leaving.push(old);
            }
        }
        self.layer.as_mut().unwrap().1.paint(gfx, size, scale, draw)
    }
    /// The device is gone, and every surface with it.
    pub fn forget(&mut self, gfx: &Gfx) -> Result<()> {
        self.slot.Children()?.RemoveAll()?;
        self.layer = None;
        if let Some((l, _)) = self.lens.take() {
            self.body.Children()?.Remove(&l.visual)?;
        }
        self.leaving.clear();
        self.shadow.SetBrush(&shadow_brush(gfx)?)
    }
    pub fn moving(&self) -> bool {
        ![self.x, self.y, self.w, self.h, self.r, self.seen, self.press].iter().all(Spring::resting) || !self.leaving.is_empty() || self.lens.as_ref().is_some_and(|l| !l.0.fade.resting()) || self.layer.as_ref().is_some_and(|l| !l.1.fade.resting())
    }
    pub fn step(&mut self, dt: f32) {
        for s in [&mut self.x, &mut self.y, &mut self.w, &mut self.h, &mut self.r] {
            s.step(dt, 0.1);
        }
        self.seen.step(dt, 0.004);
        self.press.step(dt, 0.004);
        if let Some(l) = &mut self.lens {
            l.0.fade.step(dt, 0.01);
        }
        for l in self.leaving.iter_mut().chain(self.layer.iter_mut().map(|l| &mut l.1)) {
            l.fade.step(dt, 0.01);
        }
        self.leaving.retain(|l| {
            let gone = l.fade.resting();
            if gone {
                let _ = self.slot.Children().and_then(|c| c.Remove(&l.visual));
            }
            !gone
        });
    }
    pub fn apply(&self, scale: f32) -> Result<()> {
        let still = !self.live && self.x.resting() && self.y.resting() && self.w.resting() && self.h.resting();
        // At rest everything sits on whole pixels; on the way it may be in between.
        let snap = |v: f32| if still { (v * scale).round() } else { v * scale };
        let (x, y) = (snap(self.x.pos), snap(self.y.pos));
        let (w, h) = (snap(self.w.pos).max(1.0), snap(self.h.pos).max(1.0));
        let r = (self.r.pos * scale).clamp(0.0, w.min(h) / 2.0);
        self.root.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        // A few pixels, however large it is.
        let flex = 1.0 + (self.press.pos * 7.0 / self.w.pos.max(1.0)).min(0.05);
        if self.kind == Kind::Panel {
            let (s, p, solid) = self.way();
            let s = s * flex;
            self.root.SetOpacity(solid)?;
            self.root.SetCenterPoint(Vector3 { X: p.0 * scale - x, Y: p.1 * scale - y, Z: 0.0 })?;
            self.root.SetScale(Vector3 { X: s, Y: s, Z: 1.0 })?;
        }
        if self.kind == Kind::Dock {
            self.root.SetCenterPoint(Vector3 { X: w / 2.0, Y: h, Z: 0.0 })?;
            self.root.SetScale(Vector3 { X: flex, Y: flex, Z: 1.0 })?;
        }
        if let Some((g, at)) = &self.glow {
            // It spreads while it gets brighter.
            let on = self.press.pos.clamp(0.0, 1.0);
            let side = (170.0 + 130.0 * on) * scale;
            g.SetSize(v2(side, side))?;
            g.SetOffset(Vector3 { X: at.0 * scale - side / 2.0, Y: at.1 * scale - side / 2.0, Z: 0.0 })?;
            g.SetOpacity(on)?;
            g.SetIsVisible(on > 0.002)?;
        }
        if self.kind == Kind::Panel {
            self.shadow.SetIsVisible(!self.bare)?;
            self.back.SetIsVisible(!self.bare)?;
            self.tint.SetIsVisible(!self.bare)?;
            self.rim.SetIsVisible(!self.bare)?;
        }
        let size = v2(w, h);
        self.body.SetSize(size)?;
        self.back.SetSize(size)?;
        self.tint.SetSize(size)?;
        self.rim.SetSize(size)?;
        self.clip.SetRight(w)?;
        self.clip.SetBottom(h)?;
        let c = v2(r, r);
        self.clip.SetTopLeftRadius(c)?;
        self.clip.SetTopRightRadius(c)?;
        self.clip.SetBottomLeftRadius(c)?;
        self.clip.SetBottomRightRadius(c)?;
        self.rim_shape.SetOffset(v2(0.5, 0.5))?;
        self.rim_shape.SetSize(v2(w - 1.0, h - 1.0))?;
        self.rim_shape.SetCornerRadius(v2(r - 0.5, r - 0.5))?;
        let clear = self.lens.as_ref().map_or(0.0, |l| l.0.fade.pos.clamp(0.0, 1.0));
        if let Some((l, _)) = &self.lens {
            l.visual.SetOpacity(clear)?;
        }
        self.back.SetOpacity(1.0 - clear)?;
        self.back.SetIsVisible(clear < 0.99 && !self.clear)?;
        if let Some(b) = &self.beat {
            b.root.SetOffset(Vector3 { X: w - b.at.0 * scale, Y: b.at.1 * scale, Z: 0.0 })?;
        }
        let grow = SHADOW - 6.0;
        self.shadow.SetOffset(Vector3 { X: -grow, Y: -grow + 6.0, Z: 0.0 })?;
        self.shadow.SetSize(v2(w + 2.0 * grow, h + 2.0 * grow))?;
        for l in self.leaving.iter().chain(self.layer.iter().map(|l| &l.1)) {
            let (lw, lh) = (l.size.0 * scale, l.size.1 * scale);
            let (x, y) = ((w - lw) / 2.0, if self.kind == Kind::Dock { h - lh } else { 0.0 });
            l.visual.SetOffset(if still { Vector3 { X: x.round(), Y: y.round(), Z: 0.0 } } else { Vector3 { X: x, Y: y, Z: 0.0 } })?;
            l.visual.SetOpacity(l.fade.pos.clamp(0.0, 1.0))?;
        }
        Ok(())
    }
}
