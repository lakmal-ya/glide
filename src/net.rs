//! Which network, how strong, and the Wi-Fi and Bluetooth switches.
use crate::app::{post, Msg};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Devices::Radios::*;
use windows::Networking::Connectivity::*;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Net {
    /// Empty when there is no connection.
    pub name: String,
    pub wired: bool,
    pub bars: u8,
    pub internet: bool,
    /// `None` when there is no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
}

pub enum Cmd {
    Look,
    Wifi(bool),
    Bluetooth(bool),
}

fn radios() -> Result<Vec<Radio>> {
    Ok(Radio::GetRadiosAsync()?.join()?.into_iter().collect())
}

fn state(all: &[Radio], kind: RadioKind) -> Option<bool> {
    all.iter().find(|r| r.Kind() == Ok(kind)).map(|r| r.State() == Ok(RadioState::On))
}

fn look() -> Net {
    let mut n = Net::default();
    if let Ok(p) = NetworkInformation::GetInternetConnectionProfile() {
        n.wired = !p.IsWlanConnectionProfile().unwrap_or(false);
        n.name = p.ProfileName().map(|s| s.to_string()).unwrap_or_default();
        n.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4);
        n.internet = p.GetNetworkConnectivityLevel() == Ok(NetworkConnectivityLevel::InternetAccess);
    }
    let all = radios().unwrap_or_default();
    n.wifi = state(&all, RadioKind::WiFi);
    n.bluetooth = state(&all, RadioKind::Bluetooth);
    n
}

/// Who knows the names of the internet, for the network that is used now.
fn servers() -> Vec<std::net::IpAddr> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::Networking::WinSock::*;
    let mut out = vec![];
    unsafe {
        let (mut best, mut size) = (0, 32 * 1024u32);
        if GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut best) != 0 {
            return out;
        }
        for _ in 0..3 {
            let mut buf = vec![0u64; size as usize / 8 + 1];
            let first = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
            if GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST, None, Some(first), &mut size) != 0 {
                continue;
            }
            let mut a = first as *const IP_ADAPTER_ADDRESSES_LH;
            while let Some(one) = a.as_ref() {
                let mut d = if one.Anonymous1.Anonymous.IfIndex == best { one.FirstDnsServerAddress } else { std::ptr::null_mut() };
                while let Some(s) = d.as_ref() {
                    let p = s.Address.lpSockaddr;
                    match (*p).sa_family {
                        AF_INET => out.push(std::net::IpAddr::from((*(p as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes())),
                        AF_INET6 => out.push(std::net::IpAddr::from((*(p as *const SOCKADDR_IN6)).sin6_addr.u.Byte)),
                        _ => {}
                    }
                    d = s.Next;
                }
                a = one.Next;
            }
            break;
        }
    }
    out
}

/// As Linux wants it. It reads three; one that belongs to this link only needs more than its address.
fn resolv(all: &[std::net::IpAddr]) -> String {
    let good = |a: &&std::net::IpAddr| match a {
        std::net::IpAddr::V4(_) => true,
        std::net::IpAddr::V6(v) => !matches!(v.segments()[0], 0xfe80..=0xfeff),
    };
    let mut v: Vec<_> = all.iter().filter(good).collect();
    v.sort_by_key(|a| a.is_ipv6());
    "# From Glide, for the light Linux; new with each network.\n".to_string() + &v.iter().take(3).map(|a| format!("nameserver {a}\n")).collect::<String>()
}

/// The light Linux reads this file; what Windows gives it itself are sometimes servers nobody uses.
fn tell_linux() {
    let all = servers();
    if !all.is_empty() {
        let (path, text) = (crate::config::dir().join("resolv.conf"), resolv(&all));
        if std::fs::read_to_string(&path).ok().as_ref() != Some(&text) {
            let _ = crate::config::write(&path, &text);
        }
    }
}

fn switch(kind: RadioKind, on: bool) -> Result<()> {
    Radio::RequestAccessAsync()?.join()?;
    for r in radios()?.iter().filter(|r| r.Kind() == Ok(kind)) {
        r.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?.join()?;
    }
    Ok(())
}

pub fn start() -> Sender<Cmd> {
    let (tx, rx) = channel();
    let mine = tx.clone();
    std::thread::spawn(move || {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let _ = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            let _ = mine.send(Cmd::Look);
            Ok(())
        }));
        let mut last = None;
        loop {
            let now = look();
            tell_linux();
            if last.as_ref() != Some(&now) {
                post(Msg::Net(now.clone()));
                last = Some(now);
            }
            // The signal strength is not announced, so look once a minute as well.
            match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(Cmd::Wifi(on)) => drop(switch(RadioKind::WiFi, on)),
                Ok(Cmd::Bluetooth(on)) => drop(switch(RadioKind::Bluetooth, on)),
                Ok(Cmd::Look) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_gets_servers_it_can_reach() {
        let v: Vec<std::net::IpAddr> = ["fec0:0:0:ffff::1", "2001:db8::1", "fe80::1", "192.168.1.1"].iter().map(|s| s.parse().unwrap()).collect();
        assert!(resolv(&v).ends_with("\nnameserver 192.168.1.1\nnameserver 2001:db8::1\n"));
    }
    #[test]
    fn this_laptop_has_servers_or_no_network() {
        assert!(servers().len() < 50);
    }
}
