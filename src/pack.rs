//! A project folder for Docker, fast.
//!
//! Linux reads files of the Windows disk one slow question at a time. Here Windows reads its own
//! disk and writes what has changed as one tar stream, which Linux unpacks on its own disk. What
//! was sent before comes in as a list, and the new list goes out last: if anything breaks off,
//! the old list stays and the rest is sent again. `linux/gdocker` is the other end.
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Result, Write};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Size and time of each file, by its path with "/"; folders end in "/".
type List = BTreeMap<String, (u64, u64)>;

/// Whole folders and files that Docker will not look at anyway. Only plain lines; everything
/// else Docker sorts out by itself.
struct Ignored {
    /// From the top.
    paths: Vec<String>,
    /// Anywhere.
    names: Vec<String>,
}

impl Ignored {
    fn read(text: &str) -> Ignored {
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
        let back: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix('!')).map(|l| l.trim_matches('/')).collect();
        let (mut paths, mut names) = (vec![], vec![]);
        for l in lines.iter().filter(|l| !l.starts_with('!')) {
            let (any, l) = l.strip_prefix("**/").map_or((false, *l), |r| (true, r));
            let l = l.trim_start_matches("./").trim_matches('/');
            // Some of it is wanted after all, or the line is not a plain one.
            if l.is_empty() || l == "." || l.contains(['*', '?', '[', '\\']) || back.iter().any(|b| b.contains('*') || b.starts_with(l) || (any && b.contains(l))) {
                continue;
            }
            // Docker needs these two itself.
            if l.eq_ignore_ascii_case(".dockerignore") || l.to_lowercase().contains("dockerfile") {
                continue;
            }
            if any { names.push(l.into()) } else { paths.push(l.into()) }
        }
        Ignored { paths, names }
    }
    fn has(&self, path: &str) -> bool {
        self.paths.iter().any(|p| p == path) || self.names.iter().any(|n| path == n || path.ends_with(&format!("/{n}")))
    }
}

fn walk(dir: &Path, at: &str, skip: &Ignored, out: &mut List) -> Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        // A name Linux could not have either.
        let Ok(name) = e.file_name().into_string() else { continue };
        let path = format!("{at}{name}");
        if skip.has(&path) {
            continue;
        }
        let m = e.metadata()?;
        if m.file_type().is_symlink() {
            // Where it leads, if that is a file; a folder could go in circles.
            if let Ok(m) = std::fs::metadata(e.path()).and_then(|m| if m.is_file() { Ok(m) } else { Err(std::io::ErrorKind::Other.into()) }) {
                out.insert(path, stamp(&m));
            }
        } else if m.is_dir() {
            let path = path + "/";
            walk(&e.path(), &path, skip, out)?;
            out.insert(path, (0, 0));
        } else {
            out.insert(path, stamp(&m));
        }
    }
    Ok(())
}

fn stamp(m: &std::fs::Metadata) -> (u64, u64) {
    (m.len(), m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64))
}

fn parse(text: &str) -> HashMap<&str, (u64, u64)> {
    text.lines().filter_map(|l| {
        let mut p = l.splitn(3, ' ');
        let (size, time) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
        Some((p.next()?, (size, time)))
    }).collect()
}

/// One header of a tar file.
fn header(name: &[u8], size: u64, time: u64, kind: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    let n = name.len().min(100);
    h[..n].copy_from_slice(&name[..n]);
    let mut put = |at: usize, s: String| h[at..at + s.len()].copy_from_slice(s.as_bytes());
    // The rights a file of the Windows disk has in Linux: scripts must run.
    put(100, "0000755\0".into());
    put(108, "0000000\0".into());
    put(116, "0000000\0".into());
    put(124, format!("{size:011o}\0"));
    put(136, format!("{time:011o}\0"));
    put(148, "        ".into());
    h[156] = kind;
    h[257..265].copy_from_slice(b"ustar  \0");
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

fn entry(out: &mut impl Write, name: &str, size: u64, time: u64, kind: u8, body: &mut dyn Read) -> Result<()> {
    if name.len() > 100 {
        let n = name.len() as u64 + 1;
        out.write_all(&header(b"././@LongLink", n, 0, b'L'))?;
        out.write_all(name.as_bytes())?;
        out.write_all(&vec![0; 1 + (512 - n as usize % 512) % 512])?;
    }
    out.write_all(&header(name.as_bytes(), size, time, kind))?;
    // Exactly what the header says, even if somebody writes to the file meanwhile.
    let done = std::io::copy(&mut body.take(size), out)?;
    std::io::copy(&mut std::io::repeat(0).take(size - done + (512 - size % 512) % 512), out)?;
    Ok(())
}

/// Gives back how many were sent and how many are gone.
fn pack(dir: &Path, all: bool, before: &str, out: &mut impl Write) -> Result<(usize, usize)> {
    let ignore = if all { String::new() } else { std::fs::read_to_string(dir.join(".dockerignore")).unwrap_or_default() };
    let mut list = List::new();
    walk(dir, "", &Ignored::read(&ignore), &mut list)?;
    let old = parse(before);
    let mut gone: Vec<&str> = old.keys().filter(|p| !list.contains_key(**p)).copied().collect();
    // What is in a folder goes before the folder.
    gone.sort_by(|a, b| b.cmp(a));
    let deleted: String = gone.iter().map(|p| format!("{p}\0")).collect();
    entry(out, "deleted", deleted.len() as u64, 0, b'0', &mut deleted.as_bytes())?;
    let mut sent = 0;
    let mut lost = vec![];
    for (path, (size, time)) in &list {
        if old.get(path.as_str()) == Some(&(*size, *time)) {
            continue;
        }
        let name = format!("files/{path}");
        if path.ends_with('/') {
            entry(out, &name, 0, 0, b'5', &mut std::io::empty())?;
            continue;
        }
        match std::fs::File::open(dir.join(path)) {
            Ok(mut f) => entry(out, &name, *size, time / 1_000_000_000, b'0', &mut f)?,
            Err(e) => {
                eprintln!("gdocker: {path}: {e}");
                lost.push(path.clone());
                continue;
            }
        }
        sent += 1;
    }
    // Not in the list, so the next run tries it again.
    list.retain(|p, _| !lost.contains(p));
    let new: String = list.iter().map(|(p, (s, t))| format!("{s} {t} {p}\n")).collect();
    entry(out, "list", new.len() as u64, 0, b'0', &mut new.as_bytes())?;
    out.write_all(&[0; 1024])?;
    out.flush()?;
    Ok((sent, gone.len()))
}

/// `glide --pack folder [all]`: the old list comes in, the stream goes out.
pub fn run(dir: &str, all: bool) -> bool {
    let mut before = String::new();
    let _ = std::io::stdin().read_to_string(&mut before);
    let mut out = std::io::BufWriter::with_capacity(1 << 20, std::io::stdout().lock());
    match pack(Path::new(dir), all, &before, &mut out) {
        Ok((sent, gone)) => {
            eprintln!("gdocker: {sent} changed, {gone} removed");
            true
        }
        Err(e) => {
            eprintln!("gdocker: {dir}: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_plain_lines_are_left_out() {
        let i = Ignored::read("# no\nvendor\n/docs/\n*.log\n.env\n.env.*\n!.env.example\n**/node_modules\nDockerfile\nstorage\n!storage/app\n");
        for yes in ["vendor", "docs", "node_modules", "web/node_modules"] {
            assert!(i.has(yes), "{yes}");
        }
        for no in ["app/vendor", "a.log", "Dockerfile", "storage", ".env.example", "src"] {
            assert!(!i.has(no), "{no}");
        }
    }
    #[test]
    fn sends_only_what_changed() {
        let d = std::env::temp_dir().join(format!("glide-pack-{}", std::process::id()));
        let long = format!("{}/{}", "a".repeat(80), "b".repeat(60));
        std::fs::create_dir_all(d.join("a".repeat(80))).unwrap();
        std::fs::write(d.join(&long), "long").unwrap();
        std::fs::write(d.join("one"), "1").unwrap();
        let go = |before: &str| {
            let mut out = vec![];
            let r = pack(&d, false, before, &mut out).unwrap();
            assert_eq!(out.len() % 512, 0);
            // The list is the last entry before two empty blocks.
            let at = out.windows(5).rposition(|w| w == b"list\0").unwrap();
            let size = u64::from_str_radix(std::str::from_utf8(&out[at + 124..at + 135]).unwrap(), 8).unwrap() as usize;
            (r, String::from_utf8(out[at + 512..at + 512 + size].to_vec()).unwrap())
        };
        let (first, list) = go("");
        assert_eq!(first, (2, 0));
        assert_eq!(go(&list).0, (0, 0));
        std::fs::remove_file(d.join("one")).unwrap();
        std::fs::write(d.join("two"), "22").unwrap();
        assert_eq!(go(&list).0, (1, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
