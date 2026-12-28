//! Which country an address belongs to, and the land as dots. All from a list inside the program, so nobody is asked.
//!
//! `assets/geo.bin`, made by `tools/geo.py`: countries (code, place, name), 144 x 54 bits of land from 80 north, 180 west in steps of
//! 2.5 degrees, then for IPv4 and for the first half of IPv6 where each country begins.
use std::sync::LazyLock;

static DATA: &[u8] = include_bytes!("../assets/geo.bin");
pub const DOTS: (usize, usize) = (144, 54);

pub struct Country {
    pub name: &'static str,
    /// East and north, in degrees.
    pub at: (f32, f32),
}

/// So many ranges; where their beginnings and where their countries are.
struct Table(usize, usize, usize);

struct Geo {
    countries: Vec<Country>,
    land: usize,
    v4: Table,
    v6: Table,
}

static GEO: LazyLock<Geo> = LazyLock::new(|| {
    let mut at = 1;
    let countries = (0..DATA[0])
        .map(|_| {
            let short = |i: usize| i16::from_le_bytes([DATA[at + i], DATA[at + i + 1]]) as f32 / 100.0;
            let (place, n) = ((short(2), short(4)), DATA[at + 6] as usize);
            let name = std::str::from_utf8(&DATA[at + 7..at + 7 + n]).unwrap_or("?");
            at += 7 + n;
            Country { name, at: place }
        })
        .collect();
    let land = at + 2;
    at = land + DOTS.0 * DOTS.1 / 8;
    let mut table = |size: usize| {
        let n = u32::from_le_bytes(DATA[at..at + 4].try_into().unwrap()) as usize;
        let t = Table(n, at + 4, at + 4 + n * size);
        at = t.2 + n;
        t
    };
    let v4 = table(4);
    let v6 = table(8);
    Geo { countries, land, v4, v6 }
});

pub fn land(x: usize, y: usize) -> bool {
    let i = y * DOTS.0 + x;
    DATA[GEO.land + i / 8] >> (i % 8) & 1 == 1
}

pub fn country(i: u8) -> Option<&'static Country> {
    GEO.countries.get((i as usize).checked_sub(1)?)
}

fn find(t: &Table, size: usize, v: u64) -> u8 {
    let begin = |i: usize| DATA[t.1 + i * size..][..size].iter().rev().fold(0u64, |n, b| n << 8 | *b as u64);
    let (mut lo, mut hi) = (0, t.0);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if begin(mid) <= v { lo = mid + 1 } else { hi = mid }
    }
    if lo == 0 { 0 } else { DATA[t.2 + lo - 1] }
}

fn v4(a: &[u8; 16]) -> Option<[u8; 4]> {
    (a[..10] == [0; 10] && a[10..12] == [0xff, 0xff]).then(|| [a[12], a[13], a[14], a[15]])
}

/// Not on the internet: at home, or a tunnel such as Tailscale.
pub fn private(a: &[u8; 16]) -> bool {
    match v4(a) {
        Some(b) => matches!(b, [10 | 127 | 0, ..] | [172, 16..=31, ..] | [192, 168, ..] | [169, 254, ..] | [100, 64..=127, ..] | [224..=255, ..]),
        None => a[0] & 0xfe == 0xfc || (a[0] == 0xfe && a[1] & 0x80 == 0x80) || a[0] == 0xff || a[..15] == [0; 15],
    }
}

/// 0: not known.
pub fn lookup(a: &[u8; 16]) -> u8 {
    match v4(a) {
        Some(b) => find(&GEO.v4, 4, u32::from_be_bytes(b) as u64),
        None => find(&GEO.v6, 8, u64::from_be_bytes(a[..8].try_into().unwrap())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn name(s: &str) -> &'static str {
        let a = match s.parse().unwrap() {
            std::net::IpAddr::V4(v) => v.to_ipv6_mapped().octets(),
            std::net::IpAddr::V6(v) => v.octets(),
        };
        country(lookup(&a)).map_or("", |c| c.name)
    }
    #[test]
    fn addresses_have_countries() {
        assert_eq!(name("8.8.8.8"), "United States");
        assert_eq!(name("193.0.6.139"), "Netherlands");
        assert_eq!(name("133.11.0.1"), "Japan");
        assert_eq!(name("2a00:1450::1"), "Ireland");
        assert_eq!((name("10.0.0.1"), name("255.255.255.255"), name("::1")), ("", "", ""));
    }
    #[test]
    fn the_map_is_the_right_way_up() {
        let at = |lon: f32, lat: f32| land(((lon + 180.0) / 2.5) as usize, ((80.0 - lat) / 2.5) as usize);
        assert!(at(20.0, 10.0) && at(135.0, -25.0) && at(-100.0, 45.0) && !at(-30.0, 0.0) && !at(-150.0, 20.0));
        assert!((1..=DATA[0]).all(|i| country(i).is_some_and(|c| !c.name.is_empty() && c.at.0.abs() <= 180.0 && c.at.1.abs() <= 90.0)));
    }
    #[test]
    fn what_is_at_home_stays_at_home() {
        let v = |b: [u8; 4]| std::net::Ipv4Addr::from(b).to_ipv6_mapped().octets();
        assert!(private(&v([192, 168, 1, 1])) && private(&v([100, 100, 1, 1])) && private(&v([172, 20, 0, 1])));
        assert!(!private(&v([172, 32, 0, 1])) && !private(&v([8, 8, 8, 8])) && !private(&v([100, 0, 0, 1])));
    }
}
