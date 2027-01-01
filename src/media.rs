//! What is playing, from the same place the Windows media controls get it.
use crate::app::{post, Msg};
use crate::apps::Image;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;

#[derive(Clone)]
pub struct Media {
    /// Which player, and the id of its program.
    pub nr: u32,
    pub app: String,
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
    /// Players came or went.
    Players,
    Toggle,
    ToggleOne(u32),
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

/// How long something without a length, an artist or a picture must have played to be more than a sound.
const A_SOUND: Duration = Duration::from_secs(10);

/// What was heard of the thing that is in the session now.
#[derive(Default)]
struct Heard {
    title: String,
    since: Option<Instant>,
    long: Duration,
    /// Our own button paused it, so the same button must be able to go on.
    ours: bool,
}

impl Heard {
    /// Web pages leave the short sounds behind that tell of a message. The browser says they
    /// can be played, takes every command, and does nothing. True if this is one of those.
    fn leftover(&mut self, m: &Media, now: Instant) -> bool {
        if m.title != self.title {
            *self = Heard { title: m.title.clone(), ..Default::default() };
        }
        if m.playing {
            self.since.get_or_insert(now);
            self.ours = false;
            return false;
        }
        if let Some(t) = self.since.take() {
            self.long = self.long.max(now - t);
        }
        !self.ours && self.long < A_SOUND && m.length.is_zero() && m.artist.is_empty() && m.cover.is_none()
    }
}

/// Programs name the new song first and bring its picture later; until then they give the old one.
const PICTURE: Duration = Duration::from_secs(10);

/// Title, artist, picture, and until when that may still be the one of the song before.
type Known = Option<(String, String, Option<Image>, Option<Instant>)>;

/// Until when to ask again for the picture of a song: not at all if it is a new one.
fn doubt(before: &Known, title: &str, artist: &str, art: &Option<Image>, now: Instant) -> Option<Instant> {
    let (t, a, old, until) = before.as_ref()?;
    let same = matches!((old, art), (Some(x), Some(y)) if x.px == y.px);
    let until = if t == title && a == artist { *until } else { Some(now + PICTURE) };
    until.filter(|u| same && now < *u)
}

fn look(s: &Session, known: &mut Known) -> Result<Media> {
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
        Some((t, a, Some(i), None)) if *t == title && *a == artist => Some(i.clone()),
        _ => cover(&props),
    };
    let until = doubt(known, &title, &artist, &art, Instant::now());
    *known = Some((title.clone(), artist.clone(), art.clone(), until));
    let d = |t: i64| Duration::from_nanos(t.max(0) as u64 * 100);
    Ok(Media { nr: 0, app: String::new(), title, artist, playing, can, at: d(at), length: d(length), read: Instant::now(), cover: art })
}

/// One player of Windows: a program, or a page in a browser.
struct Slot {
    nr: u32,
    session: Session,
    app: String,
    known: Known,
    heard: Heard,
    /// It did not answer; out of sight until it plays again.
    dead: bool,
}

impl Slot {
    fn new(nr: u32, app: String, session: Session) -> Slot {
        Slot { nr, session, app, known: None, heard: Heard::default(), dead: false }
    }

    fn listen(&self, tx: &Sender<Cmd>) {
        let t = tx.clone();
        let _ = self.session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = t.send(Cmd::Look);
            Ok(())
        }));
        let t = tx.clone();
        let _ = self.session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = t.send(Cmd::Look);
            Ok(())
        }));
        let t = tx.clone();
        let _ = self.session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = t.send(Cmd::Look);
            Ok(())
        }));
    }

    fn toggle(&mut self) {
        let was = plays(&self.session);
        if toggle(&self.session) {
            self.heard.ours = was;
            return;
        }
        let name = self.known.as_ref().map_or("The program", |k| &k.0);
        post(Msg::Mute(name.chars().take(24).collect(), self.app.clone()));
        // One that plays on is still there.
        self.dead = !plays(&self.session);
    }

    fn look(&mut self) -> Option<Media> {
        self.dead &= !plays(&self.session);
        if self.dead {
            return None;
        }
        let m = look(&self.session, &mut self.known).ok()?;
        let m = Media { nr: self.nr, app: self.app.clone(), ..m };
        (!m.title.is_empty() && !self.heard.leftover(&m, Instant::now())).then_some(m)
    }
}

fn app_of(s: &Session) -> String {
    s.SourceAppUserModelId().map(|i| i.to_string()).unwrap_or_default()
}

/// Windows makes a new object for the same player each time it is asked, so they are known by
/// their program, and by their order if it has several. For each new one: which old one it is.
fn again(old: &[String], new: &[String]) -> Vec<Option<usize>> {
    let nth = |i: usize| new[..i].iter().filter(|a| **a == new[i]).count();
    (0..new.len()).map(|i| (0..old.len()).filter(|o| old[*o] == new[i]).nth(nth(i))).collect()
}

/// Which one the big card shows: what Windows takes for the current one, unless only another plays.
fn first(all: &[Media], current: Option<u32>) -> Option<usize> {
    let now = all.iter().position(|m| Some(m.nr) == current);
    now.filter(|i| all[*i].playing).or_else(|| all.iter().position(|m| m.playing)).or(now).or((!all.is_empty()).then_some(0))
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
        let t = mine.clone();
        let _ = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = t.send(Cmd::Players);
            Ok(())
        }));
        let mut slots: Vec<Slot> = vec![];
        let mut count = 0;
        // The one in the big card.
        let mut main = None;
        let _ = mine.send(Cmd::Players);
        loop {
            let waits = slots.iter().any(|s| s.known.as_ref().is_some_and(|k| k.3.is_some()));
            let mut cmd = match if waits { rx.recv_timeout(Duration::from_secs(1)) } else { rx.recv().map_err(Into::into) } {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => Cmd::Look,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // Several things change at once with every track; one look is enough.
            let mut fresh = matches!(cmd, Cmd::Players);
            if let Cmd::Look | Cmd::Players = cmd {
                std::thread::sleep(Duration::from_millis(80));
                while let Ok(c) = rx.try_recv() {
                    match c {
                        Cmd::Look => {}
                        Cmd::Players => fresh = true,
                        _ => {
                            cmd = c;
                            break;
                        }
                    }
                }
            }
            let to = if let Cmd::ToggleOne(nr) = cmd { Some(nr) } else { main };
            if let Some(slot) = slots.iter_mut().find(|s| Some(s.nr) == to) {
                let s = &slot.session;
                let _ = match cmd {
                    Cmd::Look | Cmd::Players => Ok(true),
                    Cmd::Toggle | Cmd::ToggleOne(_) => {
                        slot.toggle();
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
            if let Some(there) = fresh.then(|| manager.GetSessions().ok()).flatten() {
                let there: Vec<Session> = there.into_iter().collect();
                let new: Vec<String> = there.iter().map(app_of).collect();
                let old: Vec<String> = slots.iter().map(|s| s.app.clone()).collect();
                let mut before: Vec<Option<Slot>> = slots.drain(..).map(Some).collect();
                for ((session, app), was) in there.into_iter().zip(new.iter()).zip(again(&old, &new)) {
                    let slot = match was.and_then(|i| before[i].take()) {
                        Some(s) => Slot { session, ..s },
                        None => {
                            count += 1;
                            Slot::new(count, app.clone(), session)
                        }
                    };
                    slot.listen(&mine);
                    slots.push(slot);
                }
                // A line keeps its place while it is there.
                slots.sort_by_key(|s| s.nr);
            }
            let current = manager.GetCurrentSession().ok().map(|c| app_of(&c)).and_then(|a| {
                let of = || slots.iter().filter(|s| s.app == a);
                of().find(|s| plays(&s.session)).or_else(|| of().next()).map(|s| s.nr)
            });
            let all: Vec<Media> = slots.iter_mut().filter_map(Slot::look).collect();
            let at = first(&all, current);
            main = at.map(|i| all[i].nr);
            post(Msg::Media(at, all));
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(playing: bool) -> Media {
        Media { nr: 1, app: String::new(), title: "WhatsApp".into(), artist: String::new(), playing, can: [false, true, false], at: Duration::ZERO, length: Duration::ZERO, read: Instant::now(), cover: None }
    }

    #[test]
    fn the_sound_of_a_message_is_not_offered() {
        let (mut h, t) = (Heard::default(), Instant::now());
        assert!(h.leftover(&media(false), t));
        assert!(!h.leftover(&media(true), t));
        assert!(h.leftover(&media(false), t + Duration::from_secs(1)));
    }

    #[test]
    fn the_big_card_shows_what_plays() {
        let m = |nr, playing| Media { nr, ..media(playing) };
        assert_eq!(first(&[], Some(1)), None);
        assert_eq!(first(&[m(1, false), m(2, false)], Some(2)), Some(1));
        assert_eq!(first(&[m(1, true), m(2, false)], Some(2)), Some(0));
        assert_eq!(first(&[m(1, true), m(2, true)], Some(2)), Some(1));
        // The current one is a leftover and not in the list.
        assert_eq!(first(&[m(3, false)], Some(2)), Some(0));
    }

    #[test]
    fn players_are_known_again() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(again(&v(&[]), &v(&["web"])), [None]);
        assert_eq!(again(&v(&["web", "music"]), &v(&["music", "web"])), [Some(1), Some(0)]);
        assert_eq!(again(&v(&["web", "web"]), &v(&["web", "new", "web", "web"])), [Some(0), None, Some(1), None]);
    }

    #[test]
    fn the_picture_of_the_song_before_is_doubted() {
        let art = |v: u8| Some(Image { w: 1, h: 1, px: std::sync::Arc::new(vec![v; 4]), shape: crate::apps::Shape::Full });
        let now = Instant::now();
        let one: Known = Some(("One".into(), "A".into(), art(1), None));
        let until = doubt(&one, "Two", "A", &art(1), now);
        assert!(until.is_some());
        assert_eq!(doubt(&one, "Two", "A", &art(2), now), None);
        let two: Known = Some(("Two".into(), "A".into(), art(1), until));
        assert_eq!(doubt(&two, "Two", "A", &art(1), now), until);
        assert_eq!(doubt(&two, "Two", "A", &art(2), now), None);
        // Songs of one album do have the same picture.
        assert_eq!(doubt(&two, "Two", "A", &art(1), now + PICTURE), None);
    }

    #[test]
    fn what_can_go_on_stays() {
        let t = Instant::now();
        // With a length or an artist it is music, also when nobody heard it yet.
        assert!(!Heard::default().leftover(&Media { length: Duration::from_secs(60), ..media(false) }, t));
        assert!(!Heard::default().leftover(&Media { artist: "Somebody".into(), ..media(false) }, t));
        // Radio on a page: no length, but it played for a while.
        let mut h = Heard::default();
        h.leftover(&media(true), t);
        assert!(!h.leftover(&media(false), t + Duration::from_secs(30)));
        // Paused with our button after a moment.
        let mut h = Heard::default();
        h.leftover(&media(true), t);
        h.ours = true;
        assert!(!h.leftover(&media(false), t + Duration::from_secs(1)));
        // Something else took its place.
        assert!(h.leftover(&Media { title: "Another".into(), ..media(false) }, t));
    }
}
