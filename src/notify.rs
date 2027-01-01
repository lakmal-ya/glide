//! What other programs tell through Windows, for the island in the menu bar.
//!
//! Windows keeps the messages in a file and hands them out when asked. It tells only packaged
//! programs of a new one, and says late that the file changed. So the time of the file is looked
//! at twice a second, which costs next to nothing, and Windows is asked only after a change.
use crate::app::{post, Msg};
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    pub id: u32,
    /// The id of the program, as in the dock.
    pub app: String,
    pub name: String,
    pub title: String,
    /// At most two lines.
    pub body: Vec<String>,
    pub hint: Option<crate::hint::Hint>,
    /// The AI gave the reminder its name.
    pub named: bool,
}

fn read(n: &UserNotification) -> Result<Notice> {
    let all = n.Notification()?.Visual()?;
    // Older programs use one of the older forms.
    let texts = all.GetBinding(&KnownNotificationBindings::ToastGeneric()?).or_else(|_| all.Bindings()?.GetAt(0))?.GetTextElements()?;
    let mut texts = texts.into_iter().filter_map(|t| t.Text().ok()).map(|t| t.to_string()).filter(|t| !t.trim().is_empty());
    let app = n.AppInfo();
    Ok(Notice {
        id: n.Id()?,
        app: app.as_ref().ok().and_then(|a| a.AppUserModelId().ok()).map(|a| a.to_string()).unwrap_or_default(),
        name: app.as_ref().ok().and_then(|a| a.DisplayInfo().ok()?.DisplayName().ok()).map(|a| a.to_string()).unwrap_or_default(),
        title: texts.next().unwrap_or_default(),
        body: texts.collect(),
        ..Default::default()
    })
}

/// Do not disturb is on, a game or a presentation has the screen.
pub fn quiet() -> bool {
    let mode = ToastNotificationManager::GetDefault().and_then(|m| m.NotificationMode()).unwrap_or_default();
    let screen = unsafe { SHQueryUserNotificationState() }.unwrap_or(QUNS_ACCEPTS_NOTIFICATIONS);
    hush(mode, screen)
}

/// The screen is locked, or it belongs to somebody else.
pub fn away() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_NOT_PRESENT)
}

/// Without its taskbar Windows takes a maximised window for a film and lets nothing but alarms
/// through. That is not what somebody chose, so it does not count; what fills the screen for
/// real hides the island anyway.
fn hush(mode: ToastNotificationMode, screen: QUERY_USER_NOTIFICATION_STATE) -> bool {
    match mode {
        _ if [QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&screen) => true,
        ToastNotificationMode::Unrestricted => false,
        ToastNotificationMode::AlarmsOnly => screen != QUNS_BUSY,
        _ => true,
    }
}

fn all(l: &UserNotificationListener) -> Result<Vec<UserNotification>> {
    Ok(l.GetNotificationsAsync(NotificationKinds::Toast)?.join()?.into_iter().collect())
}

fn run() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let l = UserNotificationListener::Current()?;
    if l.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
        return Ok(());
    }
    let file = std::env::var("LOCALAPPDATA").unwrap_or_default() + r"\Microsoft\Windows\Notifications\wpndatabase.db-wal";
    // Asked through an open file: what the folder says is old.
    let stamp = || std::fs::File::open(&file).and_then(|f| f.metadata()).ok().map(|m| (m.last_write_time(), m.file_size()));
    let ids = |v: &[UserNotification]| v.iter().filter_map(|n| n.Id().ok()).collect::<HashSet<u32>>();
    let mut seen = ids(&all(&l)?);
    let (mut was, mut asked) = (stamp(), Instant::now());
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let is = stamp();
        if is == was && asked.elapsed() < Duration::from_secs(60) {
            continue;
        }
        (was, asked) = (is, Instant::now());
        let Ok(now) = all(&l) else { continue };
        let there = ids(&now);
        if there.iter().any(|i| !seen.contains(i)) && !quiet() {
            for n in now.iter().filter(|n| n.Id().is_ok_and(|i| !seen.contains(&i))) {
                if let Ok(n) = read(n) {
                    if !n.title.is_empty() {
                        post(Msg::Notice(n));
                    }
                }
            }
        }
        seen = there;
    }
}

pub fn start() {
    let _ = std::thread::Builder::new().name("notices".into()).spawn(run);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_maximised_window_is_no_film() {
        use ToastNotificationMode as M;
        assert!(!hush(M::Unrestricted, QUNS_ACCEPTS_NOTIFICATIONS));
        assert!(!hush(M::AlarmsOnly, QUNS_BUSY));
        assert!(hush(M::AlarmsOnly, QUNS_ACCEPTS_NOTIFICATIONS));
        assert!(hush(M::PriorityOnly, QUNS_BUSY));
        assert!(hush(M::Unrestricted, QUNS_RUNNING_D3D_FULL_SCREEN));
    }
    #[test]
    #[ignore = "asks this laptop"]
    fn what_asking_costs() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let l = UserNotificationListener::Current().unwrap();
        let mut t = [0u64; 4].map(|_| windows::Win32::Foundation::FILETIME::default());
        let [a, b, k, u] = &mut t;
        let me = unsafe { windows::Win32::System::Threading::GetCurrentProcess() };
        let mut cpu = || unsafe {
            windows::Win32::System::Threading::GetProcessTimes(me, a, b, k, u).unwrap();
            (k.dwLowDateTime as u64 + u.dwLowDateTime as u64) / 10
        };
        let (c, w) = (cpu(), std::time::Instant::now());
        for _ in 0..200 {
            all(&l).unwrap();
        }
        println!("once: {} us of processor, {:?} in all", (cpu() - c) / 200, w.elapsed() / 200);
    }
}
