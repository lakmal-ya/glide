//! What goes through the network now, and the open connections. More about them in `watch.rs`.
use std::collections::VecDeque;
use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::*;

/// Points in the graph; at two seconds each, five minutes.
pub const POINTS: usize = 150;

#[derive(Default)]
pub struct Traffic {
    /// Bytes a second, down and up; the newest last.
    pub points: VecDeque<(f32, f32)>,
    /// Since Glide started.
    pub total: (u64, u64),
    last: Option<(Instant, u32, u64, u64)>,
}

/// The counters of the way to the internet. Nothing is sent for it.
fn counters() -> Option<(u32, u64, u64)> {
    unsafe {
        let mut i = 0;
        if GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut i) != 0 {
            return None;
        }
        let mut row = MIB_IF_ROW2 { InterfaceIndex: i, ..Default::default() };
        GetIfEntry2(&mut row).is_ok().then_some((i, row.InOctets, row.OutOctets))
    }
}

impl Traffic {
    pub fn sample(&mut self) {
        let now = Instant::now();
        let new = counters();
        let point = match (new, self.last) {
            (Some((i, down, up)), Some((t, was, d, u))) if i == was && down >= d && up >= u => {
                self.total = (self.total.0 + down - d, self.total.1 + up - u);
                let s = (now - t).as_secs_f32().max(0.1);
                ((down - d) as f32 / s, (up - u) as f32 / s)
            }
            _ => (0.0, 0.0),
        };
        self.last = new.map(|(i, d, u)| (now, i, d, u));
        self.points.push_back(point);
        if self.points.len() > POINTS {
            self.points.pop_front();
        }
    }
}

/// The table of one kind, as Windows writes it: a number, then so many rows.
fn table(family: u32) -> Vec<u32> {
    let mut buf = vec![0u32; 8 * 1024];
    for _ in 0..3 {
        let mut size = (buf.len() * 4) as u32;
        let r = unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr() as _), &mut size, false, family, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
        if r == 0 {
            return buf;
        }
        buf = vec![0; size as usize / 4 + 1024];
    }
    vec![0]
}

pub fn rows<T: Copy>(buf: &[u32]) -> Vec<T> {
    let n = (buf[0] as usize).min((buf.len() - 1) * 4 / size_of::<T>());
    (0..n).map(|i| unsafe { std::ptr::read_unaligned((buf.as_ptr().add(1) as *const T).add(i)) }).collect()
}

/// An open one to another computer.
pub struct Connection {
    pub pid: u32,
    /// Its address; IPv4 as part of IPv6.
    pub place: [u8; 16],
    /// Ours.
    pub port: u16,
}

pub fn connections() -> Vec<Connection> {
    const OPEN: u32 = 5;
    let port = |p: u32| u16::from_be(p as u16);
    let mut out = vec![];
    for r in rows::<MIB_TCPROW_OWNER_PID>(&table(2)) {
        let a = r.dwRemoteAddr.to_ne_bytes();
        if r.dwState == OPEN && a[0] != 127 {
            out.push(Connection { pid: r.dwOwningPid, place: std::net::Ipv4Addr::from(a).to_ipv6_mapped().octets(), port: port(r.dwLocalPort) });
        }
    }
    for r in rows::<MIB_TCP6ROW_OWNER_PID>(&table(23)) {
        let a = r.ucRemoteAddr;
        let own = a[..15].iter().all(|b| *b == 0) || (a[10..13] == [0xff, 0xff, 127]);
        if r.dwState == OPEN && !own {
            out.push(Connection { pid: r.dwOwningPid, place: a, port: port(r.dwLocalPort) });
        }
    }
    out
}

pub fn speed(v: f32) -> String {
    match v {
        v if v < 1e3 => "0 KB/s".into(),
        v if v < 1e6 => format!("{:.0} KB/s", v / 1e3),
        v => format!("{:.1} MB/s", v / 1e6),
    }
}

pub fn size(v: u64) -> String {
    match v as f64 {
        v if v < 1e6 => format!("{:.0} KB", v / 1e3),
        v if v < 1e9 => format!("{:.0} MB", v / 1e6),
        v => format!("{:.1} GB", v / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_keeps_its_length() {
        let mut t = Traffic::default();
        (0..POINTS + 9).for_each(|_| t.sample());
        assert_eq!(t.points.len(), POINTS);
        assert!(t.points.iter().all(|p| p.0 >= 0.0 && p.0.is_finite()));
    }
    #[test]
    fn connections_go_somewhere_else() {
        assert!(connections().iter().all(|c| c.pid > 0 && c.port > 0 && c.place != [0; 16]));
    }
    #[test]
    fn sizes_one_can_read() {
        assert_eq!((speed(900.0), speed(2_500_000.0), size(1_500_000_000)), ("0 KB/s".into(), "2.5 MB/s".into(), "1.5 GB".into()));
    }
}
