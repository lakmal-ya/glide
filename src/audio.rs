//! Volume of the default output. Windows calls us when it changes; nothing is polled.
use crate::app::{post, Msg};
use std::sync::mpsc::{channel, Sender};
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub enum Cmd {
    Set(f32),
    Nudge(f32),
    Mute,
    Rebind,
}

#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume;
impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, d: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if let Some(d) = unsafe { d.as_ref() } {
            post(Msg::Volume(d.fMasterVolume, d.bMuted.as_bool()));
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct OnDevice(Sender<Cmd>);
impl IMMNotificationClient_Impl for OnDevice_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            let _ = self.0.send(Cmd::Rebind);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub fn start() -> Sender<Cmd> {
    let (tx, rx) = channel();
    let mine = tx.clone();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return };
        let watch: IMMNotificationClient = OnDevice(mine).into();
        let _ = devices.RegisterEndpointNotificationCallback(&watch);
        let on_volume: IAudioEndpointVolumeCallback = OnVolume.into();
        let bind = || -> Result<IAudioEndpointVolume> {
            let v: IAudioEndpointVolume = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)?;
            v.RegisterControlChangeNotify(&on_volume)?;
            post(Msg::VolumeQuiet(v.GetMasterVolumeLevelScalar()?, v.GetMute()?.as_bool()));
            Ok(v)
        };
        let mut vol = bind().ok();
        while let Ok(cmd) = rx.recv() {
            if let Cmd::Rebind = cmd {
                if let Some(v) = vol.take() {
                    let _ = v.UnregisterControlChangeNotify(&on_volume);
                }
                vol = bind().ok();
                continue;
            }
            let Some(v) = &vol else { continue };
            let now = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            let _ = match cmd {
                Cmd::Set(x) => v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null()),
                Cmd::Nudge(d) => {
                    if d > 0.0 {
                        let _ = v.SetMute(false, std::ptr::null());
                    }
                    v.SetMasterVolumeLevelScalar(((now + d) * 50.0).round().clamp(0.0, 50.0) / 50.0, std::ptr::null())
                }
                _ => v.SetMute(!v.GetMute().unwrap_or_default().as_bool(), std::ptr::null()),
            };
        }
    });
    tx
}
