//! Embeds assets/icon.ico as the executable's icon (Windows, MSVC toolchain).
//! The .res file is written directly, so no resource compiler is needed.

fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn write_entry(res: &mut Vec<u8>, typ: u16, name: u16, data: &[u8], flags: u16, lang: u16) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&typ.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&name.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&lang.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(data);
    while res.len() % 4 != 0 {
        res.push(0);
    }
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    // Explorer thumbnail provider (thumbs crate, built first by build-dist.ps1): embedded when present.
    let dll = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("thumbs/target/release/ninjasight_thumbs.dll");
    println!("cargo:rerun-if-changed={}", dll.display());
    println!("cargo:rustc-check-cfg=cfg(thumbs_dll)");
    if dll.is_file() {
        println!("cargo:rustc-env=THUMBS_DLL_PATH={}", dll.display());
        println!("cargo:rustc-cfg=thumbs_dll");
    }
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows-msvc") {
        return;
    }
    let Ok(ico) = std::fs::read("assets/icon.ico") else {
        println!("cargo:warning=assets/icon.ico not found: the executable will have no icon");
        return;
    };
    if ico.len() < 6 || u16le(&ico[2..]) != 1 {
        println!("cargo:warning=assets/icon.ico is not a valid icon file");
        return;
    }
    let count = u16le(&ico[4..]) as usize;
    let mut res = Vec::new();
    write_entry(&mut res, 0, 0, &[], 0, 0);
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let e = &ico[6 + i * 16..6 + i * 16 + 16];
        let size = u32le(&e[8..]) as usize;
        let off = u32le(&e[12..]) as usize;
        let Some(data) = ico.get(off..off + size) else { return };
        let id = (i + 1) as u16;
        write_entry(&mut res, 3, id, data, 0x1010, 0x0409);
        group.extend_from_slice(&e[0..4]);
        group.extend_from_slice(&e[4..6]);
        group.extend_from_slice(&e[6..8]);
        group.extend_from_slice(&(size as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    write_entry(&mut res, 14, 1, &group, 0x1030, 0x0409);
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("ninjasight-icon.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
