//! Typing into a line of text, the same everywhere: search, chat, to-do list.
//!
//! The cursor is always at the end. What can be selected is everything, with Ctrl+A.

#[derive(Debug, Default, PartialEq)]
pub struct Did {
    pub changed: bool,
    pub copy: Option<String>,
}

/// `c` as Windows sends it: Ctrl and a letter are the first characters. `most`: how many fit.
pub fn edit(text: &mut String, all: &mut bool, c: char, most: usize, paste: impl FnOnce() -> String) -> Did {
    let was = *all;
    let changed = Did { changed: true, copy: None };
    let add = |text: &mut String, more: &str| {
        if was {
            text.clear();
        }
        let room = most.saturating_sub(text.chars().count());
        text.extend(more.chars().take(room));
    };
    *all = false;
    match c {
        // Ctrl+A
        '\u{1}' => {
            *all = !text.is_empty();
            changed
        }
        // Ctrl+C: nothing selected means all of it.
        '\u{3}' => {
            *all = was;
            Did { changed: false, copy: (!text.is_empty()).then(|| text.clone()) }
        }
        // Ctrl+X
        '\u{18}' if !text.is_empty() => Did { changed: true, copy: Some(std::mem::take(text)) },
        // Ctrl+V: one line, so line ends become spaces.
        '\u{16}' => {
            let more = paste().split(|c: char| c.is_control()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
            if more.is_empty() {
                *all = was;
                return Did::default();
            }
            add(text, if was || text.is_empty() { more.trim_start() } else { &more });
            changed
        }
        '\u{8}' | '\u{7f}' if was => {
            text.clear();
            changed
        }
        '\u{8}' => {
            text.pop();
            changed
        }
        // Ctrl+Backspace: a word.
        '\u{7f}' => {
            text.truncate(text.trim_end().rfind(' ').map_or(0, |i| i + 1));
            changed
        }
        c if !c.is_control() => {
            add(text, c.encode_utf8(&mut [0; 4]));
            changed
        }
        _ => {
            *all = was;
            Did::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(start: &str, keys: &str, clip: &str) -> (String, bool, Option<String>) {
        let (mut t, mut all, mut copy) = (start.to_string(), false, None);
        for c in keys.chars() {
            copy = edit(&mut t, &mut all, c, 20, || clip.into()).copy.or(copy);
        }
        (t, all, copy)
    }

    /// 2026-12: nothing could be pasted into the search.
    #[test]
    fn copy_and_paste() {
        assert_eq!(run("open ", "\u{16}", "my file.txt").0, "open my file.txt");
        assert_eq!(run("", "\u{16}", "  one\r\ntwo\tthree\r\n").0, "one two three");
        assert_eq!(run("", "\u{16}", &"x".repeat(99)).0.len(), 20);
        assert_eq!(run("abc", "\u{16}", ""), ("abc".into(), false, None));
        assert_eq!(run("abc", "\u{3}", ""), ("abc".into(), false, Some("abc".into())));
        assert_eq!(run("abc", "\u{18}", ""), ("".into(), false, Some("abc".into())));
        assert_eq!(run("", "\u{3}\u{18}\u{1}", ""), ("".into(), false, None));
    }

    #[test]
    fn all_of_it_is_replaced() {
        assert_eq!(run("old words", "\u{1}\u{3}n", "").0, "n");
        assert_eq!(run("old words", "\u{1}\u{16}", "new").0, "new");
        assert_eq!(run("old words", "\u{1}\u{8}", "").0, "");
        assert_eq!(run("old words", "\u{1}\u{1b}", ""), ("old words".into(), true, None));
        assert_eq!(run("old words", "\u{7f}", "").0, "old ");
        assert_eq!(run("\u{0d85}\u{0db8}", "\u{8}", "").0, "\u{0d85}");
    }
}
