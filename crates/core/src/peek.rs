//! A short note about what a file holds: the site it was downloaded from and its first lines.
//! PDFs and old Office files go through Windows' own readers (the ones behind Windows Search),
//! which run whatever the file says: call this in a process that may crash or hang.

use std::io::Read;
use std::path::Path;

/// Text kept per file.
const MOST: usize = 240;
/// Text shown in a preview.
const PAGE: usize = 20_000;
/// Bigger files are judged by name and site only.
const BIGGEST: u64 = 60 << 20;

const TEXT: &[&str] = &["txt", "md", "csv", "log", "json", "xml", "html", "htm", "tex", "srt", "py", "js", "ts", "java", "c", "cpp", "cs", "sql", "ipynb"];
const READERS: &[&str] = &["pdf", "doc", "xls", "ppt", "rtf"];

pub fn peek(path: &Path) -> String {
    [site(path).map(|s| format!("from {s}")), Some(tidy(&text(path, MOST * 3))).filter(|t| !t.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" | ")
}

/// The site a file was downloaded from.
pub fn site(path: &Path) -> Option<String> {
    std::fs::read(format!("{}:Zone.Identifier", path.display())).ok().and_then(|b| host(&String::from_utf8_lossy(&b)))
}

/// The start of a document as it is written, for the user's own eyes.
pub fn page(path: &Path) -> String {
    text(path, PAGE)
}

/// A file that `page` reads better than a picture of it would show.
pub fn is_text(path: &Path) -> bool {
    TEXT.contains(&path.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str())
}

fn text(path: &Path, most: usize) -> String {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    match path.metadata() {
        Ok(m) if m.len() > BIGGEST || online_only(&m) => String::new(),
        Ok(_) if TEXT.contains(&ext.as_str()) => start(path, most).unwrap_or_default(),
        Ok(_) if inner(&ext).is_some() => zipped(path, inner(&ext).unwrap_or_default()).unwrap_or_default(),
        #[cfg(windows)]
        Ok(_) if READERS.contains(&ext.as_str()) => filter::text(path, most).unwrap_or_default(),
        _ => String::new(),
    }
}

/// A file kept only in the cloud: opening it would download it.
pub fn online_only(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    return std::os::windows::fs::MetadataExt::file_attributes(m) & (0x40_0000 | 0x4_0000 | 0x1000) != 0;
    #[cfg(not(windows))]
    {
        let _ = m;
        false
    }
}

fn start(path: &Path, most: usize) -> std::io::Result<String> {
    let mut b = vec![];
    std::fs::File::open(path)?.take(most.max(2048) as u64).read_to_end(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// New Office and OpenDocument files are zips: the part that holds their words.
fn inner(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "docx" => "word/document.xml",
        "pptx" => "ppt/slides/slide1.xml",
        "xlsx" => "xl/sharedStrings.xml",
        "odt" | "ods" | "odp" => "content.xml",
        _ => return None,
    })
}

fn zipped(path: &Path, part: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let mut b = vec![];
    // Enough for the first page; `take` also stops a file made to unpack without end.
    zip.by_name(part).ok()?.take(256 << 10).read_to_end(&mut b).ok()?;
    Some(words(&String::from_utf8_lossy(&b)))
}

/// The text of an XML part: a paragraph's end is a space, every other tag is nothing (Word cuts words into pieces).
fn words(xml: &str) -> String {
    let mut out = String::new();
    for piece in xml.split('<').skip(1) {
        let (tag, text) = piece.split_once('>').unwrap_or((piece, ""));
        if ["/w:p", "/a:p", "/si", "/text:p", "/text:h", "w:tab/", "w:br/"].contains(&tag.trim()) {
            out.push(' ');
        }
        out += text;
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The site in the mark Windows puts on downloads; only its name, never the whole address.
fn host(zone: &str) -> Option<String> {
    let url = |key: &str| zone.lines().find_map(|l| l.strip_prefix(key)).and_then(|u| u.split_once("://"));
    let (_, rest) = url("ReferrerUrl=").or_else(|| url("HostUrl="))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.trim();
    (host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')).then(|| host.trim_start_matches("www.").to_string())
}

/// One short line, without what could identify someone: e-mails, and words with many digits
/// (accounts, phones, document numbers).
fn tidy(text: &str) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}').filter(|w| !w.is_empty());
    let mut out = String::new();
    // Digits in a row of words, to catch "4111 1111 1111 1111" too.
    let mut run: Vec<&str> = vec![];
    let flush = |run: &mut Vec<&str>, out: &mut String| {
        let digits: Vec<_> = run.iter().map(|w| w.chars().filter(char::is_ascii_digit).count()).collect();
        if digits.iter().any(|&n| n >= 5) || digits.iter().sum::<usize>() >= 8 {
            *out += "# ";
        } else {
            run.iter().for_each(|w| *out += &format!("{w} "));
        }
        run.clear();
    };
    for w in words {
        if out.chars().count() > MOST {
            break;
        }
        if w.contains('@') {
            flush(&mut run, &mut out);
            out += "# ";
        } else if w.chars().any(|c| c.is_ascii_digit()) {
            run.push(w);
        } else {
            flush(&mut run, &mut out);
            out += &format!("{w} ");
        }
    }
    flush(&mut run, &mut out);
    out.trim().chars().take(MOST).collect()
}

#[cfg(windows)]
mod filter {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "query", kind = "raw-dylib")]
    unsafe extern "system" {
        fn LoadIFilter(path: *const u16, outer: *mut c_void, filter: *mut *mut Filter) -> i32;
    }
    #[link(name = "ole32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
        fn CoCreateInstance(class: *const Id, outer: *mut c_void, context: u32, id: *const Id, out: *mut *mut Filter) -> i32;
    }
    #[link(name = "shlwapi", kind = "raw-dylib")]
    unsafe extern "system" {
        fn SHCreateStreamOnFileEx(path: *const u16, mode: u32, attributes: u32, create: i32, template: *mut c_void, stream: *mut *mut c_void) -> i32;
    }

    #[repr(C)]
    struct Id(u32, u16, u16, [u8; 8]);
    /// Windows' own PDF reader.
    const PDF: Id = Id(0x6C337B26, 0x3E38, 0x4F98, [0x81, 0x3B, 0xFB, 0xA1, 0x8B, 0xAB, 0x64, 0xF5]);
    const IFILTER: Id = Id(0x89BCB740, 0x6119, 0x101A, [0xBC, 0xB7, 0x00, 0xDD, 0x01, 0x06, 0x55, 0xAF]);
    const IPERSIST_STREAM: Id = Id(0x00000109, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

    /// `IPersistStream`, as far as it is used.
    #[repr(C)]
    struct Persist {
        table: *const PersistTable,
    }
    #[repr(C)]
    struct PersistTable {
        query: usize,
        add: usize,
        release: unsafe extern "system" fn(*mut Persist) -> u32,
        class: usize,
        dirty: usize,
        load: unsafe extern "system" fn(*mut Persist, *mut c_void) -> i32,
    }

    /// The PDF reader takes a stream and refuses paths, so `LoadIFilter` cannot set it up.
    unsafe fn pdf(wide: &[u16], out: *mut *mut Filter) -> i32 {
        // SAFETY: as in `text`; the stream is left to the process' end, which comes soon.
        unsafe {
            let mut stream = std::ptr::null_mut();
            let r = SHCreateStreamOnFileEx(wide.as_ptr(), 0x40, 0, 0, std::ptr::null_mut(), &mut stream);
            if r < 0 {
                return r;
            }
            let r = CoCreateInstance(&PDF, std::ptr::null_mut(), 1, &IFILTER, out);
            if r < 0 {
                return r;
            }
            let mut p: *mut Persist = std::ptr::null_mut();
            let r = ((*(**out).table).query)(*out, &IPERSIST_STREAM, &mut p);
            if r < 0 {
                return r;
            }
            let r = ((*(*p).table).load)(p, stream);
            ((*(*p).table).release)(p);
            r
        }
    }

    #[repr(C)]
    struct Filter {
        table: *const Table,
    }
    /// The `IFilter` interface, in the order of filter.h.
    #[repr(C)]
    struct Table {
        query: unsafe extern "system" fn(*mut Filter, *const Id, *mut *mut Persist) -> i32,
        add: usize,
        release: unsafe extern "system" fn(*mut Filter) -> u32,
        init: unsafe extern "system" fn(*mut Filter, u32, u32, *const c_void, *mut u32) -> i32,
        chunk: unsafe extern "system" fn(*mut Filter, *mut Chunk) -> i32,
        text: unsafe extern "system" fn(*mut Filter, *mut u32, *mut u16) -> i32,
        value: usize,
        region: usize,
    }
    /// `STAT_CHUNK`.
    #[repr(C)]
    #[derive(Default)]
    struct Chunk {
        id: u32,
        break_type: u32,
        flags: u32,
        locale: u32,
        set: [u32; 4],
        prop_kind: u32,
        prop: usize,
        source: u32,
        start: u32,
        len: u32,
    }
    const HAS_TEXT: u32 = 1;
    /// `FILTER_E_END_OF_CHUNKS`.
    const END: i32 = 0x8004_1700_u32 as i32;

    /// The first `most` characters or a little more.
    pub fn text(path: &Path, most: usize) -> Option<String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut out = vec![];
        // SAFETY: `wide` is NUL-terminated; the interface is used as filter.h declares it, on the
        // thread that made it, and released once. `GetText` gets the true length of the buffer.
        unsafe {
            CoInitializeEx(std::ptr::null_mut(), 2);
            let mut f: *mut Filter = std::ptr::null_mut();
            let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
            let r = if is_pdf { pdf(&wide, &mut f) } else { LoadIFilter(wide.as_ptr(), std::ptr::null_mut(), &mut f) };
            if r < 0 || f.is_null() {
                return None;
            }
            let t = &*(*f).table;
            let mut flags = 0;
            if (t.init)(f, 1 | 2 | 4 | 8, 0, std::ptr::null(), &mut flags) >= 0 {
                // Chunks without text (pictures, properties) are passed over, but not for ever.
                for _ in 0..500 {
                    let mut c = Chunk::default();
                    let r = (t.chunk)(f, &mut c);
                    if r == END || out.len() >= most {
                        break;
                    }
                    if r < 0 || c.flags & HAS_TEXT == 0 {
                        continue;
                    }
                    while out.len() < most {
                        let mut buf = [0u16; 1024];
                        let mut n = buf.len() as u32 - 1;
                        if (t.text)(f, &mut n, buf.as_mut_ptr()) < 0 || n == 0 {
                            break;
                        }
                        out.extend_from_slice(&buf[..(n as usize).min(buf.len())]);
                    }
                    out.push(b' '.into());
                }
            }
            (t.release)(f);
        }
        Some(String::from_utf16_lossy(&out).replace('\0', " "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_numbers_and_addresses() {
        assert_eq!(tidy("Calculus  II\r\nUnit 3, 2024 "), "Calculus II Unit 3, 2024");
        assert_eq!(tidy("CURP: GARC850101HDFRRL09 tel 55 1234 5678 mail ana@x.mx end"), "CURP: # tel # mail # end");
        assert_eq!(tidy("card 4111 1111 1111 1111"), "card #");
        assert!(tidy(&"palabra ".repeat(500)).chars().count() <= MOST);
    }

    #[test]
    fn keeps_only_the_name_of_the_site() {
        assert_eq!(host("[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://www.school.edu/a?token=9\r\nHostUrl=https://cdn.x.com/f"), Some("school.edu".into()));
        assert_eq!(host("HostUrl=https://me:pw@files.example.com:8080/x"), Some("files.example.com".into()));
        assert_eq!(host("HostUrl=about:internet"), None);
    }

    #[test]
    fn reads_the_start_of_documents() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.docx");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"<w:p><w:r><w:t>Ren</w:t></w:r><w:r><w:t>tal R&amp;D</w:t></w:r></w:p><w:p><w:t>contract</w:t></w:p>").unwrap();
        z.finish().unwrap();
        assert_eq!(peek(&p), "Rental R&D contract");
        for broken in ["b.docx", "b.pdf"] {
            std::fs::write(dir.path().join(broken), "not one").unwrap();
            assert_eq!(peek(&dir.path().join(broken)), "", "{broken}");
        }
        std::fs::write(p.with_extension("txt"), "Dear Sir").unwrap();
        assert_eq!(peek(&p.with_extension("txt")), "Dear Sir");
    }
}
