//! Things to do on the days of the calendar. They lie in `todo.toml`, which can be read and
//! changed by hand; nothing of it leaves the computer.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type Day = (i32, i32, i32);
pub type Time = (u16, u16);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: u32,
    pub text: String,
    pub day: Day,
    /// With a time it calls.
    pub time: Option<Time>,
    pub done: bool,
    /// It has called.
    pub told: bool,
}

#[derive(Default)]
pub struct Todo {
    pub items: Vec<Item>,
    /// The day whose things without a time were named.
    pub greeted: Option<Day>,
    last: u32,
    file: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct Line {
    text: String,
    day: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time: Option<String>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    told: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Page {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    greeted: Option<String>,
    #[serde(default)]
    item: Vec<Line>,
}

fn day_out(d: Day) -> String {
    format!("{:04}-{:02}-{:02}", d.0, d.1, d.2)
}

fn day_in(t: &str) -> Option<Day> {
    let mut p = t.split('-').map(|x| x.parse::<i32>().ok());
    let d = (p.next()??, p.next()??, p.next()??);
    ((1..=12).contains(&d.1) && (1..=crate::query::days_in_month(d.0, d.1)).contains(&d.2)).then_some(d)
}

/// 17:30, 5pm, 5:30pm, 5.30 pm. A number alone is no time.
pub fn time_in(t: &str) -> Option<Time> {
    let t = t.to_lowercase();
    let (n, half) = match (t.strip_suffix("am"), t.strip_suffix("pm")) {
        (Some(n), _) => (n, Some(0)),
        (_, Some(n)) => (n, Some(12)),
        _ => (t.as_str(), None),
    };
    let (h, m) = match n.trim().split_once(if half.is_some() { [':', '.'] } else { [':', ':'] }) {
        Some((h, m)) if m.len() == 2 => (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?),
        Some(_) => return None,
        None => (n.trim().parse().ok().filter(|_| half.is_some())?, 0),
    };
    let h = match half {
        Some(add) if (1..=12).contains(&h) => h % 12 + add,
        Some(_) => return None,
        None => h,
    };
    (h < 24 && m < 60).then_some((h, m))
}

/// "call mum at 17:30": what to do, and when. The time is looked for at the end and at the start.
pub fn parse(text: &str) -> Option<(String, Option<Time>)> {
    let w: Vec<&str> = text.split_whitespace().collect();
    if w.is_empty() {
        return None;
    }
    let n = w.len();
    for k in [2, 1] {
        if n <= k {
            continue;
        }
        if let Some(t) = time_in(&w[n - k..].concat()).filter(|_| k == 1 || matches!(w[n - 1].to_lowercase().as_str(), "am" | "pm")) {
            let end = if n - k > 1 && w[n - k - 1].eq_ignore_ascii_case("at") { n - k - 1 } else { n - k };
            return Some((w[..end].join(" "), Some(t)));
        }
        if let Some(t) = time_in(&w[..k].concat()).filter(|_| k == 1 || matches!(w[1].to_lowercase().as_str(), "am" | "pm")) {
            return Some((w[k..].join(" "), Some(t)));
        }
    }
    Some((w.join(" "), None))
}

/// Days since a fixed one, to count between two.
fn serial(d: Day) -> i32 {
    let (y, m) = if d.1 > 2 { (d.0, d.1 - 3) } else { (d.0 - 1, d.1 + 9) };
    365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d.2
}

const WEEK: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

pub fn day_name(d: Day, today: Day) -> String {
    let month = |d: Day| format!("{} {}", d.2, &crate::views::MONTHS[(d.1 - 1) as usize][..3]);
    match serial(d) - serial(today) {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => WEEK[crate::query::weekday(d.0, d.1, d.2) as usize].into(),
        _ if d.0 != today.0 => format!("{} {}", month(d), d.0),
        _ => month(d),
    }
}

impl Todo {
    pub fn load(file: PathBuf) -> Todo {
        let mut t = Todo { file: Some(file.clone()), ..Default::default() };
        let Ok(text) = std::fs::read_to_string(&file) else { return t };
        let page = toml::from_str::<Page>(&text);
        // What cannot be read is kept beside it, never thrown away.
        if page.as_ref().map_or(true, |p| p.item.iter().any(|l| day_in(&l.day).is_none())) {
            let _ = std::fs::copy(&file, file.with_file_name("todo.broken.toml"));
        }
        let page = page.unwrap_or_default();
        t.greeted = page.greeted.as_deref().and_then(day_in);
        for l in page.item {
            let Some(day) = day_in(&l.day) else { continue };
            t.last += 1;
            t.items.push(Item { id: t.last, text: l.text, day, time: l.time.as_deref().and_then(time_in), done: l.done, told: l.told });
        }
        t
    }

    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        let line = |i: &Item| Line { text: i.text.clone(), day: day_out(i.day), time: i.time.map(|(h, m)| format!("{h:02}:{m:02}")), done: i.done, told: i.told };
        let page = Page { greeted: self.greeted.map(day_out), item: self.items.iter().map(line).collect() };
        if let Ok(text) = toml::to_string_pretty(&page) {
            let _ = crate::config::write(file, &text);
        }
    }

    pub fn add(&mut self, text: &str, day: Day, now: (Day, Time)) -> bool {
        parse(text).is_some_and(|(text, time)| self.put(&text, day, time, now))
    }

    /// The same, with the time already known.
    pub fn put(&mut self, text: &str, day: Day, time: Option<Time>, now: (Day, Time)) -> bool {
        let text = text.trim().to_string();
        if text.is_empty() {
            return false;
        }
        self.last += 1;
        // What was over when it was written down need not call.
        let told = time.is_some_and(|t| (day, t) <= now);
        self.items.push(Item { id: self.last, text, day, time, done: false, told });
        self.save();
        true
    }

    pub fn flip(&mut self, id: u32) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.done ^= true;
            self.save();
        }
    }

    pub fn drop(&mut self, id: u32) {
        self.items.retain(|i| i.id != id);
        self.save();
    }

    /// The things of a day. What stayed open before comes along to today.
    pub fn on(&self, day: Day, today: Day) -> Vec<&Item> {
        let mut v: Vec<&Item> = self.items.iter().filter(|i| i.day == day || (day == today && !i.done && i.day < today)).collect();
        v.sort_by_key(|i| (i.done, i.day, i.time.unwrap_or((99, 0)), i.id));
        v
    }

    pub fn open_on(&self, day: Day) -> bool {
        self.items.iter().any(|i| i.day == day && !i.done)
    }

    /// What is open, the oldest first.
    pub fn next(&self) -> Vec<&Item> {
        let mut v: Vec<&Item> = self.items.iter().filter(|i| !i.done).collect();
        v.sort_by_key(|i| (i.day, i.time.unwrap_or((99, 0)), i.id));
        v
    }

    /// The first thing whose time has come and that has not called.
    pub fn due(&self, now: (Day, Time)) -> Option<&Item> {
        self.next().into_iter().find(|i| !i.told && i.time.is_some_and(|t| (i.day, t) <= now))
    }

    pub fn told(&mut self, id: u32) {
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.told = true;
            self.save();
        }
    }

    /// Once a day, from eight o'clock: the things of today that have no time.
    pub fn greeting(&mut self, now: (Day, Time)) -> Option<String> {
        if now.1 .0 < 8 || self.greeted == Some(now.0) {
            return None;
        }
        let v: Vec<String> = self.on(now.0, now.0).into_iter().filter(|i| !i.done && i.time.is_none()).map(|i| i.text.clone()).collect();
        let first = v.first()?.clone();
        self.greeted = Some(now.0);
        self.save();
        Some(match v.len() {
            1 => format!("Today: {first}"),
            n => format!("Today: {first}, and {} more", n - 1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const D: Day = (2026, 12, 29);

    #[test]
    fn times_are_understood() {
        let p = |t| parse(t).unwrap();
        assert_eq!(p("call mum at 17:30"), ("call mum".into(), Some((17, 30))));
        assert_eq!(p("call mum 5pm"), ("call mum".into(), Some((17, 0))));
        assert_eq!(p("call mum 5.30 PM"), ("call mum".into(), Some((17, 30))));
        assert_eq!(p("9:05 dentist"), ("dentist".into(), Some((9, 5))));
        assert_eq!(p("12am sleep"), ("sleep".into(), Some((0, 0))));
        for t in ["buy 5 eggs", "buy eggs 12", "pay 25:00", "version 1.30", "17:30", "ගෙවන්න බිල"] {
            assert_eq!(p(t), (t.into(), None));
        }
        assert_eq!(parse("  "), None);
    }

    #[test]
    fn open_things_come_along_and_call_once() {
        let mut t = Todo::default();
        t.add("old", (2026, 12, 27), (D, (9, 0)));
        t.add("soon 9:30", D, (D, (9, 0)));
        t.add("over 8:00", D, (D, (9, 0)));
        t.add("later", (2027, 1, 2), (D, (9, 0)));
        let names = |v: Vec<&Item>| v.iter().map(|i| i.text.clone()).collect::<Vec<_>>();
        assert_eq!(names(t.on(D, D)), ["old", "over", "soon"]);
        assert_eq!(names(t.next()), ["old", "over", "soon", "later"]);
        assert!(t.due((D, (9, 29))).is_none());
        let id = t.due((D, (9, 30))).unwrap().id;
        // Also after the laptop was off for a day.
        assert_eq!(t.due(((2026, 12, 30), (7, 0))).unwrap().id, id);
        t.told(id);
        assert!(t.due((D, (9, 31))).is_none());
        assert_eq!(t.greeting((D, (7, 0))), None);
        assert_eq!(t.greeting((D, (9, 0))).unwrap(), "Today: old");
        assert_eq!(t.greeting((D, (9, 1))), None);
        t.flip(1);
        assert_eq!(names(t.on(D, D)), ["over", "soon"]);
        assert_eq!(names(t.on((2026, 12, 27), D)), ["old"]);
    }

    #[test]
    fn days_have_names() {
        let n = |d| day_name(d, D);
        assert_eq!([n(D), n((2026, 12, 30)), n((2026, 12, 28)), n((2027, 1, 1)), n((2027, 1, 9)), n((2026, 12, 1))], ["Today", "Tomorrow", "Yesterday", "Friday", "9 Jan 2027", "1 Dec"]);
    }

    #[test]
    fn the_file_keeps_everything() {
        let file = std::env::temp_dir().join(format!("glide-todo-{}.toml", std::process::id()));
        let mut t = Todo { file: Some(file.clone()), ..Default::default() };
        t.add("a \"quoted\" thing 10:00", D, (D, (9, 0)));
        t.add("බිල ගෙවන්න", D, (D, (9, 0)));
        t.flip(2);
        let back = Todo::load(file.clone());
        let _ = std::fs::remove_file(&file);
        assert_eq!(back.items, t.items);
    }
}
