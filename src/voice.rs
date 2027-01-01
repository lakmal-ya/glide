//! Reading aloud who a message is from and what is on the list, with the voice Windows already has. Nothing is loaded until something is said.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

/// `None`: be quiet.
static WORK: LazyLock<Mutex<Sender<Option<String>>>> = LazyLock::new(|| {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().name("voice".into()).spawn(move || run(rx));
    Mutex::new(tx)
});

fn run(rx: Receiver<Option<String>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut on: Option<ISpVoice> = None;
    loop {
        // The voice goes when it had nothing to say for a while.
        let next = if on.is_some() { rx.recv_timeout(Duration::from_secs(60)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match next {
            Ok(text) => unsafe {
                if on.is_none() && text.is_some() {
                    on = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok();
                }
                if let Some(v) = &on {
                    // What it says now is cut off. The text is text, not markup.
                    let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
                    let _ = v.Speak(&HSTRING::from(text.unwrap_or_default()), flags, None);
                }
            },
            Err(RecvTimeoutError::Timeout) => {
                // A long answer may still be read.
                if on.as_ref().is_some_and(|v| !speaking(v)) {
                    on = None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn speaking(v: &ISpVoice) -> bool {
    let mut st = SPVOICESTATUS::default();
    unsafe { v.GetStatus(&mut st, std::ptr::null_mut()) }.is_ok() && st.dwRunningState & SPRS_IS_SPEAKING.0 as u32 != 0
}

fn send(t: Option<String>) {
    let _ = WORK.lock().map(|w| w.send(t));
}

pub fn say(text: &str) {
    let t = plain(text);
    if !t.is_empty() {
        send(Some(t));
    }
}

/// The switch: a word that shows it works, or silence at once.
pub fn turned(on: bool) {
    match first(on) {
        Some(t) => say(t),
        None => hush(),
    }
}
fn first(on: bool) -> Option<&'static str> {
    on.then_some("Notifications are read aloud.")
}

/// A new message: who it is from, never what it says. Only programs for messages put a person into
/// the first line; with others it may be anything, so only the program is named.
pub fn notice(app: &str, title: &str, more: bool) -> String {
    const MESSAGES: [&str; 14] = ["whatsapp", "telegram", "outlook", "mail", "messenger", "teams", "slack", "signal", "discord", "phone link", "viber", "skype", "instagram", "thunderbird"];
    let low = app.to_lowercase();
    let name = title.trim();
    let person = more && MESSAGES.iter().any(|m| low.contains(m)) && name.to_lowercase() != low && name.chars().count() <= 30 && (1..=4).contains(&name.split_whitespace().count()) && name.chars().all(|c| c.is_alphabetic() || " .'-".contains(c));
    match (person, app.trim()) {
        (true, app) => format!("You have a message from {name}, in {app}."),
        (_, "") => "You have a notification.".into(),
        (_, app) => format!("You have a notification from {app}."),
    }
}

pub fn hush() {
    send(None);
}

/// Nobody wants to hear an address or a star.
fn plain(text: &str) -> String {
    let words = text.split_whitespace().map(|w| if w.contains("://") { "link" } else { w });
    words.collect::<Vec<_>>().join(" ").replace(['*', '`', '#', '_'], "").chars().take(1500).collect()
}

#[cfg(test)]
mod tests {
    /// Without a sound.
    #[test]
    #[ignore = "needs a voice in Windows"]
    fn windows_has_a_voice() {
        use super::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let v: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL).unwrap();
            v.SetVolume(0).unwrap();
            v.Speak(&HSTRING::from("Call mum at half past five"), (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            assert!(speaking(&v));
            v.Speak(&HSTRING::new(), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            assert!(!speaking(&v), "it goes on");
        }
    }
    /// Says a sentence the way Glide does, and looks whether the speaker gets it.
    #[test]
    #[ignore = "speaks aloud"]
    fn it_reaches_the_speaker() {
        use super::*;
        use windows::Win32::Media::Audio::{Endpoints::IAudioMeterInformation, *};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let meter: IAudioMeterInformation = all.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap().Activate(CLSCTX_ALL, None).unwrap();
            println!("do not disturb: {}", crate::notify::quiet());
            // Another copy of Glide may be the one that speaks.
            let other = std::env::var_os("LISTEN_ONLY").is_some();
            if !other {
                say("Reminder: drink some water");
            }
            let mut most = 0f32;
            for _ in 0..if other { 300 } else { 80 } {
                std::thread::sleep(Duration::from_millis(40));
                most = most.max(meter.GetPeakValue().unwrap());
            }
            println!("loudest: {most}");
            assert!(most > 0.05);
        }
    }
    /// 2026-12: turned on after the answer had come, it stayed silent, and nobody knew whether it worked.
    #[test]
    fn turning_it_on_is_heard() {
        assert!(super::first(true).is_some());
        assert_eq!(super::first(false), None);
    }
    #[test]
    fn who_it_is_from_and_nothing_else() {
        let n = super::notice;
        assert_eq!(n("WhatsApp", "Mia Perera", true), "You have a message from Mia Perera, in WhatsApp.");
        for (app, title, more) in [("WhatsApp", "I am in hospital", false), ("WhatsApp", "+94 77 000 0000", true), ("Outlook", "Your results for the blood test are here", true), ("Outlook", "Outlook", true), ("Firefox", "Mia", true), ("Clinic", "Appointment moved", true)] {
            assert_eq!(n(app, title, more), format!("You have a notification from {app}."));
        }
        assert_eq!(n("", "Mia", true), "You have a notification.");
    }
    #[test]
    fn only_what_can_be_said() {
        assert_eq!(super::plain("**Call** mum\n at  `17:30`, see https://a.b/c"), "Call mum at 17:30, see link");
        assert_eq!(super::plain(" \n"), "");
    }
}
