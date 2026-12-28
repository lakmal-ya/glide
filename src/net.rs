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
