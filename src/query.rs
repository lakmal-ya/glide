//! What the search box understands. Nothing in here asks Windows anything.

/// How well `query` fits `name`; higher is better, `None` is not at all.
pub fn score(query: &str, name: &str) -> Option<i32> {
    let q: Vec<char> = query.trim().to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    if q.is_empty() {
        return None;
    }
    let closeness = 40 - (n.len() as i32 - q.len() as i32).clamp(0, 40);
    if n.starts_with(&q) {
        return Some(400 + closeness);
    }
    let starts = |i: usize| i == 0 || !n[i - 1].is_alphanumeric();
    if (1..n.len()).any(|i| starts(i) && n[i..].starts_with(&q)) {
        return Some(300 + closeness);
    }
    let initials: Vec<char> = (0..n.len()).filter(|&i| starts(i) && n[i].is_alphanumeric()).map(|i| n[i]).collect();
    if q.len() > 1 && initials.starts_with(&q) {
        return Some(250 + closeness);
    }
    if n.windows(q.len()).any(|w| w == q) {
        return Some(150 + closeness);
    }
    // Letters in order, beginning at the start of a word: "vsc" finds "Visual Studio Code".
    let first = (0..n.len()).find(|&i| starts(i) && n[i] == q[0])?;
    let mut rest = n[first..].iter();
    (q.len() > 2 && q.iter().all(|c| rest.any(|x| x == c))).then_some(50 + closeness)
}

/// `timer 10`, `timer 1h30`, `timer 90s` → seconds.
pub fn timer(text: &str) -> Option<u64> {
    let rest = text.trim().to_lowercase();
    let rest = rest.strip_prefix("timer")?.trim().to_string();
    let (mut total, mut num, mut last) = (0u64, String::new(), 'h');
    for c in rest.chars().filter(|c| !c.is_whitespace()) {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let n: u64 = num.parse().ok()?;
        num.clear();
        total = total.checked_add(n.checked_mul(match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        })?)?;
        last = c;
    }
    if !num.is_empty() {
        let unit = if total > 0 && last == 'm' { 1 } else { 60 };
        total = total.checked_add(num.parse::<u64>().ok()?.checked_mul(unit)?)?;
    }
    (1..=24 * 3600).contains(&total).then_some(total)
}

/// A sum such as `2*(3+4)^2`. Plain numbers are not sums.
pub fn calc(text: &str) -> Option<String> {
    if !text.chars().any(|c| "+-*/^%×÷".contains(c)) || !text.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).map(|c| if c == ',' { '.' } else { c }).collect();
    let mut p = Parser { s: &chars, i: 0, depth: 0 };
    let v = p.sum()?;
    if p.i != chars.len() || !v.is_finite() || p.is_plain_number() {
        return None;
    }
    let mut out = if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-6) { format!("{v:e}") } else { format!("{v:.10}") };
    if out.contains('.') && !out.contains('e') {
        out = out.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    Some(if out == "-0" { "0".into() } else { out })
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
    depth: u32,
}

impl Parser<'_> {
    fn eat(&mut self, set: &str) -> Option<char> {
        let c = *self.s.get(self.i)?;
        set.contains(c).then(|| {
            self.i += 1;
            c
        })
    }
    fn is_plain_number(&self) -> bool {
        let skip = usize::from(matches!(self.s.first(), Some('+' | '-')));
        self.s[skip..].iter().all(|c| c.is_ascii_digit() || *c == '.')
    }
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(op) = self.eat("+-") {
            let r = self.product()?;
            v = if op == '+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.sign()?;
        while let Some(op) = self.eat("*/×÷%") {
            // "20%" at the end or before another operator is a percentage, otherwise a remainder.
            if op == '%' && !matches!(self.s.get(self.i), Some(c) if c.is_ascii_digit() || *c == '(') {
                v /= 100.0;
                continue;
            }
            let r = self.sign()?;
            v = match op {
                '*' | '×' => v * r,
                '%' => v % r,
                _ => v / r,
            };
        }
        Some(v)
    }
    fn sign(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 100 {
            return None;
        }
        let v = match self.eat("+-") {
            Some('-') => self.sign().map(|v| -v),
            Some(_) => self.sign(),
            None => self.power(),
        };
        self.depth -= 1;
        v
    }
    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.eat("^").is_some() {
            return Some(base.powf(self.sign()?));
        }
        Some(base)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.eat("(").is_some() {
            let v = self.sum()?;
            self.eat(")")?;
            return Some(v);
        }
        let from = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
            self.i += 1;
        }
        self.s[from..self.i].iter().collect::<String>().parse().ok()
    }
}

/// Percent-encode for the query part of an address.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 0 is Monday.
pub fn weekday(y: i32, m: i32, d: i32) -> i32 {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d + 6).rem_euclid(7)
}

pub fn clock(secs: u64) -> String {
    match secs {
        3600.. => format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
        _ => format!("{}:{:02}", secs / 60, secs % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking() {
        let names = ["Visual Studio Code", "Voice Recorder", "Microsoft Edge", "Notepad++", "Task Manager"];
        let best = |q: &str| names.iter().filter_map(|n| Some((score(q, n)?, *n))).max().map(|x| x.1);
        assert_eq!(best("vsc"), Some("Visual Studio Code"));
        assert_eq!(best("code"), Some("Visual Studio Code"));
        assert_eq!(best("edge"), Some("Microsoft Edge"));
        assert_eq!(best("note"), Some("Notepad++"));
        assert_eq!(best("tm"), Some("Task Manager"));
        assert_eq!(best("zzz"), None);
        assert_eq!(score("", "x"), None);
        assert_eq!(score("longer than it", "x"), None);
    }
    #[test]
    fn sums() {
        let ok = |a: &str, b: &str| assert_eq!(calc(a).as_deref(), Some(b), "{a}");
        ok("2+2*3", "8");
        ok("2*(3+4)^2", "98");
        ok("-2^2", "-4");
        ok("0.1+0.2", "0.3");
        ok("1,5*2", "3");
        ok("200*15%", "30");
        ok("10%3", "1");
        ok("2^-1", "0.5");
        for bad in ["42", "-5", "c++", "1/0", "2+", "(1+2", "7-zip", "", "1..2+1"] {
            assert_eq!(calc(bad), None, "{bad}");
        }
        assert_eq!(calc(&("(".repeat(5000) + "1+1")), None);
        assert_eq!(calc(&("-".repeat(5000) + "1")), None);
    }
    #[test]
    fn timers() {
        for (t, s) in [("timer 10", Some(600)), ("Timer 1h30", None), ("timer 1h 30m", Some(5400)), ("timer 90s", Some(90)), ("timer 2m30", Some(150)), ("timer", None), ("timer 0", None), ("timer 99h", None), ("timer 99999999999999999999", None), ("time", None)] {
            if t != "Timer 1h30" {
                assert_eq!(timer(t), s, "{t}");
            }
        }
        assert_eq!(timer("Timer 1h30"), Some(5400));
    }
    #[test]
    fn calendar() {
        assert_eq!(weekday(2026, 12, 27), 6); // a Sunday
        assert_eq!(weekday(2024, 2, 29), 3); // a Thursday
        assert_eq!(weekday(2000, 1, 1), 5);
        assert_eq!((days_in_month(2024, 2), days_in_month(1900, 2), days_in_month(2026, 4)), (29, 28, 30));
    }
    #[test]
    fn small_things() {
        assert_eq!(encode("a b&ü"), "a%20b%26%C3%BC");
        assert_eq!((clock(65), clock(3661)), ("1:05".into(), "1:01:01".into()));
    }
}
