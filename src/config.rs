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
    /// Two fingers tap twice. A right click with two fingers then waits a quarter of a second.
    pub smart_zoom: bool,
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
    /// Colour of the glass, one of `STYLES` in `views.rs`.
    pub glass: usize,
    /// The colours of the wallpaper: dark glass, light glass, accent.
    pub tone: [u32; 3],
    /// Music, a timer and what programs tell, in the middle of the menu bar.
    pub island: bool,
    /// A message that asks for something gets buttons: remind me, reply.
    pub suggest: bool,
    /// The small AI of `brain.rs`, which is fetched when this is turned on.
    pub small_ai: bool,
    /// Who a message is from and what is on the to-do list are read aloud.
    pub speak: bool,
    /// Speaking to the AI, with the program of `hear.rs`, which is fetched when this is turned on.
    pub hear: bool,
    /// Which Claude answers in the chat: sonnet, opus, haiku.
    pub claude_model: String,
    /// Side of an icon in the dock.
    pub dock_size: f32,
    pub magnify: bool,
    /// The dock comes when the pointer touches the edge below it.
    pub autohide: bool,
    /// Downloads in the dock: 0 as it fits, 1 fan, 2 grid, 3 list.
    pub stack_view: u8,
    /// By 0 the day they came, 1 name, 2 the day they were changed, 3 kind.
    pub stack_sort: u8,
    /// In the dock: 0 a pile of the newest, 1 a folder.
    pub stack_look: u8,
    /// A window that fills the screen has all of it; menu bar and dock come at the edges.
    pub fullscreen: bool,
    /// The top corners of the screen are round, as on a MacBook.
    pub corners: bool,
    /// Windows pour into the dock.
    pub genie: bool,
    /// Red, yellow and green at the left of every window, not the buttons of Windows.
    pub lights: bool,
    /// Programs that keep the buttons of Windows.
    pub lights_off: Vec<String>,
    /// Programs that do nothing give their memory back.
    pub nap: bool,
    /// Once a minute, what is busy; kept for 30 days on this computer.
    pub remember: bool,
    /// On the desktop.
    pub widget_clock: bool,
    pub widget_calendar: bool,
    pub widget_system: bool,
    pub widget_music: bool,
    pub widget_ai: bool,
    pub widget_todo: bool,
    pub widget_weather: bool,
    pub widgets_left: bool,
    /// The town of the weather, and where it is. Nothing is sent before there is one.
    pub weather_town: String,
    pub weather_at: Option<[f32; 2]>,
    pub fahrenheit: bool,
    /// What moves over the wallpaper, one of `NAMES` in `live.rs`: 0 nothing, 1 the weather.
    pub live: u8,
    /// The search box finds files by their names, too.
    pub find_files: bool,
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
    /// Its windows come back after a restart, with their folders and their text.
    pub terminal_again: bool,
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
            smart_zoom: true,
            auto_refresh_rate: false,
            show_load: true,
            show_network: true,
            tell_network: true,
            accent: 0,
            glass: crate::views::LIQUID,
            tone: crate::lens::PLAIN,
            island: true,
            suggest: true,
            small_ai: false,
            speak: false,
            hear: false,
            claude_model: "sonnet".into(),
            dock_size: 44.0,
            magnify: true,
            autohide: false,
            stack_view: 0,
            stack_sort: 0,
            stack_look: 0,
            fullscreen: true,
            corners: true,
            genie: true,
            lights: true,
            lights_off: vec![],
            nap: true,
            remember: true,
            widget_clock: true,
            widget_calendar: true,
            widget_system: true,
            widget_music: true,
            widget_ai: true,
            widget_todo: true,
            widget_weather: true,
            widgets_left: false,
            weather_town: String::new(),
            weather_at: None,
            fahrenheit: false,
            live: crate::live::WEATHER,
            find_files: true,
            search_url: "https://www.google.com/search?q=".into(),
            pins: vec![],
            terminal_added: false,
            files_added: false,
            files_icons: true,
            terminal_theme: "Clear Dark".into(),
            terminal_font: 15.0,
            terminal_ready: true,
            terminal_again: true,
            terminal_shell: String::new(),
            uses: BTreeMap::new(),
        }
    }
}

pub fn dir() -> PathBuf {
    // The tests of the program must not read or change what the user has.
    let own = || if cfg!(test) { std::env::temp_dir().join("glide-unit-tests") } else { crate::rules::real_home() };
    let d = std::env::var_os("GLIDE_HOME").map(PathBuf::from).unwrap_or_else(own);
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
