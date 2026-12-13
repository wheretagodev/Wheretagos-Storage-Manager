//! How big the user's cloud plan is, as the desktop apps noted it on this PC. Reads only; no network.

use crate::cloud::Provider;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Quota {
    pub total: u64,
    /// Everything that counts against the plan (at Google: mail and photos too), when known.
    pub used: Option<u64>,
}

#[cfg(windows)]
pub fn of(provider: Provider) -> Option<Quota> {
    match provider {
        Provider::Google => google(),
        Provider::OneDrive => onedrive(),
    }
}

#[cfg(not(windows))]
pub fn of(_: Provider) -> Option<Quota> {
    None
}

/// OneDrive only notes whether the account pays. Free accounts have 5 GB; a paid plan's size is not known.
#[cfg(windows)]
fn onedrive() -> Option<Quota> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\OneDrive\Accounts\Personal").ok()?;
    let paid: u32 = key.get_value("LastKnownIsPaidUser").ok()?;
    (paid == 0).then_some(Quota { total: 5 << 30, used: None })
}

/// Google Drive keeps the account's record in a SQLite file, one folder per account.
/// shortcut: with several accounts the one used last is shown, match the account to the drive letter if that confuses people.
#[cfg(windows)]
fn google() -> Option<Quota> {
    let base = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Google\DriveFS");
    let db = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .map(|e| e.path().join("metadata_sqlite_db"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .max()?
        .1;
    parse(&sqlite::blob(&db, c"select value from properties where property = 'driveway_account'")?)
}

/// The quota inside the account record: protobuf field 2, 3, 1, with 1 = total, 8 = free, 9 = used.
/// The numbers must add up, so a changed format gives nothing instead of nonsense.
fn parse(account: &[u8]) -> Option<Quota> {
    let quota = field(field(field(account, 2)?.0, 3)?.0, 1)?.0;
    let (total, free, used) = (field(quota, 1)?.1, field(quota, 8)?.1, field(quota, 9)?.1);
    (total > 0 && free.checked_add(used) == Some(total)).then_some(Quota { total, used: Some(used) })
}

/// The first protobuf field `want`: its bytes when it holds bytes, its number when it holds a number.
fn field(mut b: &[u8], want: u64) -> Option<(&[u8], u64)> {
    fn varint(b: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (&x, rest) = b.split_first()?;
            *b = rest;
            n |= u64::from(x & 127) << shift;
            if x < 128 {
                return Some(n);
            }
        }
        None
    }
    while !b.is_empty() {
        let tag = varint(&mut b)?;
        let (bytes, number) = match tag & 7 {
            0 => (&b[..0], varint(&mut b)?),
            kind @ (1 | 2 | 5) => {
                let len = match kind {
                    1 => 8,
                    5 => 4,
                    _ => usize::try_from(varint(&mut b)?).ok()?,
                };
                let (bytes, rest) = b.split_at_checked(len)?;
                b = rest;
                (bytes, 0)
            }
            _ => return None,
        };
        if tag >> 3 == want {
            return Some((bytes, number));
        }
    }
    None
}

/// The SQLite that comes with Windows.
#[cfg(windows)]
mod sqlite {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::path::Path;
    use std::ptr::null_mut;

    #[link(name = "winsqlite3", kind = "raw-dylib")]
    unsafe extern "system" {
        fn sqlite3_open_v2(name: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
        fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, len: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
        fn sqlite3_step(stmt: *mut c_void) -> c_int;
        fn sqlite3_column_blob(stmt: *mut c_void, col: c_int) -> *const u8;
        fn sqlite3_column_bytes(stmt: *mut c_void, col: c_int) -> c_int;
        fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }
    const READ_ONLY: c_int = 1;
    const ROW: c_int = 100;

    /// First column of the first row.
    pub fn blob(file: &Path, sql: &CStr) -> Option<Vec<u8>> {
        let name = CString::new(file.to_str()?).ok()?;
        let (mut db, mut stmt) = (null_mut(), null_mut());
        let mut out = None;
        // SAFETY: both strings are NUL-terminated and outlive the calls; the blob is copied before
        // the statement ends; finalize and close accept null.
        unsafe {
            if sqlite3_open_v2(name.as_ptr(), &mut db, READ_ONLY, null_mut()) == 0
                && sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut stmt, null_mut()) == 0
                && sqlite3_step(stmt) == ROW
            {
                let p = sqlite3_column_blob(stmt, 0);
                if !p.is_null() {
                    out = Some(std::slice::from_raw_parts(p, sqlite3_column_bytes(stmt, 0) as usize).to_vec());
                }
            }
            sqlite3_finalize(stmt);
            sqlite3_close(db);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(out: &mut Vec<u8>, mut n: u64) {
        while n > 127 {
            out.push(n as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
    }
    fn wrap(tag: u64, inner: &[u8]) -> Vec<u8> {
        let mut out = vec![8, 1]; // a number in front, to be skipped
        put(&mut out, tag << 3 | 2);
        put(&mut out, inner.len() as u64);
        out.extend(inner);
        out
    }

    #[test]
    fn reads_googles_record() {
        let record = |free: u64| {
            let mut q = vec![];
            for (tag, n) in [(1, 5 << 40), (3, 60 << 30), (8, free), (9, 60 << 30)] {
                put(&mut q, tag << 3);
                put(&mut q, n);
            }
            // The quota sits in field 1 of field 3 of field 2.
            let mut three = vec![];
            put(&mut three, 1 << 3 | 2);
            put(&mut three, q.len() as u64);
            three.extend(&q);
            wrap(2, &wrap(3, &three))
        };
        let good = record((5 << 40) - (60 << 30));
        assert_eq!(parse(&good), Some(Quota { total: 5 << 40, used: Some(60 << 30) }));
        assert_eq!(parse(&record(7)), None, "numbers that do not add up");
        assert_eq!(parse(&good[..good.len() - 4]), None, "cut short");
        assert_eq!(parse(&[]), None);
    }
}
