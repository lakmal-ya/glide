//! Settings and the folder they live in. Files are written beside the old one and swapped in.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Hide the Windows taskbar while Glide runs.
    pub replace_taskbar: bool,
    /// Take the Windows key, Win+A, Win+N, Win+S and the volume keys.
    pub take_keys: bool,
    /// Three and four fingers on the touchpad, as on a Mac.
    pub gestures: bool,
    /// 60 Hz on battery, the fastest rate when plugged in.
    pub auto_refresh_rate: bool,
    /// Processor and memory on the bar.
    pub show_load: bool,
    /// A small graph of the network on the bar.
    pub show_network: bool,
    /// Say when a program or a device is new on the network. The list keeps them in any case.
    pub tell_network: bool,
    /// Colour of what is chosen: 0 blue, purple, pink, red, orange, yellow, green, 7 graphite.
    pub accent: usize,
    /// Side of an icon in the dock.
    pub dock_size: f32,
    pub magnify: bool,
    /// The dock comes when the pointer touches the edge below it.
    pub autohide: bool,
    /// A window that fills the screen has all of it; menu bar and dock come at the edges.
    pub fullscreen: bool,
    /// The top corners of the screen are round, as on a MacBook.
    pub corners: bool,
    /// Red, yellow and green at the left of every window, not the buttons of Windows.
    pub lights: bool,
    /// Programs that keep the buttons of Windows.
    pub lights_off: Vec<String>,
    /// Programs that do nothing give their memory back.
    pub nap: bool,
    /// On the desktop.
    pub widget_clock: bool,
    pub widget_calendar: bool,
    pub widget_system: bool,
    pub widget_music: bool,
    pub widget_ai: bool,
    pub widgets_left: bool,
    /// Where a web search goes; the words are added at the end.
    pub search_url: String,
    /// Apps on the bar, in order. Empty at the first start: taken from the Windows taskbar.
    pub pins: Vec<String>,
    /// The terminal was put in the dock once; whoever removes it is not asked again.
    pub terminal_added: bool,
    /// The same for the file window.
    pub files_added: bool,
    /// It shows icons, not a list.
    pub files_icons: bool,
    /// One of the names in `term.rs`.
    pub terminal_theme: String,
    pub terminal_font: f32,
    /// One is started ahead of time and waits, so it opens at once. Linux stays awake for it.
    pub terminal_ready: bool,
    /// What it runs. Empty: Linux if there is one, PowerShell otherwise. Or a line such as
    /// `wsl.exe -d GlideLight --cd ~`.
    pub terminal_shell: String,
    /// How often each app was opened from Start.
    pub uses: BTreeMap<String, u32>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            replace_taskbar: true,
            take_keys: true,
            gestures: true,
            auto_refresh_rate: false,
            show_load: true,
            show_network: true,
            tell_network: true,
            accent: 0,
            dock_size: 44.0,
            magnify: true,
            autohide: false,
            fullscreen: true,
            corners: true,
            lights: true,
            lights_off: vec![],
            nap: true,
            widget_clock: true,
            widget_calendar: true,
            widget_system: true,
            widget_music: true,
            widget_ai: true,
            widgets_left: false,
            search_url: "https://www.google.com/search?q=".into(),
            pins: vec![],
            terminal_added: false,
            files_added: false,
            files_icons: true,
            terminal_theme: "Clear Dark".into(),
            terminal_font: 15.0,
            terminal_ready: true,
            terminal_shell: String::new(),
            uses: BTreeMap::new(),
        }
    }
}

pub fn dir() -> PathBuf {
    let d = std::env::var_os("GLIDE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Glide"));
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

pub fn write(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

impl Config {
    /// An unreadable file is kept as `config.broken.toml`, never thrown away.
    pub fn load() -> Config {
        let Ok(text) = std::fs::read_to_string(path()) else { return Config::default() };
        toml::from_str(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(path(), path().with_file_name("config.broken.toml"));
            Config::default()
        })
    }
    pub fn save(&self) {
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = write(&path(), &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_values_fall_back_and_all_survive_a_round_trip() {
        let c: Config = toml::from_str("take_keys = false").unwrap();
        assert!(!c.take_keys && c.replace_taskbar);
        let mut c = Config { pins: vec!["A!b\\\"c".into()], ..c };
        c.uses.insert("Microsoft.X_8!App".into(), 3);
        assert_eq!(toml::from_str::<Config>(&toml::to_string_pretty(&c).unwrap()).unwrap(), c);
    }
}
