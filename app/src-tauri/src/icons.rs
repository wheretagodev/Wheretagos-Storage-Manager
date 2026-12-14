//! Real icons from the Windows shell (app executables, file types, folders, drives), served to the
//! UI as PNGs over the `icon://` scheme (`http://icon.localhost/...` inside the webview).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

static CACHE: Mutex<Option<HashMap<String, Option<Vec<u8>>>>> = Mutex::new(None);

/// The app's main executable: the named icon file, else the largest .exe in its folder or one level down,
/// skipping installers and helpers.
pub fn main_exe(root: &Path) -> Option<String> {
    const SKIP: [&str; 9] = ["unins", "setup", "crash", "helper", "update", "redist", "vc_", "dxsetup", "launcherpatch"];
    let mut best: Option<(u64, std::path::PathBuf)> = None;
    let mut dirs = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if md.is_dir() {
                if depth < 1 {
                    dirs.push((e.path(), depth + 1));
                }
            } else if name.ends_with(".exe") && !SKIP.iter().any(|s| name.contains(s)) {
                // A top-level exe beats a bigger one in a subfolder.
                let score = md.len() / (depth as u64 * 4 + 1);
                if best.as_ref().is_none_or(|(b, _)| score > *b) {
                    best = Some((score, e.path()));
                }
            }
        }
    }
    best.map(|(_, p)| p.to_string_lossy().into_owned())
}

/// `kind` is `file` (the icon of that exact file, folder or drive) or `ext` (the icon Windows
/// shows for that file type, `folder` for a plain folder). Cached for the app's lifetime.
pub fn png(kind: &str, value: &str) -> Option<Vec<u8>> {
    let key = format!("{kind}|{}", value.to_lowercase());
    if let Some(hit) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&key) {
        return hit.clone();
    }
    let out = extract(kind, value);
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, out.clone());
    out
}

#[cfg(not(windows))]
fn extract(_: &str, _: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn extract(kind: &str, value: &str) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

    thread_local!(static COM: () = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32); });
    COM.with(|_| {});

    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain([0]).collect() };
    let lower = value.to_lowercase();
    // SAFETY: every pointer passed below is a live, NUL-terminated buffer or a zeroed out-struct.
    unsafe {
        let mut icon: HICON = std::ptr::null_mut();
        if kind == "file" && [".exe", ".ico", ".dll"].iter().any(|e| lower.ends_with(e)) {
            // 48 px straight from the executable's resources, sharper than the shell's 32 px.
            let w = wide(value);
            SHDefExtractIconW(w.as_ptr(), 0, 0, &mut icon, std::ptr::null_mut(), 48);
        }
        if icon.is_null() {
            let mut info: SHFILEINFOW = std::mem::zeroed();
            let (target, attrs, flags) = match kind {
                "ext" if value == "folder" => (wide("folder"), FILE_ATTRIBUTE_DIRECTORY, SHGFI_USEFILEATTRIBUTES),
                "ext" => (wide(&format!("file.{value}")), FILE_ATTRIBUTE_NORMAL, SHGFI_USEFILEATTRIBUTES),
                _ => (wide(value), 0, 0),
            };
            let ok = SHGetFileInfoW(
                target.as_ptr(),
                attrs,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags | SHGFI_ICON | SHGFI_LARGEICON,
            );
            if ok == 0 || info.hIcon.is_null() {
                return None;
            }
            icon = info.hIcon;
        }
        let png = hicon_png(icon);
        windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(icon);
        png
    }
}

/// Pixels of an icon as a PNG, with transparency.
#[cfg(windows)]
unsafe fn hicon_png(icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON) -> Option<Vec<u8>> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(icon, &mut info) == 0 {
            return None;
        }
        let color = pixels(info.hbmColor);
        let mask = pixels(info.hbmMask);
        DeleteObject(info.hbmColor as _);
        DeleteObject(info.hbmMask as _);
        let (w, h, mut px) = color?;
        // Old icons carry no alpha channel: their transparency is in the mask instead.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            if let Some((_, _, m)) = mask.filter(|(mw, mh, _)| (*mw, *mh) == (w, h)) {
                for (p, m) in px.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
                    p[3] = if m[0] == 0 { 255 } else { 0 };
                }
            }
        }
        encode(w, h, px)
    }
}

/// Width, height and BGRA pixels of a bitmap, top row first.
#[cfg(windows)]
pub unsafe fn pixels(bmp: windows_sys::Win32::Graphics::Gdi::HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::*;
    // SAFETY: `bmp` is a live bitmap or null, and the buffer holds every row asked for.
    unsafe {
        let mut bm: BITMAP = std::mem::zeroed();
        if bmp.is_null() || GetObjectW(bmp, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as _) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth as usize, bm.bmHeight as usize);
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32); // top-down rows
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut px = vec![0u8; w * h * 4];
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let lines = GetDIBits(dc, bmp, 0, h as u32, px.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS);
        DeleteDC(dc);
        (lines > 0).then_some((w, h, px))
    }
}

/// BGRA pixels as a PNG.
pub fn encode(w: usize, h: usize, mut px: Vec<u8>) -> Option<Vec<u8>> {
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2); // BGRA -> RGBA
    }
    let mut out = vec![];
    let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header().ok()?.write_image_data(&px).ok()?;
    Some(out)
}

/// `%XX` escapes in a URL path segment back to text.
pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn extracts_shell_icons() {
        for (kind, v) in [("file", "C:\\"), ("file", "D:\\"), ("ext", "pdf"), ("ext", "folder"), ("file", r"C:\Windows\explorer.exe")] {
            let png = super::extract(kind, v);
            println!("{kind} {v}: {:?}", png.as_ref().map(|p| p.len()));
            assert!(png.is_some_and(|p| p.starts_with(b"\x89PNG")), "{kind} {v}");
        }
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(super::decode("C%3A%5CProgram%20Files%5C%C3%A9"), "C:\\Program Files\\é");
        assert_eq!(super::decode("100%"), "100%");
    }
}
