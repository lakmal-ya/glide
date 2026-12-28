//! Name and version for the properties of glide.exe. Both linkers (Visual Studio and GNU) take an object
//! file, so this writes one with the single resource and needs no resource compiler.
use std::path::Path;

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn pad(b: &mut Vec<u8>) {
    b.resize(b.len().next_multiple_of(4), 0);
}

/// A block of VERSIONINFO: its length, the length of the value, text or not, a name, the value and what is inside.
fn block(name: &str, value: &[u8], text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
    let count = if text { value.len() / 2 } else { value.len() };
    let mut b = vec![0, 0];
    b.extend((count as u16).to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(wide(name));
    pad(&mut b);
    b.extend(value);
    for i in inside {
        pad(&mut b);
        b.extend(i);
    }
    let n = b.len() as u16;
    b[..2].copy_from_slice(&n.to_le_bytes());
    b
}

fn version_info() -> Vec<u8> {
    let var = |n: &str| std::env::var(n).unwrap();
    let part = |n: &str| var(n).parse::<u32>().unwrap();
    let version = var("CARGO_PKG_VERSION");
    let (high, low) = (part("CARGO_PKG_VERSION_MAJOR") << 16 | part("CARGO_PKG_VERSION_MINOR"), part("CARGO_PKG_VERSION_PATCH") << 16);
    // Mark, layout, file version, product version, flags, for Windows NT, a program, no date.
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0].iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
    let line = |k: &str, v: &str| block(k, &wide(v), true, &[]);
    let lines = [
        line("ProductName", "Glide"),
        line("ProductVersion", &version),
        line("FileVersion", &version),
        line("FileDescription", "Glide"),
        line("InternalName", "glide"),
        line("OriginalFilename", "glide.exe"),
        line("LegalCopyright", "MIT licence"),
    ];
    let strings = block("StringFileInfo", &[], true, &[block("040904b0", &[], true, &lines)]);
    let languages = block("VarFileInfo", &[], true, &[block("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[])]);
    block("VS_VERSION_INFO", &fixed, false, &[strings, languages])
}

fn object(data: &[u8]) -> Vec<u8> {
    let mut o = vec![];
    let put = |o: &mut Vec<u8>, all: &[u32]| all.iter().for_each(|n| o.extend(n.to_le_bytes()));
    // Three levels: kind 16 (version), number 1, language 0x409. Then where the data is.
    let mut tree = vec![];
    for (id, next) in [(16, 0x8000_0000 | 24), (1, 0x8000_0000 | 48), (0x409, 72)] {
        put(&mut tree, &[0, 0, 0, 1 << 16, id, next]);
    }
    put(&mut tree, &[88, data.len() as u32, 0, 0]);
    tree.extend(data);
    pad(&mut tree);
    let (raw, relocation) = (60, 60 + tree.len() as u32);
    // The file: x64, one section, one symbol.
    put(&mut o, &[0x1_8664, 0, relocation + 10, 1, 0]);
    o.extend(b".rsrc\0\0\0");
    put(&mut o, &[0, 0, tree.len() as u32, raw, relocation, 0, 1, 0x4030_0040]);
    o.extend(tree);
    // The address of the data is only known to the linker.
    put(&mut o, &[72, 0]);
    o.extend(3u16.to_le_bytes());
    o.extend(b".rsrc\0\0\0");
    put(&mut o, &[0, 1]);
    o.extend([3, 0]);
    put(&mut o, &[4]);
    o
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let file = Path::new(&std::env::var("OUT_DIR").unwrap()).join("version.o");
    std::fs::write(&file, object(&version_info())).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}
