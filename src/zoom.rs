//! Smart zoom: the screen twice as large around the pointer, and back. Windows does it with its own
//! magnifier, so it works over every program and changes nothing in any of them. The point under the
//! pointer stays where it is; moving the pointer shows the rest. Without Glide it is over at once.
use crate::spring::Spring;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::Magnification::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const LEVEL: f32 = 2.0;
static WANT: AtomicBool = AtomicBool::new(false);
/// Somebody takes care of it.
static RUNS: Mutex<bool> = Mutex::new(false);
/// What Windows says it is. It tells only the thread that made it so.
#[cfg(test)]
static SEEN: Mutex<f32> = Mutex::new(0.0);
#[cfg(test)]
fn see() {
    let (mut l, mut x, mut y) = (0.0, 0, 0);
    if unsafe { MagGetFullscreenTransform(&mut l, &mut x, &mut y) }.as_bool() {
        *SEEN.lock().unwrap() = l;
    }
}

pub fn on() -> bool {
    WANT.load(SeqCst)
}

pub fn set(on: bool) {
    let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
    WANT.store(on, SeqCst);
    if on && !*runs {
        *runs = std::thread::Builder::new().name("zoom".into()).spawn(|| run(LEVEL)).is_ok();
    }
}

/// What lies left of and above the picture then, so that the pointer stays on its point.
fn offset(at: (i32, i32), level: f32) -> (i32, i32) {
    let one = |p: i32| (p as f32 * (1.0 - 1.0 / level)).round() as i32;
    (one(at.0), one(at.1))
}

/// Windows is told to show no animations.
fn still() -> bool {
    let mut on = windows::core::BOOL::from(true);
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok() && !on.as_bool()
}

fn run(most: f32) {
    unsafe {
        let ok = MagInitialize().as_bool();
        let calm = still();
        let mut level = Spring::new(1.0, 15.0, 1.0);
        let (mut last, mut shown) = (Instant::now(), None);
        while ok {
            let to = if on() { most } else { 1.0 };
            level.to(to);
            if calm {
                level.jump(to);
            }
            let moves = !level.resting();
            level.step(last.elapsed().as_secs_f32().min(0.05), 0.001);
            last = Instant::now();
            if level.resting() && level.pos == 1.0 {
                let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
                // Wanted again in this very moment.
                if on() {
                    continue;
                }
                let _ = MagSetFullscreenTransform(1.0, 0, 0);
                #[cfg(test)]
                see();
                let _ = MagUninitialize();
                *runs = false;
                return;
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let (x, y) = offset((p.x, p.y), level.pos);
            let now = Some((level.pos.to_bits(), x, y));
            if now != shown {
                if !MagSetFullscreenTransform(level.pos, x, y).as_bool() {
                    break;
                }
                shown = now;
                #[cfg(test)]
                see();
            }
            if moves {
                let _ = DwmFlush();
            } else {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
        if ok {
            let _ = MagSetFullscreenTransform(1.0, 0, 0);
            let _ = MagUninitialize();
        }
        let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
        WANT.store(false, SeqCst);
        *runs = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_point_under_the_pointer_stays() {
        for at in [(0, 0), (1919, 1079), (700, 300)] {
            let (x, y) = offset(at, 2.0);
            // Where it is drawn: as far from the corner as before.
            assert!(((at.0 - x) * 2 - at.0).abs() <= 1 && ((at.1 - y) * 2 - at.1).abs() <= 1, "{at:?}");
            assert_eq!(offset(at, 1.0), (0, 0));
        }
    }
    #[test]
    #[ignore = "the screen grows a little for a moment"]
    fn windows_lets_us() {
        *RUNS.lock().unwrap() = true;
        WANT.store(true, SeqCst);
        let t = std::thread::spawn(|| run(1.06));
        std::thread::sleep(Duration::from_millis(700));
        let most = *SEEN.lock().unwrap();
        assert!(on(), "it gave up");
        set(false);
        t.join().unwrap();
        assert!((most - 1.06).abs() < 0.01, "{most}");
        assert_eq!(*SEEN.lock().unwrap(), 1.0);
        assert!(!*RUNS.lock().unwrap());
    }
}
