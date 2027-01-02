//! Decisions without any Windows in them, so that every combination can be tested.
//!
//! What broke once is written down here as a test: `cargo test rules`.
use crate::app::Panel;
use crate::config::Config;
use crate::views::Opt;
use std::path::{Component, Path, PathBuf};

// ───── a copy for tests stays away from the real one ─────

/// What only a copy for tests listens to.
pub const TEST_VARS: [&str; 8] = ["GLIDE_HOME", "GLIDE_SHOW", "GLIDE_TAB", "GLIDE_QUERY", "GLIDE_WALL", "GLIDE_HEAR", "GLIDE_DEMO", "GLIDE_STILL"];

#[derive(Debug, PartialEq)]
pub enum Start {
    /// Nothing of a test is there, or it is a real test with a folder of its own.
    Go,
    /// The real Glide: whatever a test left behind is forgotten.
    Forget,
    Refuse(&'static str),
}

/// `first`: the first argument. `home`: GLIDE_HOME. `any`: is one of `TEST_VARS` set?
pub fn start(first: Option<&str>, home: Option<&Path>, any: bool, real: &Path) -> Start {
    if !any {
        return Start::Go;
    }
    // Only these can be part of a test. A test may start them itself.
    if !matches!(first, Some("--try" | "--files" | "--tasks" | "--terminal" | "--guard" | "--spawn-guard")) {
        return Start::Forget;
    }
    match home {
        None => Start::Refuse("A test needs a folder of its own: set GLIDE_HOME."),
        Some(h) if !h.is_absolute() || h.components().any(|c| c == Component::ParentDir) => Start::Refuse("GLIDE_HOME has to be a full path."),
        Some(h) if inside(h, real) || inside(real, h) => Start::Refuse("GLIDE_HOME is where your own settings are. A test needs another folder."),
        _ => Start::Go,
    }
}

/// Is `a` the folder `b` or something in it? Windows does not care about capitals.
fn inside(a: &Path, b: &Path) -> bool {
    let parts = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    parts(a).starts_with(&parts(b))
}

/// Where the settings of the user are.
pub fn real_home() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Glide")
}

/// A copy for tests, or the tests themselves: nothing of the user may change.
pub fn testing() -> bool {
    cfg!(test) || std::env::var_os("GLIDE_HOME").is_some()
}

// ───── is the dock there, and the menu bar? ─────

/// Where the open panel stands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Open {
    Nothing,
    /// On an icon of the dock.
    Dock,
    /// Under the menu bar, or in the middle.
    Else,
}

pub fn open(panel: Option<&Panel>, menu_from_bar: bool) -> Open {
    match panel {
        None => Open::Nothing,
        Some(Panel::Menu(_)) if !menu_from_bar => Open::Dock,
        Some(Panel::Downloads) => Open::Dock,
        _ => Open::Else,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// Something fills the whole screen, a film perhaps.
    pub hidden: bool,
    /// The user wants a dock that hides.
    pub autohide: bool,
    /// A window reaches up to the top, down to the bottom.
    pub lean: (bool, bool),
    /// The pointer called it.
    pub dock_up: bool,
    pub bar_up: bool,
    /// A window is on its way into the dock or out of it.
    pub lifted: bool,
    pub open: Open,
}

impl Seen {
    pub fn dock_down(&self) -> bool {
        // What is open stands on an icon of the dock, so that one has to be there.
        (self.autohide || self.lean.1) && !self.dock_up && !self.lifted && self.open != Open::Dock
    }
    pub fn bar_down(&self) -> bool {
        self.hidden || (self.lean.0 && !self.bar_up && self.open != Open::Else)
    }
}

// ───── what has to happen after a switch ─────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum After {
    /// Drawing again is enough.
    Draw,
    Room,
    Widgets,
    Live,
    Folder,
    Theme,
    Glass,
    Corners,
    Lights,
    Nap,
    Remember,
    Terminal,
    Gestures,
    Keys,
}

/// No `_` here: whoever adds a switch has to think about it, or it does not build.
pub fn after(o: Opt) -> After {
    match o {
        Opt::Size(_) | Opt::AutoHide | Opt::FullScreen => After::Room,
        Opt::Clock | Opt::Calendar | Opt::System | Opt::Music | Opt::Ai | Opt::Todo | Opt::Weather | Opt::Degrees | Opt::Side => After::Widgets,
        Opt::Live(_) => After::Live,
        Opt::StackView(_) | Opt::StackSort(_) => After::Folder,
        Opt::Accent(_) => After::Theme,
        Opt::Glass(_) | Opt::Theme(_) => After::Glass,
        Opt::Corners => After::Corners,
        Opt::Lights => After::Lights,
        Opt::Nap => After::Nap,
        Opt::Remember => After::Remember,
        Opt::Ready | Opt::Light | Opt::Profile(_) | Opt::Font(_) => After::Terminal,
        Opt::Gestures => After::Gestures,
        Opt::Keys => After::Keys,
        Opt::StackLook(_) | Opt::Magnify | Opt::Genie | Opt::Load | Opt::Net | Opt::Tell | Opt::Island | Opt::Login | Opt::Again | Opt::Suggest | Opt::Brain | Opt::Speak | Opt::Hear => After::Draw,
    }
}

/// Is there any widget for the desktop?
pub fn widgets(c: &Config) -> bool {
    c.widget_clock || c.widget_calendar || c.widget_system || c.widget_music || c.widget_ai || c.widget_todo || c.widget_weather
}

/// Change the settings. `Login` is not in them: Windows keeps that one.
pub fn change(c: &mut Config, o: Opt) {
    match o {
        Opt::Size(i) => c.dock_size = crate::views::SIZES[i as usize],
        Opt::Magnify => c.magnify ^= true,
        Opt::AutoHide => c.autohide ^= true,
        Opt::FullScreen => c.fullscreen ^= true,
        Opt::Corners => c.corners ^= true,
        Opt::Genie => c.genie ^= true,
        Opt::Lights => c.lights ^= true,
        Opt::Nap => c.nap ^= true,
        Opt::Remember => c.remember ^= true,
        Opt::Ready => c.terminal_ready ^= true,
        Opt::Again => c.terminal_again ^= true,
        Opt::Light => c.terminal_shell = if c.terminal_shell == crate::term::LIGHT_LINUX { String::new() } else { crate::term::LIGHT_LINUX.into() },
        Opt::Load => c.show_load ^= true,
        Opt::Net => c.show_network ^= true,
        Opt::Tell => c.tell_network ^= true,
        Opt::Clock => c.widget_clock ^= true,
        Opt::Calendar => c.widget_calendar ^= true,
        Opt::System => c.widget_system ^= true,
        Opt::Music => c.widget_music ^= true,
        Opt::Ai => c.widget_ai ^= true,
        Opt::Todo => c.widget_todo ^= true,
        Opt::Weather => c.widget_weather ^= true,
        Opt::Degrees => c.fahrenheit ^= true,
        Opt::Live(i) => c.live = i,
        Opt::Side => c.widgets_left ^= true,
        Opt::StackView(i) => c.stack_view = i,
        Opt::StackSort(i) => c.stack_sort = i,
        Opt::StackLook(i) => c.stack_look = i,
        Opt::Accent(i) => c.accent = i,
        Opt::Glass(i) => c.glass = i,
        Opt::Theme(i) => (_, c.glass, c.accent) = crate::views::THEMES[i],
        Opt::Island => c.island ^= true,
        Opt::Suggest => c.suggest ^= true,
        Opt::Brain => c.small_ai ^= true,
        Opt::Speak => c.speak ^= true,
        Opt::Hear => c.hear ^= true,
        Opt::Profile(i) => c.terminal_theme = crate::term::PROFILES[i].name.into(),
        Opt::Font(d) => c.terminal_font = (c.terminal_font + d as f32).clamp(8.0, 40.0),
        Opt::Keys => c.take_keys ^= true,
        Opt::Gestures => c.gestures ^= true,
        Opt::Login => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12: a script started the installed Glide with the settings of a test.
    #[test]
    fn a_test_stays_away_from_the_real_glide() {
        let real = Path::new(r"C:\Users\You\AppData\Local\Glide");
        let test = Path::new(r"C:\Temp\glide-test");
        let refused = |s: Start| matches!(s, Start::Refuse(_));
        // Without anything of a test all starts as always.
        for a in [None, Some("--try"), Some("--files"), Some("--quit")] {
            assert_eq!(start(a, None, false, real), Start::Go);
        }
        // The real one, and what works on it, forgets a test completely.
        for a in [None, Some("--quit"), Some("--restore"), Some("--install"), Some("--uninstall"), Some("--version")] {
            for home in [None, Some(test), Some(real)] {
                assert_eq!(start(a, home, true, real), Start::Forget, "{a:?} {home:?}");
            }
        }
        for a in ["--try", "--files", "--tasks", "--terminal", "--guard", "--spawn-guard"] {
            assert_eq!(start(Some(a), Some(test), true, real), Start::Go);
            // A folder beside it only looks similar.
            assert_eq!(start(Some(a), Some(Path::new(r"C:\Users\You\AppData\Local\Glide2")), true, real), Start::Go);
            assert!(refused(start(Some(a), None, true, real)));
            for bad in [r"C:\Users\You\AppData\Local\Glide", r"c:\users\you\appdata\local\GLIDE\", r"C:\Users\You\AppData\Local\Glide\test", r"C:\Users\You\AppData\Local", r"C:\Temp\..\Users\You\AppData\Local\Glide", "", "here"] {
                assert!(refused(start(Some(a), Some(Path::new(bad)), true, real)), "{bad}");
            }
        }
    }

    /// Everything a test listens to has to be in the list, or the real Glide would listen too.
    #[test]
    fn every_test_variable_is_known() {
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten().filter(|f| f.file_name() != "rules.rs") {
            let text = std::fs::read_to_string(f.path()).unwrap_or_default();
            for part in text.split("\"GLIDE_").skip(1) {
                let name = format!("GLIDE_{}", part.split('"').next().unwrap());
                assert!(TEST_VARS.contains(&name.as_str()), "{name} in {:?}", f.file_name());
            }
        }
    }

    #[test]
    fn unit_tests_do_not_use_the_settings_of_the_user() {
        assert!(testing());
        assert!(!inside(&crate::config::dir(), &real_home()));
    }

    fn all_seen() -> Vec<Seen> {
        let mut all = vec![];
        for i in 0..128u32 {
            let b = |n: u32| i & (1 << n) != 0;
            for open in [Open::Nothing, Open::Dock, Open::Else] {
                all.push(Seen { hidden: b(0), autohide: b(1), lean: (b(2), b(3)), dock_up: b(4), bar_up: b(5), lifted: b(6), open });
            }
        }
        all
    }

    #[test]
    fn dock_in_every_situation() {
        for s in all_seen() {
            let down = s.dock_down();
            // Nobody hides it and no window needs its place.
            if !s.autohide && !s.lean.1 {
                assert!(!down, "{s:?}");
            }
            // 2026-12: the dock went away under Downloads. A menu of an icon is the same.
            if s.open == Open::Dock {
                assert!(!down, "{s:?}");
            }
            // 2026-12: a window was minimised into a dock that was not there.
            if s.lifted || s.dock_up {
                assert!(!down, "{s:?}");
            }
            // It does hide when there is no reason to be out.
            if (s.autohide || s.lean.1) && !s.lifted && !s.dock_up && s.open != Open::Dock {
                assert!(down, "{s:?}");
            }
        }
    }

    #[test]
    fn bar_in_every_situation() {
        for s in all_seen() {
            let down = s.bar_down();
            if s.hidden {
                assert!(down, "{s:?}");
            } else if !s.lean.0 || s.bar_up || s.open == Open::Else {
                assert!(!down, "{s:?}");
            } else {
                // Over a maximised window; what opens at the dock does not call the bar.
                assert!(down, "{s:?}");
            }
        }
    }

    #[test]
    fn where_a_panel_stands() {
        assert_eq!(open(None, true), Open::Nothing);
        assert_eq!(open(Some(&Panel::Downloads), false), Open::Dock);
        assert_eq!(open(Some(&Panel::Downloads), true), Open::Dock);
        assert_eq!(open(Some(&Panel::Menu("a".into())), false), Open::Dock);
        assert_eq!(open(Some(&Panel::Menu("a".into())), true), Open::Else);
        for p in [Panel::Home, Panel::Start, Panel::Settings, Panel::System, Panel::Quick] {
            assert_eq!(open(Some(&p), false), Open::Else);
        }
    }

    const ALL: [Opt; 43] = [
        Opt::Size(0), Opt::Magnify, Opt::AutoHide, Opt::FullScreen, Opt::Corners, Opt::Genie, Opt::Lights, Opt::Nap, Opt::Ready, Opt::Light, Opt::Load,
        Opt::Net, Opt::Tell, Opt::Clock, Opt::Calendar, Opt::System, Opt::Music, Opt::Ai, Opt::Todo, Opt::Side, Opt::StackView(9), Opt::StackSort(9), Opt::StackLook(1),
        Opt::Accent(5), Opt::Glass(9), Opt::Island, Opt::Profile(3), Opt::Font(1), Opt::Keys, Opt::Gestures, Opt::Login, Opt::Remember, Opt::Size(2), Opt::Font(-1), Opt::Again, Opt::Suggest, Opt::Brain, Opt::Speak, Opt::Hear, Opt::Theme(2),
        Opt::Weather, Opt::Degrees, Opt::Live(3),
    ];

    /// 2026-12: the switch of the to-do list did nothing until the next start.
    #[test]
    fn every_switch_changes_something_and_is_followed() {
        for o in ALL.into_iter().filter(|o| *o != Opt::Login) {
            let old = Config::default();
            let mut new = old.clone();
            change(&mut new, o);
            assert_ne!(new, old, "{o:?} changes nothing");
            let same = |f: fn(&Config) -> String| f(&old) == f(&new);
            // Whatever changes a widget has to reach the widgets, and so on.
            let expect = |now: bool, a: After| assert!(now || after(o) == a, "{o:?}: {:?} instead of {a:?}", after(o));
            expect(same(|c| format!("{:?}", (c.widget_clock, c.widget_calendar, c.widget_system, c.widget_music, c.widget_ai, c.widget_todo, c.widget_weather, c.fahrenheit, c.widgets_left))), After::Widgets);
            expect(same(|c| c.live.to_string()), After::Live);
            expect(same(|c| format!("{:?}", (c.dock_size, c.autohide, c.fullscreen))), After::Room);
            expect(same(|c| format!("{:?}", (&c.terminal_theme, c.terminal_font, &c.terminal_shell, c.terminal_ready))), After::Terminal);
            expect(same(|c| format!("{:?}", (c.stack_view, c.stack_sort))), After::Folder);
            expect(same(|c| format!("{:?}", (c.nap, c.remember))), if o == Opt::Nap { After::Nap } else { After::Remember });
            // A second click takes it back.
            if !matches!(o, Opt::Size(_) | Opt::StackView(_) | Opt::StackSort(_) | Opt::StackLook(_) | Opt::Accent(_) | Opt::Glass(_) | Opt::Theme(_) | Opt::Profile(_) | Opt::Font(_) | Opt::Live(_)) {
                change(&mut new, o);
                assert_eq!(new, old, "{o:?} twice");
            }
        }
    }

    #[test]
    fn one_widget_is_enough_for_the_desktop() {
        let none = Config { widget_clock: false, widget_calendar: false, widget_system: false, widget_music: false, widget_ai: false, widget_todo: false, widget_weather: false, ..Config::default() };
        assert!(!widgets(&none));
        for o in [Opt::Clock, Opt::Calendar, Opt::System, Opt::Music, Opt::Ai, Opt::Todo, Opt::Weather] {
            let mut c = none.clone();
            change(&mut c, o);
            assert!(widgets(&c), "{o:?}");
        }
    }
}
