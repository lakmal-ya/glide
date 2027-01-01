//! What Windows shows without being asked: suggestions, offers, tips. One switch for each kind.
//!
//! All of it lies in the part of the registry that belongs to the user, where the settings app of
//! Windows writes too. What was there before a change is kept in `calm.toml` and can be put back.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::*;

const CONTENT: &str = "ContentDeliveryManager";
const ADVANCED: &str = r"Explorer\Advanced";

/// Name, and the values behind it, each of which is 0 when it is off.
type Kind = (&'static str, &'static [(&'static str, &'static str)]);
pub const KINDS: [Kind; 10] = [
    ("Suggestions in the Start menu", &[(ADVANCED, "Start_IrisRecommendations"), (CONTENT, "SystemPaneSuggestionsEnabled"), (CONTENT, "SubscribedContent-338388Enabled")]),
    ("Account offers in the Start menu", &[(ADVANCED, "Start_AccountNotifications")]),
    ("Offers in Explorer", &[(ADVANCED, "ShowSyncProviderNotifications")]),
    ("Tips and suggestions as messages", &[(CONTENT, "SubscribedContent-338389Enabled"), (CONTENT, "SoftLandingEnabled")]),
    ("Suggestions in Windows Settings", &[(CONTENT, "SubscribedContent-338393Enabled"), (CONTENT, "SubscribedContent-353694Enabled"), (CONTENT, "SubscribedContent-353696Enabled")]),
    ("Tips on the lock screen", &[(CONTENT, "RotatingLockScreenOverlayEnabled"), (CONTENT, "SubscribedContent-338387Enabled")]),
    ("Apps installed without asking", &[(CONTENT, "SilentInstalledAppsEnabled"), (CONTENT, "PreInstalledAppsEnabled"), (CONTENT, "OemPreInstalledAppsEnabled")]),
    ("“Finish setting up this PC”", &[("UserProfileEngagement", "ScoobeSystemSettingEnabled"), (CONTENT, "SubscribedContent-310093Enabled")]),
    ("Offers and ads made for you", &[("Privacy", "TailoredExperiencesWithDiagnosticDataEnabled"), ("AdvertisingInfo", "Enabled")]),
    ("Pictures and news in the search box", &[("SearchSettings", "IsDynamicSearchBoxEnabled")]),
];

/// One value as it was before Glide changed it; no number: it was not there.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Was {
    key: String,
    name: String,
    value: Option<u32>,
}
#[derive(Default, Serialize, Deserialize)]
struct Page {
    #[serde(default)]
    was: Vec<Was>,
}

pub struct Calm {
    root: String,
    file: PathBuf,
    was: Vec<Was>,
}

/// `Err`: it is there and cannot be read, or is no number.
fn get(path: &str, name: &str) -> Result<Option<u32>, ()> {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) };
    match r {
        r if r.is_ok() => Ok(Some(v)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        _ => Err(()),
    }
}

fn put(path: &str, name: &str, value: Option<u32>) -> bool {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    unsafe {
        match value {
            Some(v) => RegSetKeyValueW(HKEY_CURRENT_USER, &path, &name, REG_DWORD.0, Some(&v as *const _ as _), 4).is_ok(),
            None => matches!(RegDeleteKeyValueW(HKEY_CURRENT_USER, &path, &name), r if r.is_ok() || r == ERROR_FILE_NOT_FOUND),
        }
    }
}

impl Calm {
    pub fn open() -> Calm {
        // A copy for trying things out must not change the Windows it runs on.
        let root = if crate::rules::testing() { r"Software\GlideTry" } else { r"Software\Microsoft\Windows\CurrentVersion" };
        Calm::at(root, crate::config::dir().join("calm.toml"))
    }

    fn at(root: &str, file: PathBuf) -> Calm {
        let was = std::fs::read_to_string(&file).ok().and_then(|t| toml::from_str::<Page>(&t).ok()).unwrap_or_default().was;
        Calm { root: root.into(), file, was }
    }

    fn path(&self, key: &str) -> String {
        format!("{}\\{key}", self.root)
    }

    /// Which kinds Windows may show. What nobody ever set is on.
    pub fn read(&self) -> Vec<bool> {
        KINDS.iter().map(|k| k.1.iter().any(|(key, name)| get(&self.path(key), name) != Ok(Some(0)))).collect()
    }

    pub fn changed(&self) -> bool {
        !self.was.is_empty()
    }

    fn save(&self) -> bool {
        toml::to_string_pretty(&Page { was: self.was.clone() }).is_ok_and(|t| crate::config::write(&self.file, &t).is_ok())
    }

    /// Off writes zeros; on brings back what was there, or what Windows does by itself.
    pub fn set(&mut self, kind: usize, on: bool) -> bool {
        let Some((_, values)) = KINDS.get(kind) else { return false };
        if on {
            let mut ok = true;
            for (key, name) in values.iter() {
                let path = self.path(key);
                match self.was.iter().position(|w| w.key == *key && w.name == *name) {
                    Some(i) => {
                        if put(&path, name, self.was[i].value) {
                            self.was.remove(i);
                        } else {
                            ok = false;
                        }
                    }
                    // Switched off by somebody else before.
                    None if get(&path, name) == Ok(Some(0)) => ok &= put(&path, name, None),
                    None => {}
                }
            }
            // One that was off before, too, while the others were on: then it is on already.
            return self.save() && ok;
        }
        // First written down, then changed: whatever happens, the way back is known.
        let mut change = vec![];
        for (key, name) in values.iter() {
            match get(&self.path(key), name) {
                Ok(Some(0)) => {}
                Ok(value) => {
                    if !self.was.iter().any(|w| w.key == *key && w.name == *name) {
                        self.was.push(Was { key: key.to_string(), name: name.to_string(), value });
                    }
                    change.push((*key, *name));
                }
                Err(()) => return false,
            }
        }
        self.save() && change.into_iter().fold(true, |ok, (key, name)| put(&self.path(key), name, Some(0)) && ok)
    }

    pub fn all_off(&mut self) -> bool {
        (0..KINDS.len()).fold(true, |ok, i| self.set(i, false) && ok)
    }

    /// Everything Glide changed, as it was.
    pub fn back(&mut self) -> bool {
        let root = self.root.clone();
        self.was.retain(|w| !put(&format!("{root}\\{}", w.key), &w.name, w.value));
        self.save() && self.was.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn off_and_back_leaves_no_trace() {
        let id = std::process::id();
        let root = format!(r"Software\GlideTest{id}");
        let file = std::env::temp_dir().join(format!("glide-calm-{id}.toml"));
        let mut c = Calm::at(&root, file.clone());
        let content = c.path(CONTENT);
        assert!(c.read().iter().all(|on| *on));
        // One was on, one was off already, the third not there.
        assert!(put(&content, "SilentInstalledAppsEnabled", Some(1)));
        assert!(put(&content, "PreInstalledAppsEnabled", Some(0)));
        assert!(c.set(6, false));
        assert!(!c.read()[6] && c.read()[5] && c.changed());
        // Another start of Glide knows it too, and twice off does not forget the first state.
        let mut c = Calm::at(&root, file.clone());
        assert!(c.set(6, false) && c.all_off());
        assert!(c.read().iter().all(|on| !on));
        assert!(c.back() && !c.changed());
        assert_eq!(get(&content, "SilentInstalledAppsEnabled"), Ok(Some(1)));
        assert_eq!(get(&content, "PreInstalledAppsEnabled"), Ok(Some(0)));
        assert_eq!(get(&content, "OemPreInstalledAppsEnabled"), Ok(None));
        // One switch alone, off and on.
        assert!(c.set(1, false) && !c.read()[1] && c.set(1, true) && c.read()[1] && !c.changed());
        // Off before Glide ever came: on takes the zero away.
        let adv = c.path(ADVANCED);
        assert!(put(&adv, "ShowSyncProviderNotifications", Some(0)) && !c.read()[2] && c.set(2, true) && c.read()[2]);
        let _ = std::fs::remove_file(file);
        assert!(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(root)) }.is_ok());
    }
}
