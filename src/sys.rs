//! What makes this a laptop: battery, brightness, power mode, refresh rate. And the load.
use crate::app::{post, Msg};
use std::sync::mpsc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Battery {
    pub present: bool,
    pub percent: u8,
    pub plugged: bool,
    pub charging: bool,
    /// Watts going in (positive) or out (negative).
    pub watts: f32,
    /// Minutes until empty or full, if that can be told.
    pub minutes: Option<u32>,
    pub full_mwh: u32,
}

pub fn battery() -> Battery {
    unsafe {
        let mut s = SYSTEM_BATTERY_STATE::default();
        let mut p = SYSTEM_POWER_STATUS::default();
        let _ = GetSystemPowerStatus(&mut p);
        let ok = CallNtPowerInformation(SystemBatteryState, None, 0, Some(&mut s as *mut _ as _), size_of_val(&s) as u32).is_ok();
        if !ok || !s.BatteryPresent || p.BatteryLifePercent > 100 {
            return Battery { plugged: true, ..Default::default() };
        }
        let rate = s.Rate as i32;
        Battery {
            present: true,
            percent: p.BatteryLifePercent,
            plugged: p.ACLineStatus == 1,
            charging: s.Charging,
            watts: if rate.unsigned_abs() > 500_000 { 0.0 } else { rate as f32 / 1000.0 },
            minutes: minutes(rate, s.RemainingCapacity, s.MaxCapacity),
            full_mwh: s.MaxCapacity,
        }
    }
}

fn minutes(rate_mw: i32, left_mwh: u32, full_mwh: u32) -> Option<u32> {
    if rate_mw.unsigned_abs() < 500 || rate_mw.unsigned_abs() > 500_000 {
        return None;
    }
    let way = if rate_mw > 0 { full_mwh.saturating_sub(left_mwh) } else { left_mwh };
    let m = (way as u64 * 60 / rate_mw.unsigned_abs() as u64) as u32;
    (m > 0 && m < 48 * 60).then_some(m)
}

/// What the battery held when it was new, in mWh. Takes a moment; not for the interface thread.
pub fn design_capacity() -> Option<u32> {
    let r = windows::Devices::Power::Battery::AggregateBattery().ok()?.GetReport().ok()?;
    r.DesignCapacityInMilliwattHours().ok()?.Value().ok().filter(|v| *v > 0).map(|v| v as u32)
}

// The built-in panel. Setting the brightness can take a moment, so it has a thread that only
// ever carries out the newest wish.
const QUERY: u32 = 0x0023_0498;
const SET: u32 = 0x0023_049C;

fn lcd(code: u32, input: Option<[u8; 3]>) -> Option<[u8; 3]> {
    unsafe {
        let h = CreateFileW(w!("\\\\.\\LCD"), 0x8000_0000, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let (mut out, mut n) = ([0u8; 3], 0);
        let r = match input {
            Some(i) => DeviceIoControl(h, code, Some(i.as_ptr() as _), 3, None, 0, Some(&mut n), None),
            None => DeviceIoControl(h, code, None, 0, Some(out.as_mut_ptr() as _), 3, Some(&mut n), None),
        };
        let _ = CloseHandle(h);
        r.ok().map(|_| out)
    }
}

pub fn brightness() -> Option<u8> {
    let [policy, ac, dc] = lcd(QUERY, None)?;
    Some(if policy == 1 { ac } else { dc }.min(100))
}

pub fn brightness_thread() -> mpsc::Sender<u8> {
    let (tx, rx) = mpsc::channel::<u8>();
    std::thread::spawn(move || {
        while let Ok(mut v) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                v = newer;
            }
            lcd(SET, Some([3, v, v]));
        }
    });
    tx
}

/// The slider in the Windows settings: efficiency, balanced, performance.
const MODES: [GUID; 3] = [
    GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a),
    GUID::from_u128(0),
    GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238),
];
#[link(name = "powrprof", kind = "raw-dylib")]
extern "system" {
    fn PowerGetEffectiveOverlayScheme(g: *mut GUID) -> u32;
    fn PowerSetActiveOverlayScheme(g: GUID) -> u32;
}

pub fn power_mode() -> Option<usize> {
    let mut g = GUID::zeroed();
    let ok = unsafe { PowerGetEffectiveOverlayScheme(&mut g) } == 0;
    MODES.iter().position(|m| ok && *m == g)
}

pub fn set_power_mode(i: usize) -> bool {
    MODES.get(i).is_some_and(|g| unsafe { PowerSetActiveOverlayScheme(*g) } == 0)
}

fn mode_now() -> Option<DEVMODEW> {
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut m) }.as_bool().then_some(m)
}

/// The rate now, and the slowest (60 and up) and fastest ones at this resolution.
pub fn refresh() -> Option<(u32, u32, u32)> {
    let now = mode_now()?;
    let mut m = now;
    let (mut lo, mut hi, mut i) = (u32::MAX, 0, 0);
    while unsafe { EnumDisplaySettingsW(None, ENUM_DISPLAY_SETTINGS_MODE(i), &mut m) }.as_bool() {
        i += 1;
        if (m.dmPelsWidth, m.dmPelsHeight) == (now.dmPelsWidth, now.dmPelsHeight) && m.dmDisplayFrequency >= 59 {
            lo = lo.min(m.dmDisplayFrequency);
            hi = hi.max(m.dmDisplayFrequency);
        }
    }
    (hi > 0).then_some((now.dmDisplayFrequency, lo, hi))
}

pub fn set_refresh(hz: u32) -> bool {
    let Some(mut m) = mode_now() else { return false };
    if m.dmDisplayFrequency == hz {
        return true;
    }
    m.dmDisplayFrequency = hz;
    m.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    unsafe {
        ChangeDisplaySettingsExW(None, Some(&m), None, CDS_TEST, None) == DISP_CHANGE_SUCCESSFUL
            && ChangeDisplaySettingsExW(None, Some(&m), None, CDS_UPDATEREGISTRY, None) == DISP_CHANGE_SUCCESSFUL
    }
}

#[derive(Default)]
pub struct Load {
    idle: u64,
    all: u64,
    pub cpu: f32,
    pub mem: f32,
}

impl Load {
    pub fn read(&mut self) {
        unsafe {
            let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).is_ok() {
                let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
                // Kernel time includes idle time.
                let (idle, all) = (n(i), n(k) + n(u));
                let (di, da) = (idle.saturating_sub(self.idle), all.saturating_sub(self.all));
                if da > 0 && self.all > 0 {
                    self.cpu = 1.0 - di as f32 / da as f32;
                }
                (self.idle, self.all) = (idle, all);
            }
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                self.mem = m.dwMemoryLoad as f32 / 100.0;
            }
        }
    }
}

/// How full the system disk is.
pub fn disk() -> f32 {
    let (mut free, mut all) = (0u64, 0u64);
    let _ = unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(windows::core::w!("C:\\"), None, Some(&mut all), Some(&mut free)) };
    if all == 0 { 0.0 } else { 1.0 - free as f32 / all as f32 }
}

pub fn read_design_capacity() {
    std::thread::spawn(|| {
        if let Some(v) = design_capacity() {
            post(Msg::DesignCapacity(v));
        }
    });
}

/// Everything in memory goes to the disk and the computer goes off. False: Windows does not do that here.
pub fn hibernate() -> bool {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    if !unsafe { GetPwrCapabilities(&mut c) } || !c.SystemS4 || !c.HiberFilePresent {
        return false;
    }
    // A copy for tests must not switch the computer off.
    if crate::rules::testing() {
        return true;
    }
    use std::os::windows::process::CommandExt;
    // The tool of Windows needs no rights of ours.
    std::process::Command::new("shutdown.exe").arg("/h").creation_flags(0x0800_0000).status().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::minutes;
    #[test]
    fn time_left() {
        assert_eq!(minutes(-20_000, 40_000, 50_000), Some(120));
        assert_eq!(minutes(60_000, 40_000, 50_000), Some(10));
        assert_eq!(minutes(0, 40_000, 50_000), None);
        assert_eq!(minutes(i32::MIN, 40_000, 50_000), None); // "unknown"
        assert_eq!(minutes(20_000, 50_000, 50_000), None);
    }
}
