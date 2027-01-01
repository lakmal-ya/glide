//! The Windows key. The hook has a thread to itself and does nothing but run a small state
//! machine: Windows silently removes hooks that are slow to answer.
use crate::app::{post, Msg};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hot {
    Start,
    Quick,
    Home,
    Desktop,
    VolumeUp,
    VolumeDown,
    Mute,
    Tasks,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    Pass,
    Eat,
    /// Swallow this release of Win, then send a meaningless key and the release again,
    /// so Windows does not open its own Start.
    Mask,
}

#[derive(Default)]
struct Machine {
    win: bool,
    alone: bool,
    took: bool,
    eaten: Vec<u16>,
}

const LWIN: u16 = VK_LWIN.0;
const RWIN: u16 = VK_RWIN.0;

impl Machine {
    /// `win_held` is what Windows says: releases get lost behind the lock screen.
    /// `plain` means no Ctrl, Alt or Shift.
    fn key(&mut self, vk: u16, down: bool, win_held: bool, plain: bool) -> (Verdict, Option<Hot>) {
        if vk == LWIN || vk == RWIN {
            if down {
                if !self.win || !win_held {
                    (self.win, self.alone, self.took) = (true, plain, false);
                }
                return (Verdict::Pass, None);
            }
            let (was, alone, took) = (self.win, self.alone, self.took);
            self.win = false;
            return match (was, alone, took) {
                (true, true, _) => (Verdict::Mask, Some(Hot::Start)),
                (true, false, true) => (Verdict::Mask, None),
                _ => (Verdict::Pass, None),
            };
        }
        if !down {
            // A release goes where its press went.
            let before = self.eaten.len();
            self.eaten.retain(|k| *k != vk);
            return (if self.eaten.len() < before { Verdict::Eat } else { Verdict::Pass }, None);
        }
        if self.win && !win_held {
            self.win = false;
        }
        let repeat = self.eaten.contains(&vk);
        let hot = match VIRTUAL_KEY(vk) {
            VK_VOLUME_UP => Some(Hot::VolumeUp),
            VK_VOLUME_DOWN => Some(Hot::VolumeDown),
            VK_VOLUME_MUTE => Some(Hot::Mute),
            VK_A if self.win && plain => Some(Hot::Quick),
            VK_N if self.win && plain => Some(Hot::Home),
            VK_S if self.win && plain => Some(Hot::Start),
            VK_D if self.win && plain => Some(Hot::Desktop),
            _ => None,
        };
        self.alone = false;
        let Some(hot) = hot else { return (Verdict::Pass, None) };
        self.took |= self.win;
        if !repeat {
            self.eaten.push(vk);
        }
        let again = matches!(hot, Hot::VolumeUp | Hot::VolumeDown);
        (Verdict::Eat, (!repeat || again).then_some(hot))
    }

    /// Ctrl+Shift+Esc is pressed: ours, and Windows does not hear of it.
    fn tasks(&mut self) -> Option<Hot> {
        self.alone = false;
        let vk = VK_ESCAPE.0;
        if self.eaten.contains(&vk) {
            return None;
        }
        self.eaten.push(vk);
        Some(Hot::Tasks)
    }
}

/// Off: every key goes where it always went.
static ON: AtomicBool = AtomicBool::new(false);
static STARTED: Once = Once::new();

pub fn take(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if on {
        STARTED.call_once(start);
    }
}

pub const OURS: usize = 0x611D_E000;

pub fn press(keys: &[(VIRTUAL_KEY, bool)]) {
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|(vk, down)| {
            let mut flags = if *down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
            if *vk == VK_LWIN || *vk == VK_RWIN {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: *vk, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } }
        })
        .collect();
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

/// A key without a meaning. Also tells Windows that we had the last input, which it wants
/// to see before it lets a window come to the front.
pub const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

thread_local!(static MACHINE: RefCell<Machine> = RefCell::default());

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && ON.load(Ordering::Relaxed) {
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if k.dwExtraInfo != OURS {
            let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
            let held = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            let win = held(VK_LWIN) || held(VK_RWIN);
            let plain = !held(VK_CONTROL) && !held(VK_MENU) && !held(VK_SHIFT);
            let vk = k.vkCode as u16;
            let tasks = down && vk == VK_ESCAPE.0 && held(VK_CONTROL) && held(VK_SHIFT) && !held(VK_MENU) && !win;
            let (verdict, hot) = MACHINE.with(|m| if tasks { (Verdict::Eat, m.borrow_mut().tasks()) } else { m.borrow_mut().key(vk, down, win, plain) });
            match hot {
                // Straight from here: the rest of Glide may be what does not answer.
                Some(Hot::Tasks) => crate::tasks::call(),
                Some(h) => post(Msg::Hot(h)),
                None => {}
            }
            match verdict {
                Verdict::Pass => {}
                Verdict::Eat => return LRESULT(1),
                Verdict::Mask => {
                    press(&[(NOTHING, true), (NOTHING, false), (VIRTUAL_KEY(vk), false)]);
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

fn start() {
    std::thread::spawn(|| unsafe {
        let _ = windows::Win32::System::Threading::SetThreadPriority(
            windows::Win32::System::Threading::GetCurrentThread(),
            windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST,
        );
        let Ok(_hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) else { return };
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const E: u16 = VK_E.0;
    const A: u16 = VK_A.0;

    #[test]
    fn win_alone_opens_start() {
        let mut m = Machine::default();
        assert_eq!(m.key(LWIN, true, false, true), (Verdict::Pass, None));
        assert_eq!(m.key(LWIN, true, true, true), (Verdict::Pass, None)); // held down
        assert_eq!(m.key(LWIN, false, true, true), (Verdict::Mask, Some(Hot::Start)));
    }
    #[test]
    fn other_combinations_stay_with_windows() {
        let mut m = Machine::default();
        m.key(LWIN, true, false, true);
        assert_eq!(m.key(E, true, true, true), (Verdict::Pass, None));
        assert_eq!(m.key(E, false, true, true), (Verdict::Pass, None));
        assert_eq!(m.key(LWIN, true, true, true), (Verdict::Pass, None)); // repeat after the combination
        assert_eq!(m.key(LWIN, false, true, true), (Verdict::Pass, None));
    }
    #[test]
    fn our_combination_is_taken_whole() {
        let mut m = Machine::default();
        m.key(LWIN, true, false, true);
        assert_eq!(m.key(A, true, true, true), (Verdict::Eat, Some(Hot::Quick)));
        assert_eq!(m.key(A, true, true, true), (Verdict::Eat, None)); // repeat
        assert_eq!(m.key(LWIN, false, true, true), (Verdict::Mask, None));
        assert_eq!(m.key(A, false, false, true), (Verdict::Eat, None)); // let go after Win
        assert_eq!(m.key(A, true, false, true), (Verdict::Pass, None));
    }
    #[test]
    fn win_shift_a_is_not_ours() {
        let mut m = Machine::default();
        m.key(LWIN, true, false, true);
        assert_eq!(m.key(A, true, true, false), (Verdict::Pass, None));
    }
    #[test]
    fn ctrl_win_does_not_open_start() {
        let mut m = Machine::default();
        m.key(LWIN, true, false, false);
        assert_eq!(m.key(LWIN, false, true, false), (Verdict::Pass, None));
    }
    #[test]
    fn release_lost_behind_the_lock_screen() {
        let mut m = Machine::default();
        m.key(LWIN, true, false, true);
        assert_eq!(m.key(A, true, false, true), (Verdict::Pass, None));
    }
    #[test]
    fn ctrl_shift_esc_opens_one_window_and_is_taken_whole() {
        let mut m = Machine::default();
        let esc = VK_ESCAPE.0;
        assert_eq!(m.tasks(), Some(Hot::Tasks));
        assert_eq!(m.tasks(), None); // held down
        assert_eq!(m.key(esc, false, false, false), (Verdict::Eat, None));
        // Esc alone and Ctrl+Esc stay where they were.
        assert_eq!(m.key(esc, true, false, true), (Verdict::Pass, None));
        assert_eq!(m.key(esc, false, false, true), (Verdict::Pass, None));
        assert_eq!(m.key(esc, true, false, false), (Verdict::Pass, None));
    }
    #[test]
    fn volume_repeats() {
        let mut m = Machine::default();
        let up = VK_VOLUME_UP.0;
        assert_eq!(m.key(up, true, false, true), (Verdict::Eat, Some(Hot::VolumeUp)));
        assert_eq!(m.key(up, true, false, true), (Verdict::Eat, Some(Hot::VolumeUp)));
        assert_eq!(m.key(up, false, false, true), (Verdict::Eat, None));
    }
}
