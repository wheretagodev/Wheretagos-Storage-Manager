//! Fast scan: reads the NTFS Master File Table straight from the volume, the way WizTree does.
//! Needs admin rights (opening `\\.\C:`); any failure makes the caller fall back to a folder walk.
//!
//! Every file and folder is one 1 KB record in the MFT, so a drive with 2 million files is read
//! as ~2 GB of mostly sequential data instead of 2 million directory listings.

use crate::scan::{Ctx, Kind, Node};
use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::Ordering::Relaxed;

const ROOT_RECORD: usize = 5;
const NO_PARENT: u32 = u32::MAX;
const DOS_NAMESPACE: u8 = 2;

#[derive(Default)]
struct Record {
    parent: u32,
    name: Box<str>,
    /// Namespace of `name`; a Win32 name replaces a DOS 8.3 name.
    name_ns: u8,
    size: u64,
    modified: u64,
    used: bool,
    dir: bool,
}

fn bad(msg: &str) -> Error {
    Error::new(ErrorKind::InvalidData, msg)
}

/// Reads `buf.len()` bytes at `offset`. Volume handles reject positioned reads (error 50,
/// "not supported"), so seek first and then read.
fn read_at(volume: &mut File, buf: &mut [u8], offset: u64) -> Result<()> {
    volume.seek(SeekFrom::Start(offset))?;
    volume.read_exact(buf)
}

/// Names the step that failed, so a fallback reason says more than "not supported".
fn at(step: impl std::fmt::Display) -> impl FnOnce(Error) -> Error {
    move |e| Error::new(e.kind(), format!("{step}: {e}"))
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Windows FILETIME (100 ns since 1601) to Unix seconds.
fn unix(filetime: u64) -> u64 {
    (filetime / 10_000_000).saturating_sub(11_644_473_600)
}

pub(crate) fn scan(root: &Path, ctx: &Ctx) -> Result<Node> {
    let Some(Component::Prefix(p)) = root.components().next() else { return Err(bad("not a drive path")) };
    let Prefix::Disk(letter) = p.kind() else { return Err(bad("not a drive letter")) };
    let path = format!(r"\\.\{}:", letter as char);
    let mut volume = File::open(&path).map_err(at("opening the volume"))?;
    // Some security and anti-cheat drivers block raw volume reads even for admins (error 50);
    // NTFS still hands out single records through an ioctl, so fall back to that.
    let records = match read_mft(&mut volume, ctx) {
        Err(e) if e.raw_os_error() == Some(50) || e.to_string().contains("os error 50") => ioctl::read_mft(&path, ctx)?,
        other => other?,
    };
    let tree = Tree::new(records);
    let start = tree.find(root)?;
    Ok(tree.build(start, root.to_string_lossy().into(), root, ctx, true))
}

fn read_mft(volume: &mut File, ctx: &Ctx) -> Result<Vec<Record>> {
    // Read 4 KB so the read stays sector-aligned on 4K-sector drives too.
    let mut boot = vec![0u8; 4096];
    read_at(volume, &mut boot, 0).map_err(at("reading the boot sector"))?;
    if &boot[3..11] != b"NTFS    " {
        return Err(bad("not NTFS"));
    }
    let sector = u16_at(&boot, 0x0B) as usize;
    let spc = boot[0x0D];
    let spc = if spc > 0x80 { 1u64 << (256 - spc as u32) } else { spc as u64 };
    let cluster = sector as u64 * spc;
    let per_record = boot[0x40] as i8;
    let record = if per_record < 0 { 1usize << (-per_record) } else { per_record as usize * cluster as usize };
    let mft_offset = u64_at(&boot, 0x30) * cluster;

    // Record 0 is the MFT itself: its $DATA runs say where the rest of the MFT lies.
    let mut first = vec![0u8; record.max(cluster as usize)];
    read_at(volume, &mut first, mft_offset).map_err(at(format!("reading $MFT at {mft_offset}")))?;
    let first = &mut first[..record];
    if !fixup(first, sector) {
        return Err(bad("bad $MFT record"));
    }
    let (runs, mft_size) = mft_runs(first)?;
    let run_bytes: u64 = runs.iter().map(|&(_, len)| len * cluster).sum();
    if run_bytes < mft_size {
        // shortcut: an MFT so fragmented that its run list spills into extension records is not followed; the walk takes over.
        return Err(bad("MFT run list continues in another record"));
    }

    let count = (mft_size / record as u64) as usize;
    let mut recs: Vec<Record> = Vec::with_capacity(count);
    recs.resize_with(count, Default::default);
    let chunk = (16 << 20) / cluster as usize * cluster as usize;
    let mut buf = vec![0u8; chunk];
    let mut index = 0usize;
    for (lcn, clusters) in runs {
        let mut offset = lcn * cluster;
        let mut left = clusters * cluster;
        while left > 0 && index < count {
            if ctx.progress.cancel.load(Relaxed) {
                return Err(Error::new(ErrorKind::Interrupted, "cancelled"));
            }
            let n = left.min(chunk as u64) as usize;
            read_at(volume, &mut buf[..n], offset).map_err(at(format!("reading {n} bytes at {offset}")))?;
            for rec in buf[..n].chunks_exact_mut(record) {
                if index >= count {
                    break;
                }
                parse_record(rec, index, sector, &mut recs, ctx);
                index += 1;
            }
            offset += n as u64;
            left -= n as u64;
        }
    }
    Ok(recs)
}

/// Undo NTFS "update sequence" protection: the last two bytes of every sector were swapped
/// out for a check value when the record was written.
fn fixup(rec: &mut [u8], sector: usize) -> bool {
    if &rec[0..4] != b"FILE" {
        return false;
    }
    let off = u16_at(rec, 4) as usize;
    let n = u16_at(rec, 6) as usize;
    if n == 0 || off + n * 2 > rec.len() || (n - 1) * sector > rec.len() {
        return false;
    }
    let check = [rec[off], rec[off + 1]];
    for i in 1..n {
        let end = i * sector - 2;
        if rec[end..end + 2] != check {
            return false;
        }
        rec[end] = rec[off + i * 2];
        rec[end + 1] = rec[off + i * 2 + 1];
    }
    true
}

/// Attributes of a record as (type, attribute bytes).
fn attributes(rec: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let used = (u32_at(rec, 0x18) as usize).min(rec.len());
    let mut at = u16_at(rec, 0x14) as usize;
    std::iter::from_fn(move || {
        if at + 16 > used {
            return None;
        }
        let kind = u32_at(rec, at);
        let len = u32_at(rec, at + 4) as usize;
        if kind == 0xFFFF_FFFF || len < 16 || at + len > used {
            return None;
        }
        let attr = &rec[at..at + len];
        at += len;
        Some((kind, attr))
    })
}

/// Value bytes of a resident attribute.
fn resident(attr: &[u8]) -> Option<&[u8]> {
    if attr[8] != 0 || attr.len() < 0x18 {
        return None;
    }
    let len = u32_at(attr, 0x10) as usize;
    let off = u16_at(attr, 0x14) as usize;
    attr.get(off..off + len)
}

/// Unnamed non-resident $DATA of the $MFT record: (cluster runs, MFT size in bytes).
fn mft_runs(rec: &[u8]) -> Result<(Vec<(u64, u64)>, u64)> {
    let (_, attr) = attributes(rec)
        .find(|&(k, a)| k == 0x80 && a[9] == 0 && a[8] != 0)
        .ok_or_else(|| bad("$MFT has no $DATA"))?;
    let size = u64_at(attr, 0x30);
    let mut runs = vec![];
    let mut at = u16_at(attr, 0x20) as usize;
    let mut lcn: i64 = 0;
    while at < attr.len() && attr[at] != 0 {
        let h = attr[at];
        let (len_n, off_n) = ((h & 0xF) as usize, (h >> 4) as usize);
        at += 1;
        if at + len_n + off_n > attr.len() || len_n == 0 || len_n > 8 || off_n > 8 {
            return Err(bad("bad run list"));
        }
        let mut len = 0u64;
        for i in 0..len_n {
            len |= (attr[at + i] as u64) << (8 * i);
        }
        at += len_n;
        if off_n == 0 {
            return Err(bad("sparse run in $MFT"));
        }
        let mut delta = 0i64;
        for i in 0..off_n {
            delta |= (attr[at + i] as i64) << (8 * i);
        }
        // Sign-extend the variable-length offset.
        let shift = 64 - 8 * off_n as u32;
        delta = (delta << shift) >> shift;
        at += off_n;
        lcn += delta;
        runs.push((lcn as u64, len));
    }
    Ok((runs, size))
}

/// What one MFT record says about the file it belongs to (itself, or its base record).
pub(super) struct Partial {
    target: usize,
    base: bool,
    dir: bool,
    modified: Option<u64>,
    /// (namespace, parent record, name) of the record's best name.
    name: Option<(u8, u32, Box<str>)>,
    size: u64,
}

fn parse_record(rec: &mut [u8], index: usize, sector: usize, recs: &mut [Record], ctx: &Ctx) {
    if !fixup(rec, sector) {
        return;
    }
    if let Some(p) = parse(rec, index, ctx) {
        apply(recs, p);
    }
}

/// Reads a record whose update sequence is already undone.
pub(super) fn parse(rec: &[u8], index: usize, ctx: &Ctx) -> Option<Partial> {
    let flags = u16_at(rec, 0x16);
    if flags & 1 == 0 {
        return None; // deleted record
    }
    // Attributes that overflow a record live in "extension" records pointing at their base.
    let base = (u64_at(rec, 0x20) & 0xFFFF_FFFF_FFFF) as usize;
    let mut p = Partial { target: if base == 0 { index } else { base }, base: base == 0, dir: flags & 2 != 0, modified: None, name: None, size: 0 };
    for (kind, attr) in attributes(rec) {
        match kind {
            0x10 => {
                if let Some(v) = resident(attr).filter(|v| v.len() >= 0x10) {
                    p.modified = Some(unix(u64_at(v, 0x08)));
                }
            }
            0x30 => {
                let Some(v) = resident(attr).filter(|v| v.len() >= 0x42) else { continue };
                let ns = v[0x41];
                // Keep the first long name: further long names are hard links, counted once.
                if p.name.as_ref().is_some_and(|(old, _, _)| !(*old == DOS_NAMESPACE && ns != DOS_NAMESPACE)) {
                    continue;
                }
                let len = v[0x40] as usize;
                let Some(raw) = v.get(0x42..0x42 + len * 2) else { continue };
                let wide: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                p.name = Some((ns, (u64_at(v, 0) & 0xFFFF_FFFF_FFFF) as u32, String::from_utf16_lossy(&wide).into()));
            }
            0x80 if attr[9] == 0 => {
                // The unnamed stream is the file's content; named streams (ADS) are skipped like in the walk.
                p.size += if attr[8] == 0 {
                    resident(attr).map_or(0, |v| v.len() as u64)
                } else if attr.len() >= 0x40 && u64_at(attr, 0x10) == 0 {
                    let sparse_or_compressed = u16_at(attr, 0x0C) & 0x8001 != 0;
                    if sparse_or_compressed && attr.len() >= 0x48 { u64_at(attr, 0x40) } else { u64_at(attr, 0x30) }
                } else {
                    0 // later piece of a fragmented stream: its size is on the first piece
                };
            }
            _ => {}
        }
    }
    ctx.progress.bytes.fetch_add(p.size, Relaxed);
    if p.base && !p.dir {
        ctx.progress.files.fetch_add(1, Relaxed);
    }
    Some(p)
}

fn apply(recs: &mut [Record], p: Partial) {
    let Some(r) = recs.get_mut(p.target) else { return };
    if p.base {
        r.used = true;
        r.dir = p.dir;
    }
    if let Some(m) = p.modified {
        r.modified = m;
    }
    if let Some((ns, parent, name)) = p.name {
        if r.name.is_empty() || (r.name_ns == DOS_NAMESPACE && ns != DOS_NAMESPACE) {
            r.name = name;
            r.name_ns = ns;
            r.parent = parent;
        }
    }
    r.size += p.size;
}

/// Fetches records one by one through `FSCTL_GET_NTFS_FILE_RECORD`, for machines that block raw reads.
mod ioctl {
    use super::*;
    use rayon::prelude::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FSCTL_GET_NTFS_FILE_RECORD, FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateFileW and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn open(path: &str) -> Result<Handle> {
        let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain([0]).collect();
        // SAFETY: `wide` is NUL-terminated and outlives the call.
        let h = unsafe {
            CreateFileW(wide.as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut())
        };
        if h == INVALID_HANDLE_VALUE { Err(Error::last_os_error()) } else { Ok(Handle(h)) }
    }

    /// Fills `out` with the in-use record at or below `index`; returns its record number.
    fn record(h: &Handle, index: u64, out: &mut [u8]) -> Result<u64> {
        let mut got = 0u32;
        // SAFETY: input is an 8-byte record number, output a buffer of the stated length.
        let ok = unsafe {
            DeviceIoControl(
                h.0,
                FSCTL_GET_NTFS_FILE_RECORD,
                &index as *const u64 as _,
                8,
                out.as_mut_ptr() as _,
                out.len() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { Err(Error::last_os_error()) } else { Ok(u64_at(out, 0) & 0xFFFF_FFFF_FFFF) }
    }

    pub fn read_mft(path: &str, ctx: &Ctx) -> Result<Vec<Record>> {
        let h = open(path).map_err(at("opening the volume for ioctls"))?;
        let mut data: NTFS_VOLUME_DATA_BUFFER = unsafe { std::mem::zeroed() };
        let mut got = 0u32;
        // SAFETY: output buffer is a zeroed NTFS_VOLUME_DATA_BUFFER of the stated size.
        let ok = unsafe {
            DeviceIoControl(
                h.0,
                FSCTL_GET_NTFS_VOLUME_DATA,
                std::ptr::null(),
                0,
                &mut data as *mut _ as _,
                std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(at("reading NTFS volume data")(Error::last_os_error()));
        }
        let size = data.BytesPerFileRecordSegment as usize;
        let sector = data.BytesPerSector as usize;
        let count = (data.MftValidDataLength as u64 / size as u64) as usize;
        drop(h);

        // Output: 8-byte record number, 4-byte length, then the record.
        const HEAD: usize = 12;
        const CHUNK: usize = 1 << 16;
        let parts: Vec<Result<Vec<Partial>>> = (0..count.div_ceil(CHUNK))
            .into_par_iter()
            .map(|c| {
                let h = open(path)?;
                let mut buf = vec![0u8; HEAD + size];
                let mut out = vec![];
                for i in c * CHUNK..((c + 1) * CHUNK).min(count) {
                    if ctx.progress.cancel.load(Relaxed) {
                        return Err(Error::new(ErrorKind::Interrupted, "cancelled"));
                    }
                    // A free record makes NTFS return the nearest used one below it: skip those.
                    if record(&h, i as u64, &mut buf)? != i as u64 {
                        continue;
                    }
                    let rec = &mut buf[HEAD..];
                    // NTFS normally hands records back already fixed up; undo the update sequence only if it is still there.
                    if &rec[0..4] != b"FILE" {
                        continue;
                    }
                    fixup(rec, sector);
                    out.extend(parse(rec, i, ctx));
                }
                Ok(out)
            })
            .collect();
        let mut recs: Vec<Record> = Vec::with_capacity(count);
        recs.resize_with(count, Default::default);
        for part in parts {
            for p in part.map_err(at("reading MFT records"))? {
                apply(&mut recs, p);
            }
        }
        Ok(recs)
    }
}

/// Records with their children, as index ranges into one flat array.
struct Tree {
    recs: Vec<Record>,
    start: Vec<u32>,
    kids: Vec<u32>,
}

impl Tree {
    fn new(recs: Vec<Record>) -> Self {
        let n = recs.len();
        let parent = |i: usize| -> u32 {
            let r = &recs[i];
            if !r.used || r.name.is_empty() || i == ROOT_RECORD || r.parent as usize >= n || !recs[r.parent as usize].used {
                NO_PARENT
            } else {
                r.parent
            }
        };
        let mut start = vec![0u32; n + 1];
        for i in 0..n {
            let p = parent(i);
            if p != NO_PARENT {
                start[p as usize + 1] += 1;
            }
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut kids = vec![0u32; start[n] as usize];
        for i in 0..n {
            let p = parent(i);
            if p != NO_PARENT {
                kids[fill[p as usize] as usize] = i as u32;
                fill[p as usize] += 1;
            }
        }
        Tree { recs, start, kids }
    }

    fn children(&self, i: usize) -> &[u32] {
        &self.kids[self.start[i] as usize..self.start[i + 1] as usize]
    }

    /// Record of `path`, followed name by name from the volume root.
    fn find(&self, path: &Path) -> Result<usize> {
        let mut at = ROOT_RECORD;
        for c in path.components() {
            let Component::Normal(name) = c else { continue };
            let name = name.to_string_lossy();
            at = self
                .children(at)
                .iter()
                .map(|&k| k as usize)
                .find(|&k| self.recs[k].name.eq_ignore_ascii_case(&name) || self.recs[k].name.to_lowercase() == name.to_lowercase())
                .ok_or_else(|| bad("path not found in MFT"))?;
        }
        Ok(at)
    }

    fn build(&self, i: usize, name: Box<str>, path: &Path, ctx: &Ctx, is_root: bool) -> Node {
        let r = &self.recs[i];
        if !r.dir {
            return Node { name, size: r.size, files: 1, modified: r.modified, kind: Kind::File, children: vec![] };
        }
        let owner = if is_root { None } else { ctx.owner_at(path) };
        if let Some((id, true)) = owner {
            let (size, files, modified) = self.total(i);
            return Node { name, size, files, modified, kind: Kind::Owner(id), children: vec![] };
        }
        let mut node = Node {
            name,
            size: 0,
            files: 0,
            modified: r.modified,
            kind: owner.map_or(Kind::Dir, |(id, _)| Kind::Owner(id)),
            children: Vec::with_capacity(self.children(i).len()),
        };
        let mut child_path = PathBuf::from(path);
        for &k in self.children(i) {
            let c = &self.recs[k as usize];
            child_path.push(&*c.name);
            let child = self.build(k as usize, c.name.clone(), &child_path, ctx, false);
            child_path.pop();
            node.size += child.size;
            node.files += child.files;
            node.modified = node.modified.max(child.modified);
            node.children.push(child);
        }
        node.children.sort_unstable_by(|a, b| b.size.cmp(&a.size));
        node
    }

    fn total(&self, i: usize) -> (u64, u64, u64) {
        let r = &self.recs[i];
        if !r.dir {
            return (r.size, 1, r.modified);
        }
        self.children(i).iter().fold((0, 0, r.modified), |acc, &k| {
            let (s, f, m) = self.total(k as usize);
            (acc.0 + s, acc.1 + f, acc.2.max(m))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_run_list_with_negative_offset() {
        // Attribute header with a run list at 0x40: (len 0x10 @ lcn 0x1000), (len 0x08 @ lcn -0x100 relative).
        let mut attr = vec![0u8; 0x50];
        attr[0..4].copy_from_slice(&0x80u32.to_le_bytes());
        attr[4..8].copy_from_slice(&0x50u32.to_le_bytes());
        attr[8] = 1;
        attr[0x20..0x22].copy_from_slice(&0x40u16.to_le_bytes());
        attr[0x30..0x38].copy_from_slice(&(0x18u64 * 4096).to_le_bytes());
        attr[0x40..0x48].copy_from_slice(&[0x21, 0x10, 0x00, 0x10, 0x21, 0x08, 0x00, 0xFF]);
        let mut rec = vec![0u8; 1024];
        rec[0x14..0x16].copy_from_slice(&0x38u16.to_le_bytes());
        rec[0x18..0x1C].copy_from_slice(&(0x38u32 + 0x50 + 8).to_le_bytes());
        rec[0x38..0x88].copy_from_slice(&attr);
        rec[0x88..0x8C].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        let (runs, size) = mft_runs(&rec).unwrap();
        assert_eq!(runs, vec![(0x1000, 0x10), (0x0F00, 0x08)]);
        assert_eq!(size, 0x18 * 4096);
    }

    #[test]
    fn fixup_restores_sector_tails() {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        rec[4..6].copy_from_slice(&0x30u16.to_le_bytes());
        rec[6..8].copy_from_slice(&3u16.to_le_bytes());
        rec[0x30..0x36].copy_from_slice(&[0xAB, 0xCD, 0x11, 0x22, 0x33, 0x44]);
        rec[510..512].copy_from_slice(&[0xAB, 0xCD]);
        rec[1022..1024].copy_from_slice(&[0xAB, 0xCD]);
        assert!(fixup(&mut rec, 512));
        assert_eq!(&rec[510..512], &[0x11, 0x22]);
        assert_eq!(&rec[1022..1024], &[0x33, 0x44]);
    }
}
