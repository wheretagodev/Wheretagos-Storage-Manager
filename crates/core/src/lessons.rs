//! What the user's corrections teach: a sorted file they moved to another folder says where files
//! like it belong. "Like it" is the shared start of the name (MATH_1, MATH_2...), else the site it
//! came from together with its type.

use crate::sort::{self, Move, Run};
use crate::{peek, zones};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "by")]
pub enum What {
    Name { start: String },
    Site { site: String, ext: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lesson {
    pub what: What,
    pub to: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Lessons {
    pub list: Vec<Lesson>,
    /// Corrections already learned from (where the file was put, where the user took it), so a
    /// lesson the user deleted does not come back.
    seen: HashMap<String, String>,
}

fn by_name(file: &Path) -> Option<What> {
    sort::stem_group(&file.file_name()?.to_string_lossy()).map(|s| What::Name { start: s.to_lowercase() })
}
fn by_site(file: &Path) -> Option<What> {
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    Some(What::Site { site: peek::site(file)?, ext })
}

impl Lessons {
    /// Files like `file` go to `folder` from now on. False: nothing about it tells which others are like it.
    pub fn teach(&mut self, file: &Path, folder: &str) -> bool {
        let Some(what) = by_name(file).or_else(|| by_site(file)) else { return false };
        self.list.retain(|l| l.what != what);
        self.list.push(Lesson { what, to: folder.into() });
        true
    }

    /// Looks where the sorted files of `runs` are now. True: something was learned.
    pub fn look(&mut self, runs: &[Run]) -> bool {
        let mut new = false;
        // Oldest first: the last correction counts.
        for run in runs.iter().rev().filter(|r| !r.undone) {
            for (m, &id) in run.moves.iter().zip(&run.ids) {
                let old = Path::new(&m.to);
                // A folder that is gone was renamed or moved whole: that says nothing about one file.
                if id == 0 || old.exists() || !old.parent().is_some_and(Path::is_dir) {
                    continue;
                }
                let Some(now) = find(old, id).filter(|p| !zones::protected(p) && !p.to_string_lossy().to_lowercase().contains(r"\$recycle.bin\")) else { continue };
                let Some(folder) = now.parent().filter(|d| Some(*d) != old.parent()).map(|d| d.to_string_lossy().to_string()) else { continue };
                if self.seen.insert(m.to.clone(), folder.clone()).as_ref() != Some(&folder) {
                    new = true;
                    self.teach(&now, &folder);
                }
            }
        }
        new
    }

    /// Sends what is like a corrected file where that one went. What is there already drops out.
    pub fn apply(&self, moves: &mut Vec<Move>) {
        let there: Vec<_> = self.list.iter().filter(|l| Path::new(&l.to).is_dir()).collect();
        if there.is_empty() {
            return;
        }
        let exts: HashSet<_> = there.iter().filter_map(|l| if let What::Site { ext, .. } = &l.what { Some(ext.as_str()) } else { None }).collect();
        let mut taken = HashSet::new();
        moves.retain_mut(|m| {
            let from = Path::new(&m.from);
            let to = |w: What| there.iter().find(|l| l.what == w).map(|l| Path::new(&l.to));
            // The site is read from the disk: only for types some lesson is about.
            let known = from.extension().is_some_and(|e| exts.contains(e.to_string_lossy().to_lowercase().as_str()));
            let Some(dir) = by_name(from).and_then(to).or_else(|| if known { by_site(from).and_then(to) } else { None }) else { return true };
            if from.starts_with(dir) {
                return false;
            }
            m.to = sort::free_name(dir, &from.file_name().unwrap_or_default().to_string_lossy(), &mut taken).to_string_lossy().into();
            true
        });
    }
}

/// A number the file keeps when it is moved or renamed on its drive; 0: unknown.
pub(crate) fn id(file: &Path) -> u64 {
    #[cfg(windows)]
    return win::id(file).unwrap_or(0);
    #[cfg(not(windows))]
    {
        let _ = file;
        0
    }
}

/// Where the file with that number is now, on the drive of `old`.
fn find(old: &Path, id: u64) -> Option<PathBuf> {
    #[cfg(windows)]
    return win::find(old, id);
    #[cfg(not(windows))]
    {
        let _ = (old, id);
        None
    }
}

#[cfg(windows)]
mod win {
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::*;

    /// Opened for its attributes only: works while another program uses it, and never downloads it.
    fn open(p: &Path) -> Option<File> {
        OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(p).ok()
    }

    pub fn id(p: &Path) -> Option<u64> {
        let f = open(p)?;
        // SAFETY: the handle is open and the struct is a plain out-value.
        unsafe {
            let mut i: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            (GetFileInformationByHandle(f.as_raw_handle(), &mut i) != 0).then(|| (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64)
        }
    }

    pub fn find(old: &Path, id: u64) -> Option<PathBuf> {
        let drive = open(old.parent()?)?;
        // SAFETY: both handles are open while used, the buffer's length is the true one.
        unsafe {
            let mut d: FILE_ID_DESCRIPTOR = std::mem::zeroed();
            d.dwSize = size_of::<FILE_ID_DESCRIPTOR>() as u32;
            d.Type = FileIdType;
            d.Anonymous.FileId = id as i64;
            let h = OpenFileById(drive.as_raw_handle(), &d, FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
            if h == INVALID_HANDLE_VALUE {
                return None;
            }
            let f = File::from_raw_handle(h);
            let mut b = vec![0u16; 2048];
            let n = GetFinalPathNameByHandleW(f.as_raw_handle(), b.as_mut_ptr(), b.len() as u32, 0) as usize;
            if n == 0 || n >= b.len() {
                return None;
            }
            let p = std::ffi::OsString::from_wide(&b[..n]).to_string_lossy().to_string();
            Some(PathBuf::from(p.strip_prefix(r"\\?\").unwrap_or(&p)))
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn learns_from_a_file_the_user_moved() {
        let t = tempfile::Builder::new().prefix("sort-test").tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let t = t.path();
        let (down, pdfs, school, journal) = (t.join("Down"), t.join("PDFs"), t.join("School"), t.join("journal"));
        [&down, &school].iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        let file = |n: &str| {
            std::fs::write(down.join(n), n).unwrap();
            Move { from: down.join(n).to_string_lossy().into(), to: pdfs.join(n).to_string_lossy().into(), size: 1, suggested: true, kind: "pdfs".into() }
        };
        let first = file("MATH_1.pdf");
        let site = file("77.pdf");
        std::fs::write(format!("{}:Zone.Identifier", site.from), "[ZoneTransfer]\r\nHostUrl=https://classroom.example.com/x\r\n").unwrap();
        sort::execute(vec![first, site], "PDFs", &journal, 1).unwrap();
        let mut l = Lessons::default();
        assert!(!l.look(&sort::history(&journal)), "nothing was moved yet");
        for n in ["MATH_1.pdf", "77.pdf"] {
            std::fs::rename(pdfs.join(n), school.join(n)).unwrap();
        }
        assert!(l.look(&sort::history(&journal)));
        assert_eq!(l.list.len(), 2, "{l:?}");

        let more = file("78.pdf");
        std::fs::write(format!("{}:Zone.Identifier", more.from), "[ZoneTransfer]\r\nHostUrl=https://classroom.example.com/y\r\n").unwrap();
        let mut plan = vec![file("math_2.pdf"), more, file("other.pdf")];
        l.apply(&mut plan);
        assert_eq!(plan.iter().map(|m| Path::new(&m.to).parent().unwrap() == school).collect::<Vec<_>>(), [true, true, false], "{plan:?}");

        // A lesson the user deleted stays deleted.
        l.list.clear();
        assert!(!l.look(&sort::history(&journal)) && l.list.is_empty());
    }
}
