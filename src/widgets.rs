//! Widgets on the desktop: a window of their own that lies directly on the wallpaper, below
//! everything else. They are painted when what they show changes and somebody can see it.
use crate::app::State;
use crate::gfx::*;
use crate::views::{self, Act, Theme, Ui};
use windows::core::*;
use windows::UI::Composition::ContainerVisual;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLOCK: usize = 0;
pub const CALENDAR: usize = 1;
pub const SYSTEM: usize = 2;
pub const MUSIC: usize = 3;
pub const AI: usize = 4;
pub const COUNT: usize = 5;
const GAP: f32 = 16.0;
const EDGE: f32 = 22.0;
pub const SMALL: f32 = 164.0;
pub const WIDE: f32 = 2.0 * SMALL + GAP;
const LOW: f32 = 104.0;

pub struct Board {
    hwnd: HWND,
    glass: [Glass; COUNT],
    hits: [Vec<(Rect, Act)>; COUNT],
    pub dirty: [bool; COUNT],
    scale: f32,
    _root: ContainerVisual,
    _target: DesktopWindowTarget,
}

/// Where each one goes; `None` if it is not wanted. Small ones share a row.
fn places(on: [bool; COUNT]) -> [Option<Rect>; COUNT] {
    let mut out = [None; COUNT];
    let (mut x, mut y) = (0.0, 0.0);
    for i in [CLOCK, CALENDAR] {
        if on[i] {
            out[i] = Some(rect(EDGE + x, EDGE + y, SMALL, SMALL));
            x += SMALL + GAP;
        }
    }
    if x > 0.0 {
        y += SMALL + GAP;
    }
    for i in [SYSTEM, AI, MUSIC] {
        if on[i] {
            out[i] = Some(rect(EDGE, EDGE + y, WIDE, LOW));
            y += LOW + GAP;
        }
    }
    out
}

fn wanted(s: &State) -> [bool; COUNT] {
    let c = &s.cfg;
    [c.widget_clock, c.widget_calendar, c.widget_system, c.widget_music && s.media.is_some(), c.widget_ai && s.ai.is_some()]
}

impl Board {
    pub fn new(gfx: &Gfx, class: PCWSTR) -> Result<Board> {
        unsafe {
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(ex, class, w!("Glide widgets"), WS_POPUP, 0, 0, 10, 10, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            let on = BOOL(1);
            DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4)?;
            let target = gfx.target(hwnd)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let one = || Glass::new(gfx, rect(0.0, 0.0, SMALL, SMALL), Kind::Panel);
            let glass = [one()?, one()?, one()?, one()?, one()?];
            for g in &glass {
                root.Children()?.InsertAtTop(&g.root)?;
            }
            Ok(Board { hwnd, glass, hits: Default::default(), dirty: [true; COUNT], scale: 1.0, _root: root, _target: target })
        }
    }
    /// For pictures: over the open windows.
    pub fn raise(&self) {
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    pub fn look(&mut self, t: &Theme) {
        for g in &self.glass {
            let _ = g.look(&Look { tint: t.tint, rim: t.rim });
        }
        self.dirty = [true; COUNT];
    }
    /// On the main screen, at the right or the left below the menu bar.
    pub fn place(&mut self, screen: RECT, scale: f32, left: bool) {
        self.scale = scale;
        let px = |v: f32| (v * scale).round() as i32;
        let (w, h) = (px(WIDE + 2.0 * EDGE), px(SMALL + 3.0 * LOW + 4.0 * GAP + 2.0 * EDGE));
        let x = if left { screen.left } else { screen.right - w };
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, x, screen.top + px(views::BAR), w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.sink();
        self.dirty = [true; COUNT];
    }
    /// Directly above the desktop, also while "Show desktop" has brought that to the front.
    pub fn sink(&self) {
        unsafe {
            let holds_icons = |h: HWND| FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok();
            let mut desktop = FindWindowW(w!("Progman"), None).ok().filter(|h| holds_icons(*h));
            let mut last = None;
            while desktop.is_none() {
                let Ok(h) = FindWindowExW(None, last, w!("WorkerW"), None) else { break };
                desktop = Some(h).filter(|h| holds_icons(*h));
                last = Some(h);
            }
            let Some(desktop) = desktop else { return };
            // The first window above it that counts; the taskbar may lie down there as well.
            let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or_default();
            let mut above = GetWindow(desktop, GW_HWNDPREV).ok();
            while let Some(h) = above.filter(|h| *h == taskbar || !IsWindowVisible(*h).as_bool()) {
                above = GetWindow(h, GW_HWNDPREV).ok();
            }
            if above != Some(self.hwnd) {
                let _ = SetWindowPos(self.hwnd, Some(above.unwrap_or(HWND_TOP)), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
    pub fn moving(&self) -> bool {
        self.glass.iter().any(Glass::moving)
    }
    pub fn step(&mut self, dt: f32) {
        for g in &mut self.glass {
            g.step(dt);
            let _ = g.apply(self.scale);
        }
    }
    pub fn forget(&mut self, gfx: &Gfx) {
        self.glass.iter_mut().for_each(|g| drop(g.forget(gfx)));
        self.dirty = [true; COUNT];
    }
    pub fn paint(&mut self, gfx: &Gfx, s: &State, t: Theme, calm: bool) {
        for (i, place) in places(wanted(s)).into_iter().enumerate() {
            let g = &mut self.glass[i];
            g.show(place.is_some());
            let Some(r) = place else {
                self.hits[i].clear();
                self.dirty[i] = false;
                continue;
            };
            let fresh = g.gone();
            g.go(r, 24.0, calm || fresh);
            if std::mem::take(&mut self.dirty[i]) {
                let mut hits = vec![];
                let _ = g.paint(gfx, 0, (r.w, r.h), self.scale, |p| {
                    let mut ui = Ui { p, s, t, hits: vec![], hover: None };
                    match i {
                        CLOCK => ui.clock(),
                        CALENDAR => ui.small_month(),
                        SYSTEM => ui.rings(),
                        AI => ui.tokens(),
                        _ => ui.player(),
                    }
                    hits = ui.hits;
                });
                self.hits[i] = hits;
            }
            let _ = g.apply(self.scale);
        }
    }
    pub fn under(&self, x: i32, y: i32) -> Option<Act> {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        (0..COUNT).filter(|i| self.glass[*i].shown()).find_map(|i| {
            let r = self.glass[i].target();
            self.hits[i].iter().rev().find(|h| h.0.has(x - r.x, y - r.y)).map(|h| h.1.clone())
        })
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widgets_close_up() {
        let p = places([true; COUNT]);
        assert_eq!(p[CALENDAR].unwrap().x, EDGE + SMALL + GAP);
        assert_eq!(p[MUSIC].unwrap().bottom(), EDGE + SMALL + 3.0 * (LOW + GAP));
        let p = places([false, true, false, true, false]);
        assert_eq!(p[CALENDAR].unwrap(), rect(EDGE, EDGE, SMALL, SMALL));
        assert_eq!(p[MUSIC].unwrap().y, EDGE + SMALL + GAP);
        assert_eq!(places([false, false, true, false, false])[SYSTEM].unwrap().y, EDGE);
    }
}
