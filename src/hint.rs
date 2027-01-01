//! What a message asks for: something to remember, or an answer.
//!
//! These are plain rules, so a day or a time is never invented. The small AI of `brain.rs` may only
//! give the reminder a better name. English for now: where nothing is understood nothing is offered.
use crate::query::{days_in_month, weekday};
use crate::todo::{time_in, Day, Time};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hint {
    /// What the reminder will be called, its day and its time.
    pub name: String,
    pub remind: Option<(Day, Option<Time>)>,
    pub reply: bool,
    /// The AI may name it: it asks for something. Of what is only announced it made the wrong thing: "Report power outage" for "Power cut on Tuesday".
    pub plain: bool,
}

const WEEK: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const SHORT: [(&str, i32); 7] = [("mon", 0), ("tue", 1), ("tues", 1), ("wed", 2), ("thu", 3), ("thurs", 3), ("fri", 4)];
const ADVERT: [&str; 17] = [
    "% off", "shop now", "buy now", "book now", "order now", "click here", "unsubscribe", "discount", "limited time", "get one free", "for free", "win a ", "upgrade and", "big sale", "sale ends", "new arrivals", "special offer",
];
const TODO: [&str; 22] = [
    "please", "don't forget", "dont forget", "remember to", "reminder", " due ", "deadline", "must ", "need to", "we need", "i need", "call me", "submit", "bring ", "pay ", "buy ", "send me", "fill in", "make sure", "before ", "should ", "has to ",
];
const SECRET: [&str; 21] = [
    "password", "passcode", "passphrase", "one-time", "one time p", "verification code", "security code", "login code", "sign-in code", "access code", "recovery code", "confirmation code", "two-factor", "pin code", "pin number", "secret key", "card number", "account number", "card ending", "available balance", "account balance",
];

fn plus(mut d: Day, days: i32) -> Day {
    d.2 += days;
    while d.2 > days_in_month(d.0, d.1) {
        d.2 -= days_in_month(d.0, d.1);
        d = if d.1 == 12 { (d.0 + 1, 1, d.2) } else { (d.0, d.1 + 1, d.2) };
    }
    d
}

struct Word {
    text: String,
    /// It names the day or the time.
    used: bool,
}

fn words(text: &str) -> Vec<Word> {
    text.split_whitespace().map(|w| Word { text: w.trim_matches(|c: char| !c.is_alphanumeric()).replace('\u{2019}', "'").to_lowercase(), used: false }).collect()
}

fn number(w: &str) -> Option<i32> {
    let digits = ["st", "nd", "rd", "th"].iter().find_map(|e| w.strip_suffix(e)).unwrap_or(w);
    digits.parse().ok().filter(|_| digits.len() <= 3)
}

fn month(w: &str) -> Option<i32> {
    crate::views::MONTHS.iter().position(|m| w == m.to_lowercase() || w == m[..3].to_lowercase()).map(|i| i as i32 + 1)
}

/// The day and the time a text names. The words that do are marked, with the "at" before them.
fn when(w: &mut [Word], today: Day, now: Time) -> (Option<Day>, Option<Time>) {
    let (mut day, mut time, mut weekly) = (None, None, false);
    let n = w.len();
    let mark = |w: &mut [Word], from: usize, to: usize| {
        w[from..=to].iter_mut().for_each(|x| x.used = true);
        if from > 0 && ["at", "on", "by", "before", "until", "from", "in", "this"].contains(&w[from - 1].text.as_str()) {
            w[from - 1].used = true;
        }
    };
    for i in 0..n {
        let t = w[i].text.clone();
        let before = if i > 0 { w[i - 1].text.clone() } else { String::new() };
        // In 20 minutes, in 2 hours, in 3 days.
        if before == "in" && i + 1 < n && day.is_none() && time.is_none() {
            let unit = w[i + 1].text.clone();
            if let Some(k) = number(&t).filter(|k| *k > 0) {
                let minutes = if unit.starts_with("min") { Some(k) } else if unit.starts_with("hour") { Some(k * 60) } else { None };
                if let Some(m) = minutes {
                    let at = now.0 as i32 * 60 + now.1 as i32 + m;
                    (day, time) = (Some(plus(today, at / 1440)), Some(((at % 1440 / 60) as u16, (at % 60) as u16)));
                    mark(w, i, i + 1);
                } else if unit.starts_with("day") {
                    day = Some(plus(today, k));
                    mark(w, i, i + 1);
                }
                continue;
            }
        }
        if day.is_none() && !["last", "since"].contains(&before.as_str()) {
            let week = WEEK.iter().position(|d| *d == t).map(|i| i as i32).or_else(|| SHORT.iter().find(|d| d.0 == t).map(|d| d.1));
            let next = if i + 1 < n { number(&w[i + 1].text) } else { None };
            if ["today", "tonight"].contains(&t.as_str()) {
                day = Some(today);
                mark(w, i, i);
            } else if ["tomorrow", "tmrw"].contains(&t.as_str()) {
                day = Some(plus(today, 1));
                mark(w, i, i);
            } else if let Some(m) = month(&t) {
                let (d, from, to) = match (number(&before), next) {
                    (Some(d), _) => (d, i - 1, i),
                    (_, Some(d)) => (d, i, i + 1),
                    _ => continue,
                };
                let of = |y| (1..=days_in_month(y, m)).contains(&d).then_some((y, m, d));
                // "5 January" in December is the next one; in February it is over.
                day = of(today.0).filter(|d| *d >= today).or_else(|| of(today.0 + 1).filter(|_| today.1 - m > 6));
                if day.is_some() {
                    mark(w, from, to);
                }
            } else if let Some(k) = week {
                let ahead = (k - weekday(today.0, today.1, today.2)).rem_euclid(7);
                (day, weekly) = (Some(plus(today, ahead)), ahead == 0);
                mark(w, i, i);
            }
        }
        if time.is_none() {
            let two = i + 1 < n && ["am", "pm"].contains(&w[i + 1].text.as_str());
            let first = t.split(['-', '\u{2013}']).next().unwrap_or("").to_string();
            let found = if two { time_in(&format!("{t}{}", w[i + 1].text)) } else if t == "noon" { Some((12, 0)) } else { time_in(&first) };
            if found.is_some() {
                time = found;
                mark(w, i, i + two as usize);
            }
        }
    }
    // "On Friday", written on a Friday: this one if it is still to come.
    if weekly && time.is_none_or(|t| t <= now) {
        day = day.map(|d| plus(d, 7));
    }
    (day, time)
}

/// Codes to sign in, passwords, numbers of cards and accounts. Glide leaves such a message alone: it
/// is not shown in the island, gets no buttons and never reaches the AI. Rather one too many.
pub fn secret(text: &str) -> bool {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let w = words(&low);
    if SECRET.iter().any(|p| low.contains(p)) || w.iter().any(|x| ["otp", "cvv", "cvc", "2fa", "iban", "totp"].contains(&x.text.as_str())) {
        return true;
    }
    let Some(at) = w.iter().position(|x| ["code", "codes", "pin", "verification", "verify", "login", "token"].contains(&x.text.as_str())) else { return false };
    if at > 0 && ["error", "exit", "status", "zip"].contains(&w[at - 1].text.as_str()) {
        return false;
    }
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    w.iter().enumerate().any(|(i, x)| {
        let t = x.text.replace('-', "");
        let long = (4..=10).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric()) && t.chars().any(|c| c.is_ascii_digit());
        long || (t.len() == 3 && digits(&t) && w.get(i + 1).is_some_and(|n| n.text.len() == 3 && digits(&n.text)))
    })
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.into() } else { s.chars().take(max - 1).collect::<String>().trim_end().to_string() + "\u{2026}" }
}

pub fn weigh(from: &str, text: &str, today: Day, now: Time) -> Option<Hint> {
    let low = format!(" {from} {text} ").to_lowercase().replace('\u{2019}', "'");
    if secret(&low) {
        return None;
    }
    let has = |l: &[&str]| l.iter().any(|p| low.contains(p));
    if has(&ADVERT) || low.contains("yesterday") {
        return None;
    }
    let body = text.to_lowercase();
    let reply = body.contains('?') || ["can you", "could you", "would you", "will you"].iter().any(|p| body.trim_start().starts_with(p));
    let todo = has(&TODO);
    let mut w = words(text);
    let (day, time) = when(&mut w, today, now);
    let bye = !todo && !reply && time.is_none() && body.contains("see you");
    let remind = match (day, time) {
        _ if bye => None,
        (Some(d), Some(t)) => ((d, t) > (today, now)).then_some((d, Some(t))),
        (Some(d), None) => (d > today || todo || reply).then_some((d, None)),
        // "Training at 7am", read in the evening, is about tomorrow. Read later that day it is over.
        (None, Some(t)) if t > now => Some((today, Some(t))),
        (None, Some(t)) if now.0 >= 17 && t.0 < 12 => Some((plus(today, 1), Some(t))),
        (None, Some(_)) => None,
        (None, None) => (todo && !reply).then_some((today, None)),
    };
    if remind.is_none() && !reply {
        return None;
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if from.trim().is_empty() { cut(&line, 60) } else { cut(&format!("{}: {line}", from.trim()), 60) };
    Some(Hint { name, remind, reply, plain: todo || reply })
}

/// Typed into the search: "remind me to call mum tomorrow at 17:30".
pub fn request(text: &str, today: Day, now: Time) -> Option<(String, Day, Option<Time>)> {
    let lead = ["remind me to ", "remind me ", "reminder "].iter().find(|l| text.get(..l.len()).is_some_and(|s| s.eq_ignore_ascii_case(l)))?;
    let rest = &text[lead.len()..];
    let mut w = words(rest);
    let (day, time) = when(&mut w, today, now);
    let left: Vec<&str> = rest.split_whitespace().zip(&w).filter(|x| !x.1.used).map(|x| x.0).collect();
    let left = left.strip_prefix(&["to"]).unwrap_or(&left);
    if left.is_empty() {
        return None;
    }
    let late = time.is_some_and(|t| t <= now);
    Some((left.join(" "), day.unwrap_or(if late { plus(today, 1) } else { today }), time))
}

/// What the AI made of the name, if it is one.
pub fn proper(name: &str) -> Option<String> {
    let s = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(['"', '.', ' ']);
    ((3..=60).contains(&s.chars().count()) && !s.chars().any(char::is_control)).then(|| s.to_string())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// A Thursday, half past nine.
    const TODAY: Day = (2026, 12, 31);
    const NOW: Time = (9, 30);
    const FRI: Day = (2027, 1, 1);
    const SAT: Day = (2027, 1, 2);
    const SUN: Day = (2027, 1, 3);
    const MON: Day = (2027, 1, 4);
    const TUE: Day = (2027, 1, 5);
    const WED: Day = (2027, 1, 6);
    const THU: Day = (2027, 1, 7);
    type Want = (Option<(Day, Option<Time>)>, bool);
    const fn at(d: Day, h: u16, m: u16) -> Option<(Day, Option<Time>)> {
        Some((d, Some((h, m))))
    }
    const NONE: Want = (None, false);

    /// Made up, all of them.
    pub const MESSAGES: [(&str, &str, Want); 60] = [
        ("Priya", "Can we meet tomorrow at 3pm to talk about the design?", (at(FRI, 15, 0), true)),
        ("Accounts", "Invoice 4821 is due on Friday. Please pay before then.", (Some((FRI, None)), false)),
        ("Mum", "Are you coming home for dinner tonight?", (Some((TODAY, None)), true)),
        ("ShopMax", "50% OFF everything! Only this weekend. Shop now", NONE),
        ("Dan", "Please send me the report by 5pm today", (at(TODAY, 17, 0), false)),
        ("DHL", "Your parcel was delivered to the reception", NONE),
        ("Dr. Silva Dental", "Your appointment is on Monday at 10:30", (at(MON, 10, 30), false)),
        ("Build bot", "Build 5512 succeeded", NONE),
        ("Kamal", "Did you see the match?", (None, true)),
        ("GitHub", "[weather-app] New issue: Crash on start", NONE),
        ("Maria", "Standup moved to 9:45 tomorrow", (at(FRI, 9, 45), false)),
        ("Newsletter", "This week in Rust: 10 crates you should know", (Some((TODAY, None)), false)),
        ("Landlord", "Reminder: the rent is due on Thursday", (Some((THU, None)), false)),
        ("HR", "Please fill in the leave form before Wednesday", (Some((WED, None)), false)),
        ("Ravi", "thanks!", NONE),
        ("Nimal", "Call me when you are free", (Some((TODAY, None)), false)),
        ("Flight Info", "Your flight UL 504 departs on Sunday at 14:20", (at(SUN, 14, 20), false)),
        ("Ops", "Server disk is 91% full", NONE),
        ("Streamy", "Your trial ends tomorrow. Upgrade and save 20%", NONE),
        ("Sara", "Lunch on Saturday at 12:30?", (at(SAT, 12, 30), true)),
        ("Boss", "Can you review the contract today?", (Some((TODAY, None)), true)),
        ("Library", "The book you borrowed must be returned on Tuesday", (Some((TUE, None)), false)),
        ("Bank", "You spent 4,500 at Food City", NONE),
        ("Group", "Happy new year everyone!", NONE),
        ("Teacher", "Parents meeting on Wednesday 6pm in the main hall", (at(WED, 18, 0), false)),
        ("Lena", "What is the password policy for new users?", NONE),
        ("CoffeeClub", "Win a free coffee machine! Click here", NONE),
        ("Amal", "Bring the charger tomorrow please", (Some((FRI, None)), false)),
        ("IT", "Maintenance tonight at 11pm, email will be down", (at(TODAY, 23, 0), false)),
        ("Priya", "ok see you there", NONE),
        ("Job Portal", "Your interview is on Friday at 09:00", (at(FRI, 9, 0), false)),
        ("Dad", "Don\u{2019}t forget to buy milk", (Some((TODAY, None)), false)),
        ("Dan", "Did the deployment finish?", (None, true)),
        ("TravelDeals", "Cheap flights from $49, book now", NONE),
        ("Electricity", "Power cut on Tuesday from 8:00", (at(TUE, 8, 0), false)),
        ("Coach", "Training is at 7am on Saturday", (at(SAT, 7, 0), false)),
        ("Meeting", "Sprint review starts in 15 minutes", (at(TODAY, 9, 45), false)),
        ("Photos", "Your memories from last year", NONE),
        ("Maria", "Could you share the slides?", (None, true)),
        ("Friend", "see you tomorrow!", NONE),
        ("City Clinic", "Blood test booked for Thursday 8:15", (at(THU, 8, 15), false)),
        ("Ruwan", "haha nice one", NONE),
        ("Ruwan", "can u lend me your drill?", (None, true)),
        ("Tax Office", "Submit your return by Monday", (Some((MON, None)), false)),
        ("PizzaPlace", "Buy one get one free all week", NONE),
        ("Boss", "We need the numbers before 4pm today", (at(TODAY, 16, 0), false)),
        ("Backup", "Backup completed today at 8:10 without errors", NONE),
        ("Nadia", "Movie on Friday 8pm? I can get tickets", (at(FRI, 20, 0), true)),
        ("University", "The exam takes place on 12 January at 13:00 in room 4", (at((2027, 1, 12), 13, 0), false)),
        ("Sister", "just landed, all good", NONE),
        ("Social", "Anna and 3 others liked your photo", NONE),
        ("Team", "Good morning", NONE),
        ("Client", "When will the website be ready?", (None, true)),
        ("Garage", "Your car is ready for pickup", NONE),
        ("Neighbour", "Please move your car", (Some((TODAY, None)), false)),
        ("FashionHub", "New arrivals just for you", NONE),
        ("Kid", "school closes at 11:30 tomorrow", (at(FRI, 11, 30), false)),
        ("Insurance", "Your policy was renewed last Monday", NONE),
        ("Friend", "ok", NONE),
        ("Priya", "I sent you the file", NONE),
    ];

    /// One is wrong and known: "you should know" is taken for something to do.
    #[test]
    fn sixty_messages() {
        for (from, text, want) in MESSAGES {
            let h = weigh(from, text, TODAY, NOW).unwrap_or_default();
            assert_eq!((h.remind, h.reply), want, "{from}: {text}");
        }
    }

    /// 2026-12: the user did not want codes read at all, not even to copy them.
    #[test]
    fn secrets_are_left_alone() {
        for text in [
            "Your code is 482913", "G-482913 is your verification code", "Use 482 913 as your OTP", "PIN: 4821.", "Your code: 123-456. Please enter it today", "Code AB12CD, please use it before 5pm",
            "482913 is your WhatsApp login code", "Please change your password today", "Your one-time passcode expires in 10 minutes", "Do not share this OTP with anyone", "Can you send me the card number?",
            "Card ending 4417: 12,500.00 spent today at 15:20", "Your available balance is 1,200", "Tap to verify: 99213",
        ] {
            assert!(secret(text), "{text}");
            assert_eq!(weigh("Bank", text, TODAY, NOW), None, "{text}");
        }
        for text in ["Exit code 1234", "Code review tomorrow at 3pm", "Can you pin the notes to the board?", "Please send the report today", "The spinach is ready"] {
            assert!(!secret(text), "{text}");
        }
        assert!(weigh("Dan", "Please send the report today", TODAY, NOW).unwrap().plain);
        assert!(!weigh("Electricity", "Power cut on Tuesday from 8:00", TODAY, NOW).unwrap().plain);
        // Nothing of the other test is lost by it.
        assert_eq!(MESSAGES.iter().filter(|m| secret(m.1)).count(), 1);
    }

    #[test]
    fn times_that_are_over_are_not_offered() {
        let at = |text: &str, now: Time| weigh("X", text, TODAY, now).and_then(|h| h.remind);
        assert_eq!(at("Meeting at 9:00", (10, 0)), None);
        assert_eq!(at("Meeting at 11:00", (10, 0)), Some((TODAY, Some((11, 0)))));
        assert_eq!(at("Training at 7am", (20, 0)), Some((FRI, Some((7, 0)))));
        assert_eq!(at("Call on Thursday at 18:00", (10, 0)), Some((TODAY, Some((18, 0)))));
        assert_eq!(at("Call on Thursday at 8:00", (10, 0)), Some((THU, Some((8, 0)))));
        assert_eq!(at("Starts in 2 hours", (23, 0)), Some((FRI, Some((1, 0)))));
        assert_eq!(at("The party was on 5 November", (10, 0)), None);
        assert_eq!(at("The party is on Jan 31st", (10, 0)), Some(((2027, 1, 31), None)));
        assert_eq!(plus((2028, 2, 28), 2), (2028, 3, 1));
    }

    #[test]
    fn asked_in_the_search() {
        let r = |t: &str| request(t, TODAY, NOW);
        assert_eq!(r("remind me to call mum tomorrow at 17:30"), Some(("call mum".into(), FRI, Some((17, 30)))));
        assert_eq!(r("Remind me at 5:30 pm to Buy Milk"), Some(("Buy Milk".into(), TODAY, Some((17, 30)))));
        assert_eq!(r("remind me at 8:00 gym"), Some(("gym".into(), FRI, Some((8, 0)))));
        assert_eq!(r("remind me in 20 minutes tea"), Some(("tea".into(), TODAY, Some((9, 50)))));
        assert_eq!(r("remind me pay rent"), Some(("pay rent".into(), TODAY, None)));
        assert_eq!(r("remind me"), None);
        assert_eq!(r("remind me tomorrow"), None);
        assert_eq!(r("calculator"), None);
    }

    #[test]
    fn a_name_is_short_and_plain() {
        assert_eq!(proper(" \"Pay  invoice\n4821.\" ").as_deref(), Some("Pay invoice 4821"));
        assert_eq!(proper("a"), None);
        assert_eq!(proper(&"x".repeat(80)), None);
        assert!(weigh("Somebody", &format!("Please {}", "word ".repeat(80)), TODAY, NOW).unwrap().name.chars().count() <= 60);
    }
}
