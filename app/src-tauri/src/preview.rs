//! A look at a file without opening it: a picture as Windows would show it, the first page of a
//! PDF, or the start of its text. Made by a copy of this program that ends right after: a broken
//! file can only take that copy down, and no memory stays in use.

use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use wsm_core::peek;

/// Argument of the copy that makes one preview.
pub const ARG: &str = "--preview";
/// Pixels on the longer side.
const SIDE: i32 = 1400;

/// A PNG or plain text; None when there is nothing to show.
pub fn get(path: &str) -> Option<Vec<u8>> {
    let exe = std::env::current_exe().ok()?;
    let (out, ..) = crate::ai::run_out(Command::new(exe).args([ARG, path]), "", Duration::from_secs(15)).ok()?;
    (!out.is_empty()).then_some(out)
}

/// The other end of `get`.
pub fn here(path: &Path) {
    // A file kept only in the cloud would be downloaded by looking at it.
    if path.metadata().is_ok_and(|m| m.is_file() && !peek::online_only(&m)) {
        let picture = if peek::is_text(path) { None } else { picture(path) };
        let _ = std::io::stdout().write_all(&picture.unwrap_or_else(|| peek::page(path).trim().as_bytes().to_vec()));
    }
}

#[cfg(not(windows))]
fn picture(_: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn picture(path: &Path) -> Option<Vec<u8>> {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    // SAFETY: once, before anything else on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return pdf(path).ok();
    }
    thumbnail(path)
}

/// The first page, drawn by Windows' own PDF reader.
#[cfg(windows)]
fn pdf(path: &Path) -> windows::core::Result<Vec<u8>> {
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    let file = StorageFile::GetFileFromPathAsync(&path.as_os_str().into())?.join()?;
    let page = PdfDocument::LoadFromFileAsync(&file)?.join()?.GetPage(0)?;
    let size = page.Size()?;
    let options = PdfPageRenderOptions::new()?;
    let scale = SIDE as f32 / size.Width.max(size.Height).max(1.0);
    options.SetDestinationWidth((size.Width * scale) as u32)?;
    options.SetDestinationHeight((size.Height * scale) as u32)?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
    let mut bytes = vec![0; stream.Size()? as usize];
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(bytes.len() as u32)?.join()?;
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// What Explorer shows for pictures, videos and whatever else has a reader on this PC.
#[cfg(windows)]
fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
    // SAFETY: the bitmap is ours and lives until this copy of the program ends, right after.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&windows::core::HSTRING::from(path), None).ok()?;
        let bmp = item.GetImage(SIZE { cx: SIDE, cy: SIDE }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let (w, h, mut px) = crate::icons::pixels(bmp.0 as _)?;
        // Most carry no transparency and leave that byte empty.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        crate::icons::encode(w, h, px)
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn draws_a_picture() {
        let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("icons").join("128x128.png");
        let png = super::picture(&icon).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert!(super::picture(std::path::Path::new(r"C:\nothing\here.jpg")).is_none());
    }
}
