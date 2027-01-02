//! The weather of a town somebody typed in, and what to wear and take along for it.
//!
//! It comes from open-meteo.com, which wants no account and no key. What is sent: the name that
//! was typed, and after that the middle of the chosen town. Before there is a town, nothing is.
use crate::app::{post, Msg};
use crate::brain::tool;
use serde_json::Value;
use std::process::Stdio;
use std::time::Duration;

/// How often it is asked for, and how soon again if that did not work.
pub const OFTEN: Duration = Duration::from_secs(30 * 60);
pub const AGAIN: Duration = Duration::from_secs(3 * 60);
/// Towns to choose from.
pub const TOWNS: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Town {
    pub name: String,
    /// Which one: the region and the country.
    pub more: String,
    pub at: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sky {
    Clear,
    Partly,
    Clouds,
    Fog,
    Drizzle,
    Rain,
    Downpour,
    Ice,
    Snow,
    Storm,
}

/// From the numbers of the World Meteorological Organization.
pub fn sky(code: u8) -> Sky {
    match code {
        0 => Sky::Clear,
        1 | 2 => Sky::Partly,
        45 | 48 => Sky::Fog,
        51 | 53 | 55 => Sky::Drizzle,
        56 | 57 | 66 | 67 => Sky::Ice,
        61 | 63 | 80 => Sky::Rain,
        65 | 81 | 82 => Sky::Downpour,
        71 | 73 | 75 | 77 | 85 | 86 => Sky::Snow,
        95.. => Sky::Storm,
        _ => Sky::Clouds,
    }
}

impl Sky {
    pub fn name(self) -> &'static str {
        match self {
            Sky::Clear => "Clear",
            Sky::Partly => "Partly cloudy",
            Sky::Clouds => "Cloudy",
            Sky::Fog => "Fog",
            Sky::Drizzle => "Light rain",
            Sky::Rain => "Rain",
            Sky::Downpour => "Heavy rain",
            Sky::Ice => "Freezing rain",
            Sky::Snow => "Snow",
            Sky::Storm => "Thunderstorm",
        }
    }
    pub fn picture(self, day: bool) -> &'static str {
        match self {
            Sky::Clear if day => "☀️",
            Sky::Clear => "🌙",
            Sky::Partly if day => "⛅",
            Sky::Partly | Sky::Clouds => "☁️",
            Sky::Fog => "🌫️",
            Sky::Drizzle if day => "🌦️",
            Sky::Drizzle | Sky::Rain | Sky::Downpour | Sky::Ice => "🌧️",
            Sky::Snow => "🌨️",
            Sky::Storm => "⛈️",
        }
    }
    fn wet(self) -> bool {
        matches!(self, Sky::Drizzle | Sky::Rain | Sky::Downpour | Sky::Ice | Sky::Snow | Sky::Storm)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hour {
    pub at: i64,
    pub temp: f32,
    pub feels: f32,
    pub code: u8,
    /// Of rain or snow, in percent.
    pub chance: u8,
    pub uv: f32,
    /// Kilometres an hour.
    pub gust: f32,
    pub day: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Day {
    pub at: i64,
    pub code: u8,
    pub high: f32,
    pub low: f32,
    pub chance: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    /// When it was asked for, and how far the clocks there are from UTC.
    pub read: i64,
    pub offset: i64,
    pub temp: f32,
    pub feels: f32,
    pub wind: f32,
    pub code: u8,
    pub day: bool,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

/// Something to wear, to take along or to think of.
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub picture: &'static str,
    /// What, in a few words, and why.
    pub what: String,
    pub why: String,
}

fn tip(picture: &'static str, what: &str, why: String) -> Tip {
    Tip { picture, what: what.into(), why }
}

pub fn degrees(c: f32, fahrenheit: bool) -> String {
    let v = (if fahrenheit { c * 1.8 + 32.0 } else { c }).round();
    // There is no minus zero.
    format!("{}°", if v == 0.0 { 0 } else { v as i32 })
}

impl Weather {
    /// Hour and minute there.
    pub fn clock(&self, at: i64) -> (u16, u16) {
        let s = (at + self.offset).rem_euclid(86_400);
        ((s / 3600) as u16, (s / 60 % 60) as u16)
    }
    /// 0 is Monday.
    pub fn weekday(&self, at: i64) -> usize {
        ((at + self.offset).div_euclid(86_400) + 3).rem_euclid(7) as usize
    }
    /// From the one that is running now.
    pub fn ahead(&self, now: i64, hours: usize) -> impl Iterator<Item = &Hour> + Clone {
        self.hours.iter().filter(move |h| h.at + 3600 > now).take(hours)
    }
    /// Too old to say anything about now.
    pub fn stale(&self, now: i64) -> bool {
        now - self.read > 6 * 3600
    }
    /// When it begins, if it is dry now, and when it ends. `None`: it stays dry for so many hours.
    pub fn wet(&self, now: i64, hours: usize) -> Option<Wet> {
        let falls = |h: &&Hour| sky(h.code).wet() && h.chance >= 40;
        let first = if sky(self.code).wet() { None } else { Some(self.ahead(now, hours).find(falls)?.at) };
        let from = first.unwrap_or(now);
        let all = || self.ahead(now, 24).filter(move |h| h.at + 3600 > from);
        let end = all().find(|h| !falls(h)).map(|h| h.at);
        // The sky now counts as long as it rains now.
        let now_too = first.is_none().then(|| sky(self.code));
        let skies: Vec<Sky> = now_too.into_iter().chain(all().take_while(|h| falls(h)).map(|h| sky(h.code))).collect();
        Some(Wet { from: first.filter(|f| *f > now), end: end.filter(|e| *e > now + 1200), storm: skies.contains(&Sky::Storm), snow: skies.contains(&Sky::Snow), ice: skies.contains(&Sky::Ice) })
    }

    /// The most important first. Plain rules, so the same weather always says the same.
    pub fn tips(&self, now: i64, fahrenheit: bool, time: impl Fn((u16, u16)) -> String) -> Vec<Tip> {
        let mut out = vec![];
        let deg = |c| degrees(c, fahrenheit);
        let soon = || self.ahead(now, 8);
        let feels = || soon().map(|h| h.feels).chain([self.feels]);
        let (cold, hot) = (feels().fold(f32::MAX, f32::min), feels().fold(f32::MIN, f32::max));
        let gust = soon().map(|h| h.gust).chain([self.wind]).fold(0.0, f32::max);
        if let Some(w) = self.wet(now, 12) {
            let when = match (w.from, w.end) {
                (Some(f), _) => format!("from about {}", time(self.clock(f))),
                (None, Some(e)) => format!("until about {}", time(self.clock(e))),
                _ => "for the rest of the day".into(),
            };
            if w.storm {
                out.push(tip("⛈️", "Stay inside if you can", format!("thunderstorm {when}")));
            }
            if w.snow {
                out.push(tip("🥾", "Warm, waterproof boots", format!("snow {when}")));
            }
            if w.ice {
                out.push(tip("🧊", "Walk and drive slowly", format!("freezing rain {when}, the ground can be ice")));
            }
            if !w.snow {
                let rain = if w.storm || w.ice { "it will be wet".into() } else { format!("rain {when}") };
                out.push(if gust >= 50.0 { tip("🧥", "A raincoat, not an umbrella", format!("{rain}, with strong wind")) } else { tip("☂️", "Take an umbrella", rain) });
            }
        } else if gust >= 60.0 {
            out.push(tip("💨", "Hold on to your hat", format!("wind up to {gust:.0} km/h")));
        }
        let feel = format!("it feels like {}", deg(cold));
        out.push(match cold {
            _ if hot >= 32.0 => tip("🩳", "Light clothes, and drink water", format!("it feels like {}", deg(hot))),
            ..=-10.0 => tip("🧣", "Thick coat, hat, scarf and gloves", feel),
            ..=3.0 => tip("🧤", "Warm coat, hat and gloves", feel),
            ..=10.0 => tip("🧥", "A warm jacket", feel),
            ..=17.0 => tip("🧥", "A light jacket", feel),
            ..=22.0 => tip("👕", "Long sleeves are enough", feel),
            _ => tip("👕", "A T-shirt is enough", feel),
        });
        if soon().any(|h| h.day && h.uv >= 6.0) {
            out.push(tip("🧴", "Sunscreen and a hat", "the sun is strong today".into()));
        }
        if sky(self.code) == Sky::Fog || soon().take(3).any(|h| sky(h.code) == Sky::Fog) {
            out.push(tip("🚗", "Lights on when you drive", "there is fog".into()));
        }
        if out.len() == 1 && !self.day && sky(self.code) == Sky::Clear {
            out.push(tip("✨", "Look up", "the sky is clear tonight".into()));
        }
        out.truncate(4);
        out
    }

    /// Said once before it gets wet: the hour it is about, and the words.
    pub fn warning(&self, now: i64, time: impl Fn((u16, u16)) -> String) -> Option<(i64, String)> {
        let w = self.wet(now, 2)?;
        let from = w.from.filter(|f| *f - now <= 3600 && !self.stale(now))?;
        let (what, then) = match () {
            _ if w.storm => ("Thunderstorm", "Stay inside if you can"),
            _ if w.snow => ("Snow", "Put on warm boots"),
            _ if w.ice => ("Freezing rain", "Walk slowly"),
            _ => ("Rain", "Take an umbrella"),
        };
        Some((from, format!("{what} from about {}. {then}", time(self.clock(from)))))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wet {
    /// `None`: it falls already.
    pub from: Option<i64>,
    /// `None`: nobody knows yet.
    pub end: Option<i64>,
    pub storm: bool,
    pub snow: bool,
    pub ice: bool,
}

fn get(url: &str) -> Result<Value, String> {
    let out = tool("curl.exe").args(["-fsS", "--proto", "=https", "--max-time", "20", "--max-filesize", "500000"]).arg(url).stdout(Stdio::piped()).output().map_err(|_| "Windows could not ask for it")?;
    if !out.status.success() {
        return Err("The weather service could not be reached".into());
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "The answer could not be read".into())
}

fn read_towns(v: &Value) -> Vec<Town> {
    let text = |t: &Value, k: &str| t[k].as_str().unwrap_or("").to_string();
    let all = v["results"].as_array().into_iter().flatten().filter_map(|t| {
        let name = text(t, "name");
        let more: Vec<String> = [text(t, "admin1"), text(t, "country")].into_iter().filter(|s| !s.is_empty() && *s != name).collect();
        // The middle of a town, to about a kilometre.
        let place = |k: &str| t[k].as_f64().map(|v| (v * 100.0).round() as f32 / 100.0);
        Some(Town { more: more.join(", "), at: [place("latitude")?, place("longitude")?], name })
    });
    all.take(TOWNS).collect()
}

fn read(v: &Value, now: i64) -> Option<Weather> {
    let (c, h, d) = (&v["current"], &v["hourly"], &v["daily"]);
    let num = |v: &Value| v.as_f64().map(|n| n as f32);
    let list = |v: &Value, k: &str, i: usize| num(&v[k][i]).unwrap_or(0.0);
    let whole = |v: &Value, k: &str| v[k].as_array().map_or(0, Vec::len);
    let hours = (0..whole(h, "time").min(48)).filter_map(|i| {
        Some(Hour {
            at: h["time"][i].as_i64()?,
            temp: num(&h["temperature_2m"][i])?,
            feels: num(&h["apparent_temperature"][i])?,
            code: h["weather_code"][i].as_u64()? as u8,
            chance: list(h, "precipitation_probability", i) as u8,
            uv: list(h, "uv_index", i),
            gust: list(h, "wind_gusts_10m", i),
            day: list(h, "is_day", i) > 0.5,
        })
    });
    let days = (0..whole(d, "time").min(7)).filter_map(|i| {
        Some(Day { at: d["time"][i].as_i64()?, code: d["weather_code"][i].as_u64()? as u8, high: num(&d["temperature_2m_max"][i])?, low: num(&d["temperature_2m_min"][i])?, chance: list(d, "precipitation_probability_max", i) as u8 })
    });
    Some(Weather {
        read: now,
        offset: v["utc_offset_seconds"].as_i64().filter(|o| o.abs() <= 86_400)?,
        temp: num(&c["temperature_2m"])?,
        feels: num(&c["apparent_temperature"])?,
        wind: num(&c["wind_speed_10m"]).unwrap_or(0.0),
        code: c["weather_code"].as_u64()? as u8,
        day: c["is_day"].as_u64() != Some(0),
        hours: hours.collect(),
        days: days.collect(),
    })
}

/// Towns with this name; they come as `Msg::Towns`.
pub fn find(name: String, nr: u32) {
    let _ = std::thread::Builder::new().name("towns".into()).spawn(move || {
        let url = format!("https://geocoding-api.open-meteo.com/v1/search?count={TOWNS}&language=en&format=json&name={}", crate::query::encode(name.trim()));
        post(Msg::Towns(nr, get(&url).map(|v| read_towns(&v))));
    });
}

/// It comes as `Msg::Weather`, with the place it is for.
pub fn ask(at: [f32; 2]) {
    let _ = std::thread::Builder::new().name("weather".into()).spawn(move || {
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,apparent_temperature,weather_code,is_day,wind_speed_10m\
             &hourly=temperature_2m,apparent_temperature,weather_code,precipitation_probability,uv_index,wind_gusts_10m,is_day\
             &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&forecast_days=6&forecast_hours=36&timeformat=unixtime&timezone=auto",
            at[0], at[1]
        );
        let got = get(&url).and_then(|v| read(&v, crate::ai::now()).ok_or("The answer could not be read".into()));
        post(Msg::Weather(at, got.map(Box::new)));
    });
}

/// For pictures and tests: dry in the morning, rain from the fourth hour on.
pub fn invented(now: i64) -> Weather {
    let from = now - now.rem_euclid(3600);
    let codes = [1, 2, 3, 3, 61, 63, 80, 2, 1, 0, 0, 0];
    let hours = (0..24).map(|i| {
        let code = codes[i % 12];
        let warm = (i as f32 / 4.0).sin();
        Hour { at: from + 3600 * i as i64, temp: 21.0 + 3.0 * warm, feels: 21.5 + 3.0 * warm, code, chance: if code >= 61 { 75 } else { 5 }, uv: 3.0, gust: 22.0, day: i < 9 }
    });
    let days = [(63, 24.0, 17.0, 75), (2, 26.0, 16.0, 10), (0, 28.0, 17.0, 0), (95, 25.0, 18.0, 80), (3, 22.0, 15.0, 20), (71, 1.0, -4.0, 60)];
    let midnight = now - now.rem_euclid(86_400);
    Weather { read: now - 240, offset: 0, temp: 21.0, feels: 21.5, wind: 12.0, code: 2, day: true, hours: hours.collect(), days: days.iter().enumerate().map(|(i, d)| Day { at: midnight + 86_400 * i as i64, code: d.0, high: d.1, low: d.2, chance: d.3 }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_798_452_000;

    /// So many hours of the same weather.
    fn steady(code: u8, feels: f32) -> Weather {
        let hours = (0..24).map(|i| Hour { at: NOW + 3600 * i, temp: feels, feels, code, chance: if sky(code).wet() { 90 } else { 0 }, uv: 1.0, gust: 10.0, day: true }).collect();
        Weather { read: NOW, temp: feels, feels, code, day: true, hours, ..Default::default() }
    }
    fn says(w: &Weather) -> Vec<String> {
        w.tips(NOW, false, |t| format!("{}:{:02}", t.0, t.1)).iter().map(|t| format!("{}: {}", t.what, t.why)).collect()
    }

    #[test]
    fn rain_wants_an_umbrella_and_snow_wants_boots() {
        assert_eq!(says(&steady(61, 26.0)), ["Take an umbrella: rain for the rest of the day", "A T-shirt is enough: it feels like 26°"]);
        assert_eq!(says(&steady(73, -4.0)), ["Warm, waterproof boots: snow for the rest of the day", "Warm coat, hat and gloves: it feels like -4°"]);
        assert!(says(&steady(0, 20.0)).iter().all(|t| !t.contains("umbrella")));
        let mut w = steady(63, 12.0);
        w.hours[2].gust = 70.0;
        assert!(says(&w)[0].starts_with("A raincoat, not an umbrella"));
        assert!(says(&steady(95, 24.0))[0].starts_with("Stay inside"));
        assert!(says(&steady(66, 0.0))[0].starts_with("Walk and drive slowly"));
        assert!(says(&steady(45, 8.0)).iter().any(|t| t.contains("fog")));
        assert_eq!(says(&steady(2, 35.0)), ["Light clothes, and drink water: it feels like 35°"]);
    }

    #[test]
    fn it_says_when() {
        let w = invented(NOW);
        assert_eq!(says(&w)[0], "Take an umbrella: rain from about 14:00");
        // In another place the clocks say something else.
        assert!(says(&Weather { offset: 19_800, ..w.clone() })[0].ends_with("19:30"));
        let t = |t: (u16, u16)| format!("{}:{:02}", t.0, t.1);
        // An hour before, not earlier, and not once it rains.
        assert_eq!(w.warning(NOW, t), None);
        assert_eq!(w.warning(NOW + 3 * 3600 + 60, t), Some((NOW + 4 * 3600, "Rain from about 14:00. Take an umbrella".into())));
        assert_eq!(Weather { code: 61, ..w.clone() }.warning(NOW + 3 * 3600 + 60, t), None);
        let wet = Weather { code: 61, ..w }.wet(NOW + 4 * 3600 + 60, 12).unwrap();
        assert_eq!((wet.from, wet.end), (None, Some(NOW + 7 * 3600)));
    }

    /// Whatever comes, there is something to say, and never too much.
    #[test]
    fn every_weather_has_an_answer() {
        for code in 0..=99 {
            for feels in -40..50 {
                let n = says(&steady(code, feels as f32)).len();
                assert!((1..=4).contains(&n), "{code} {feels}");
            }
        }
        // Even if the service sent hardly anything.
        assert!(!says(&Weather::default()).is_empty());
    }

    #[test]
    fn what_the_service_answers() {
        let v: Value = serde_json::from_str(r#"{"results":[{"name":"Oslo","latitude":59.91273,"longitude":10.74609,"country":"Norway","admin1":"Oslo"},{"name":"Broken"},{"name":"Oslo","latitude":48.19526,"longitude":-97.13202,"country":"United States","admin1":"Minnesota"}]}"#).unwrap();
        let t = read_towns(&v);
        assert_eq!((t.len(), t[0].more.as_str(), t[0].at), (2, "Norway", [59.91, 10.75]));
        assert_eq!(t[1].more, "Minnesota, United States");
        assert!(read_towns(&serde_json::json!({})).is_empty());
        let v: Value = serde_json::from_str(r#"{"utc_offset_seconds":3600,"current":{"temperature_2m":0.1,"apparent_temperature":-4.9,"weather_code":51,"is_day":1,"wind_speed_10m":17.6},
            "hourly":{"time":[1798894800,1798898400],"temperature_2m":[0.1,null],"apparent_temperature":[-4.9,-4.9],"weather_code":[51,51],"precipitation_probability":[69,null],"uv_index":[0.1,0.05],"wind_gusts_10m":[32.0,31.0],"is_day":[1,1]},
            "daily":{"time":[1798844400],"weather_code":[73],"temperature_2m_max":[0.4],"temperature_2m_min":[-1.1],"precipitation_probability_max":[73]}}"#).unwrap();
        let w = read(&v, NOW).unwrap();
        assert_eq!((w.hours.len(), w.hours[0].chance, w.days[0].high, w.code), (1, 69, 0.4, 51));
        // Saturday, 2 January 2027, began there at that moment.
        assert_eq!((w.weekday(1_798_844_400), w.clock(1_798_844_400)), (5, (0, 0)));
        assert_eq!(read(&serde_json::json!({"error": true}), NOW), None);
    }

    #[test]
    fn two_ways_to_count_degrees() {
        assert_eq!((degrees(-0.3, false), degrees(21.4, false), degrees(-40.0, true), degrees(20.0, true)), ("0°".into(), "21°".into(), "-40°".into(), "68°".into()));
    }
}
