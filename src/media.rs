//! What is playing, from the same place the Windows media controls get it.
use crate::app::{post, Msg};
use crate::apps::Image;
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

#[derive(Clone)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Which buttons the program answers to: previous, play or pause, next.
    pub can: [bool; 3],
    pub at: Duration,
    pub length: Duration,
    pub read: Instant,
    pub cover: Option<Image>,
}

impl Media {
    pub fn position(&self) -> Duration {
        let p = if self.playing { self.at + self.read.elapsed() } else { self.at };
        p.min(self.length)
    }
}

pub enum Cmd {
    Look,
    Toggle,
    Next,
    Previous,
    Seek(f32),
}

type Session = GlobalSystemMediaTransportControlsSession;

fn cover(props: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<Image> {
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?.min(8 << 20) as u32;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let n = reader.LoadAsync(size).ok()?.join().ok()?;
    let mut bytes = vec![0; n as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    crate::apps::decode(&bytes, 192)
}

fn plays(s: &Session) -> bool {
    s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
}

/// Whether it did. A web page may leave its film behind, which still offers to play but does nothing.
fn toggle(s: &Session) -> bool {
    let was = plays(s);
    for again in [false, true] {
        let _ = match (again, was) {
            (false, _) => s.TryTogglePlayPauseAsync(),
            (_, true) => s.TryPauseAsync(),
            (_, false) => s.TryPlayAsync(),
        }
        .and_then(|a| a.join());
        for _ in 0..12 {
            if plays(s) != was {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    false
}

fn look(s: &Session, known: &mut Option<(String, String, Option<Image>)>) -> Result<Media> {
    let props = s.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (props.Title()?.to_string(), props.Artist()?.to_string());
    let playing = plays(s);
    let c = s.GetPlaybackInfo()?.Controls()?;
    let can = [c.IsPreviousEnabled()?, c.IsPlayPauseToggleEnabled()? || if playing { c.IsPauseEnabled()? } else { c.IsPlayEnabled()? }, c.IsNextEnabled()?];
    let line = s.GetTimelineProperties()?;
    let length = line.EndTime()?.Duration - line.StartTime()?.Duration;
    let mut at = line.Position()?.Duration - line.StartTime()?.Duration;
    // Programs report the position rarely; how long ago is part of the report.
    let told = line.LastUpdatedTime()?.UniversalTime;
    let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let now = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
    if playing && told > 0 && (0..864_000_000_000).contains(&(now - told)) {
        at += now - told;
    }
    // The picture often comes a little after the title, so an empty one is asked for again.
    let art = match known {
        Some((t, a, Some(i))) if *t == title && *a == artist => Some(i.clone()),
        _ => cover(&props),
    };
    *known = Some((title.clone(), artist.clone(), art.clone()));
    let d = |t: i64| Duration::from_nanos(t.max(0) as u64 * 100);
    Ok(Media { title, artist, playing, can, at: d(at), length: d(length), read: Instant::now(), cover: art })
}

pub fn start() -> Sender<Cmd> {
    let (tx, rx) = channel();
    let mine = tx.clone();
    std::thread::spawn(move || {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let Ok(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|r| r.join()) else { return };
        let t = mine.clone();
        let _ = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = t.send(Cmd::Look);
            Ok(())
        }));
        let mut session: Option<Session> = None;
        let mut known = None;
        // It did not answer; out of sight until it plays again.
        let mut dead: Option<Session> = None;
        let _ = mine.send(Cmd::Look);
        while let Ok(mut cmd) = rx.recv() {
            // Several things change at once with every track; one look is enough.
            if let Cmd::Look = cmd {
                std::thread::sleep(Duration::from_millis(80));
                while let Ok(c) = rx.try_recv() {
                    if !matches!(c, Cmd::Look) {
                        cmd = c;
                        break;
                    }
                }
            }
            if let Some(s) = &session {
                let _ = match cmd {
                    Cmd::Look => Ok(true),
                    Cmd::Toggle => {
                        if !toggle(s) {
                            let name = known.as_ref().map_or("The program", |k: &(String, String, Option<Image>)| &k.0);
                            post(Msg::Mute(format!("{} does not answer", name.chars().take(24).collect::<String>())));
                            // One that plays on is still there.
                            dead = (!plays(s)).then(|| s.clone());
                        }
                        Ok(true)
                    }
                    Cmd::Next => s.TrySkipNextAsync().and_then(|a| a.join()),
                    Cmd::Previous => s.TrySkipPreviousAsync().and_then(|a| a.join()),
                    Cmd::Seek(f) => s.GetTimelineProperties().and_then(|l| {
                        let (a, b) = (l.StartTime()?.Duration, l.EndTime()?.Duration);
                        s.TryChangePlaybackPositionAsync(a + ((b - a) as f64 * f as f64) as i64)?.join()
                    }),
                };
            }
            let current = manager.GetCurrentSession().ok();
            if current != session {
                if let Some(s) = &current {
                    let t = mine.clone();
                    let _ = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = t.send(Cmd::Look);
                        Ok(())
                    }));
                    let t = mine.clone();
                    let _ = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = t.send(Cmd::Look);
                        Ok(())
                    }));
                    let t = mine.clone();
                    let _ = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = t.send(Cmd::Look);
                        Ok(())
                    }));
                }
                session = current;
            }
            if dead.is_some() && (dead != session || session.as_ref().is_some_and(plays)) {
                dead = None;
            }
            let media = session.as_ref().filter(|_| dead.is_none()).and_then(|s| look(s, &mut known).ok()).filter(|m| !m.title.is_empty());
            post(Msg::Media(media));
        }
    });
    tx
}
