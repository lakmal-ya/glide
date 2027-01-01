//! Speaking instead of typing: the microphone, and whisper.cpp to write down what was said.
//!
//! The microphone is open only between a click on its button and the end of the sentence. What was
//! said is handed to the program through memory; no sound is written to the disk. The program
//! cannot use a network: it is not linked to any part of Windows for that. It and its model are
//! fetched once, when the user turns this on.
use crate::app::{post, Msg};
use crate::brain::{fetch, tool, whole, Part, HIDDEN};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::*;

const ENGINE: Part = Part {
    file: "engine.zip",
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    size: 9_168_428,
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
};
const MODEL: Part = Part {
    file: "model.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.en-q5_1.bin",
    size: 190_098_681,
    sha256: "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30",
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Now {
    #[default]
    Idle,
    /// Percent of the download.
    Getting(u8),
    /// How loud it is, 0 to 1.
    Listening(f32),
    Writing,
}

/// The turn that counts. One with another number is given up, and its microphone closed.
static TURN: AtomicU32 = AtomicU32::new(0);
static ENOUGH: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);
static BUSY: Mutex<()> = Mutex::new(());

pub fn wanted(id: u32) -> bool {
    TURN.load(Relaxed) == id
}
/// Close the microphone and forget what was said.
pub fn stop() {
    TURN.fetch_add(1, Relaxed);
}
/// That was all: write it down now.
pub fn enough() {
    ENOUGH.store(true, Relaxed);
}

fn folder() -> PathBuf {
    crate::config::dir().join("hear")
}
fn program() -> PathBuf {
    folder().join("Release").join("whisper-cli.exe")
}
pub fn ready() -> bool {
    program().is_file() && whole(&folder(), &MODEL)
}
pub fn forget() {
    let _ = std::fs::remove_dir_all(folder());
}

fn prepare(id: u32) -> Result<(), &'static str> {
    let dir = folder();
    std::fs::create_dir_all(&dir).map_err(|_| "The folder could not be made")?;
    let on = || WANTED.load(Relaxed);
    let tell = |done: u64| post(Msg::Ear(id, Now::Getting((done * 100 / (ENGINE.size + MODEL.size)).min(99) as u8)));
    if !program().is_file() {
        fetch(&dir, &ENGINE, &on, &tell)?;
        // Only what is needed.
        let ok = tool("tar.exe").arg("-xf").arg(dir.join(ENGINE.file)).arg("-C").arg(&dir).args(["Release/whisper-cli.exe", "Release/whisper.dll", "Release/ggml.dll", "Release/ggml-base.dll", "Release/ggml-cpu-*.dll"]).status().is_ok_and(|s| s.success());
        if !ok || !program().is_file() {
            return Err("The program could not be unpacked");
        }
        let _ = std::fs::remove_file(dir.join(ENGINE.file));
    }
    fetch(&dir, &MODEL, &on, &|now| tell(ENGINE.size + now))
}

/// The switch in the settings. On fetches what is missing, off takes it away again.
pub fn turn(on: bool) {
    WANTED.store(on, Relaxed);
    let id = TURN.fetch_add(1, Relaxed) + 1;
    let _ = std::thread::Builder::new().name("hear-setup".into()).spawn(move || {
        let _one = BUSY.lock();
        if WANTED.load(Relaxed) != on {
            return;
        }
        if !on {
            return forget();
        }
        if !ready() {
            let r = prepare(id);
            if WANTED.load(Relaxed) {
                // The microphone does not open by itself after a download.
                post(Msg::Heard(id, Err(match r {
                    Ok(()) => "Ready. Click the microphone and speak.".into(),
                    Err(why) => format!("{why}."),
                })));
            }
        }
    });
}

// ───── is somebody speaking? ─────

const RATE: usize = 16_000;
/// A twentieth of a second.
const PART: usize = RATE / 20;

#[derive(Debug, PartialEq)]
enum End {
    /// Somebody spoke and is silent now.
    Said,
    Silence,
}

/// The program makes up words when nobody speaks ("you"), so it is asked only after a voice.
struct Ear {
    floor: f32,
    /// Counted in parts.
    loud: u32,
    quiet: u32,
    all: u32,
}
impl Ear {
    fn new() -> Ear {
        Ear { floor: 60.0, loud: 0, quiet: 0, all: 0 }
    }
    fn spoke(&self) -> bool {
        self.loud >= 5
    }
    fn hear(&mut self, part: &[i16]) -> (f32, Option<End>) {
        let loud = (part.iter().map(|&s| (s as f32).powi(2)).sum::<f32>() / part.len().max(1) as f32).sqrt();
        // The noise of the room: down at once, up slowly.
        self.floor = if loud < self.floor { loud } else { self.floor * 1.006 + 0.2 };
        self.all += 1;
        if loud > (self.floor * 3.0).max(150.0) {
            self.loud += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        let end = match () {
            _ if self.spoke() && (self.quiet >= 32 || self.all >= 20 * 60) => Some(End::Said),
            _ if !self.spoke() && self.all >= 20 * 8 => Some(End::Silence),
            _ => None,
        };
        ((loud / 3000.0).sqrt().min(1.0), end)
    }
}

const NOTHING: &str = "I heard nothing. Click the microphone and try again.";
const CLOSED: &str = "Windows does not give the microphone. Look at Settings, Privacy, Microphone.";

/// `None`: given up. The words so far, or why there are none.
fn record(id: u32) -> Option<Result<Vec<i16>, &'static str>> {
    let (mut ear, mut all, mut told) = (Ear::new(), vec![], Instant::now());
    let mut take = |part: &[i16]| -> Option<Result<(), &'static str>> {
        all.extend_from_slice(part);
        let (level, end) = ear.hear(part);
        if told.elapsed() > Duration::from_millis(90) {
            told = Instant::now();
            post(Msg::Ear(id, Now::Listening(level)));
        }
        match end {
            Some(End::Silence) => Some(Err(NOTHING)),
            Some(End::Said) => Some(Ok(())),
            None if ENOUGH.load(Relaxed) => Some(if ear.spoke() { Ok(()) } else { Err(NOTHING) }),
            None => None,
        }
    };
    // A test speaks from a file: 16000 Hz, one channel, a head of 44 bytes or a little more.
    if let Some(f) = std::env::var_os("GLIDE_HEAR").filter(|_| crate::rules::testing()) {
        let b = std::fs::read(f).ok()?;
        let mut s: Vec<i16> = b[46.min(b.len())..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        s.extend(vec![0; RATE * 9]);
        for p in s.chunks(PART) {
            std::thread::sleep(Duration::from_millis(50));
            if !wanted(id) {
                return None;
            }
            if let Some(r) = take(p) {
                return Some(r.map(|_| all));
            }
        }
        return None;
    }
    unsafe {
        let form = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let mut mic = HWAVEIN::default();
        if waveInOpen(Some(&mut mic), WAVE_MAPPER, &form, None, None, CALLBACK_NULL) != 0 {
            return Some(Err(CLOSED));
        }
        const SIZE: u32 = size_of::<WAVEHDR>() as u32;
        // Neither may move while Windows writes into it.
        let mut room = vec![0i16; PART * 12];
        let mut heads: Vec<WAVEHDR> = room.chunks_mut(PART).map(|p| WAVEHDR { lpData: windows::core::PSTR(p.as_mut_ptr() as _), dwBufferLength: PART as u32 * 2, ..Default::default() }).collect();
        for h in &mut heads {
            waveInPrepareHeader(mic, h, SIZE);
            waveInAddBuffer(mic, h, SIZE);
        }
        let mut out = (waveInStart(mic) != 0).then_some(Err(CLOSED));
        let (mut next, mut last) = (0, Instant::now());
        while out.is_none() && wanted(id) {
            let h = &mut heads[next];
            if std::ptr::read_volatile(std::ptr::addr_of!(h.dwFlags)) & WHDR_DONE == 0 {
                // It was pulled out.
                if last.elapsed() > Duration::from_secs(3) {
                    out = Some(Err(CLOSED));
                }
                std::thread::sleep(Duration::from_millis(15));
                continue;
            }
            last = Instant::now();
            out = take(std::slice::from_raw_parts(h.lpData.0 as *const i16, h.dwBytesRecorded as usize / 2));
            waveInAddBuffer(mic, h, SIZE);
            next = (next + 1) % heads.len();
        }
        waveInReset(mic);
        for h in &mut heads {
            waveInUnprepareHeader(mic, h, SIZE);
        }
        waveInClose(mic);
        out.map(|r| r.map(|_| all))
    }
}

fn wav(sound: &[i16]) -> Vec<u8> {
    let n = sound.len() as u32 * 2;
    let mut b = Vec::with_capacity(44 + n as usize);
    b.extend(b"RIFF");
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u16, 1].map(u16::to_le_bytes).concat());
    b.extend([RATE as u32, RATE as u32 * 2].map(u32::to_le_bytes).concat());
    b.extend([2u16, 16].map(u16::to_le_bytes).concat());
    b.extend(b"data");
    b.extend(n.to_le_bytes());
    sound.iter().for_each(|s| b.extend(s.to_le_bytes()));
    b
}

/// What it says about noises, "[BLANK_AUDIO]" or "(music)", is not what was said.
fn clean(text: &str) -> String {
    let (mut out, mut deep) = (String::new(), 0u32);
    for c in text.chars() {
        match c {
            '[' | '(' => deep += 1,
            ']' | ')' => deep = deep.saturating_sub(1),
            _ if deep == 0 => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn write_down(id: u32, sound: &[i16]) -> Option<Result<String, &'static str>> {
    const NO: &str = "The speech program did not work.";
    let mut c = Command::new(program());
    c.arg("-m").arg(folder().join(MODEL.file)).args(["-f", "-", "-otxt", "-nt", "-np", "-ng", "-sns", "-t", "6", "-bs", "1", "-bo", "1"]);
    // It always looks at 30 seconds; half of that is enough for a sentence, and quicker.
    if sound.len() < RATE * 14 {
        c.args(["-ac", "768"]);
    }
    let Ok(mut c) = c.current_dir(folder()).creation_flags(HIDDEN).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return Some(Err(NO)) };
    let sent = c.stdin.take().is_some_and(|mut to| to.write_all(&wav(sound)).is_ok());
    let since = Instant::now();
    let ok = loop {
        match c.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if wanted(id) && since.elapsed() < Duration::from_secs(60) => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                break false;
            }
        }
    };
    if !wanted(id) {
        return None;
    }
    let mut text = String::new();
    let read = c.stdout.take().is_some_and(|mut o| o.read_to_string(&mut text).is_ok());
    let text = clean(&text);
    Some(match text.is_empty() {
        _ if !ok || !sent || !read => Err(NO),
        true => Err(NOTHING),
        false => Ok(text),
    })
}

/// Listen until the sentence ends. It answers with `Msg::Ear` and `Msg::Heard`.
pub fn listen() {
    ENOUGH.store(false, Relaxed);
    let id = TURN.fetch_add(1, Relaxed) + 1;
    post(Msg::Ear(id, Now::Listening(0.0)));
    let _ = std::thread::Builder::new().name("hear".into()).spawn(move || {
        let r = match record(id) {
            None => return,
            Some(Err(why)) => Err(why),
            Some(Ok(sound)) => {
                post(Msg::Ear(id, Now::Writing));
                match write_down(id, &sound) {
                    None => return,
                    Some(r) => r,
                }
            }
        };
        post(Msg::Heard(id, r.map_err(String::from)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(parts: usize, loud: f32) -> Vec<Vec<i16>> {
        (0..parts).map(|p| (0..PART).map(|i| ((i + p * PART) as f32 * 0.35).sin() * loud * 1.41).map(|s| s as i16).collect()).collect()
    }
    fn run(parts: &[Vec<i16>]) -> Option<(usize, End)> {
        let mut e = Ear::new();
        parts.iter().enumerate().find_map(|(i, p)| Some((i, e.hear(p).1?)))
    }
    #[test]
    fn it_ends_after_the_sentence() {
        let all = [tone(20, 30.0), tone(30, 1500.0), tone(12, 30.0), tone(30, 1200.0), tone(60, 30.0)].concat();
        let (at, end) = run(&all).unwrap();
        assert_eq!(end, End::Said);
        assert!((120..130).contains(&at), "a short pause is no end, a long one is: {at}");
    }
    /// The program answers "you" to silence, so it must never be asked.
    #[test]
    fn nobody_spoke() {
        for noise in [0.0, 40.0, 140.0] {
            assert_eq!(run(&tone(200, noise)).unwrap().1, End::Silence, "{noise}");
        }
        // A door.
        assert_eq!(run(&[tone(20, 30.0), tone(3, 6000.0), tone(200, 30.0)].concat()).unwrap().1, End::Silence);
    }
    #[test]
    fn a_quiet_voice_counts() {
        assert_eq!(run(&[tone(10, 15.0), tone(20, 260.0), tone(60, 15.0)].concat()).unwrap().1, End::Said);
    }
    #[test]
    fn only_words() {
        assert_eq!(clean(" Remind me at half past five\r\n to call mum.\r\n"), "Remind me at half past five to call mum.");
        assert_eq!(clean("[BLANK_AUDIO]\r\n (music)"), "");
    }
    #[test]
    fn a_sound_file_in_memory() {
        let b = wav(&[1, -1]);
        assert_eq!((b.len(), &b[..4], &b[8..16], &b[40..]), (48, &b"RIFF"[..], &b"WAVEfmt "[..], &[4, 0, 0, 0, 1, 0, 255, 255][..]));
    }
    #[test]
    fn everything_fetched_is_known_exactly() {
        for p in [&ENGINE, &MODEL] {
            assert!(p.url.starts_with("https://") && p.sha256.len() == 64 && p.size > 0 && !p.url.contains("/main/") && !p.url.contains("latest"));
        }
    }
}
