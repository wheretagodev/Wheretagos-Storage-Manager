//! Programs that start with Windows: the Run keys, switched on and off the way Task Manager does.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Startup {
    /// Which list it is in, `|`, and its name there.
    pub id: String,
    pub name: String,
    /// The program, for its icon.
    pub exe: String,
    pub on: bool,
    /// Set for every user of this PC: changing it needs administrator rights.
    pub admin: bool,
}

/// Task Manager's switch: an even first byte (or no record) is on, an odd one is off.
fn is_on(record: &[u8]) -> bool {
    record.first().is_none_or(|b| b & 1 == 0)
}

/// The record Task Manager writes: the state, then (when off) the time it was switched off.
fn record(on: bool, now: u64) -> Vec<u8> {
    let mut v = vec![if on { 2 } else { 3 }, 0, 0, 0];
    let filetime = if on { 0 } else { (now + 11_644_473_600) * 10_000_000 };
    v.extend(filetime.to_le_bytes());
    v
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::io;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY};
    use winreg::{HKEY, RegKey, RegValue};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
    /// id, hive, Run key, name under StartupApproved.
    // shortcut: Store apps and shortcuts in the Startup folder are not listed; add them if users miss them.
    const LISTS: [(&str, HKEY, &str, &str); 3] =
        [("user", HKEY_CURRENT_USER, RUN, "Run"), ("pc", HKEY_LOCAL_MACHINE, RUN, "Run"), ("pc32", HKEY_LOCAL_MACHINE, RUN32, "Run32")];

    pub fn list() -> Vec<Startup> {
        let mut out = vec![];
        for (id, hive, run, approved) in LISTS {
            let hive = RegKey::predef(hive);
            let Ok(key) = hive.open_subkey_with_flags(run, KEY_READ) else { continue };
            let states = hive.open_subkey_with_flags(format!(r"{APPROVED}\{approved}"), KEY_READ).ok();
            for (name, _) in key.enum_values().flatten() {
                let Ok(cmd) = key.get_value::<String, _>(&name) else { continue };
                let on = states.as_ref().and_then(|s| s.get_raw_value(&name).ok()).is_none_or(|v| is_on(&v.bytes));
                out.push(Startup { id: format!("{id}|{name}"), exe: expand(crate::owners::program(&cmd)), name, on, admin: id != "user" });
            }
        }
        out.sort_by_key(|s| s.name.to_lowercase());
        out
    }

    /// `%NAME%` parts from the environment, unknown ones left as they are.
    fn expand(p: &str) -> String {
        let mut s = p.to_string();
        for (k, v) in std::env::vars() {
            s = s.replace(&format!("%{k}%"), &v).replace(&format!("%{}%", k.to_lowercase()), &v);
        }
        s
    }

    pub fn set(id: &str, on: bool, now: u64) -> io::Result<()> {
        let (list, name) = id.split_once('|').ok_or_else(|| io::Error::other("unknown startup entry"))?;
        let (_, hive, run, approved) = LISTS.into_iter().find(|l| l.0 == list).ok_or_else(|| io::Error::other("unknown startup entry"))?;
        let hive = RegKey::predef(hive);
        hive.open_subkey_with_flags(run, KEY_READ)?.get_raw_value(name)?; // must be a real entry
        let (key, _) = hive.create_subkey(format!(r"{APPROVED}\{approved}"))?;
        key.set_raw_value(name, &RegValue { bytes: record(on, now).into(), vtype: REG_BINARY })
    }
}

#[cfg(windows)]
pub use imp::{list, set};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_task_manager_records() {
        assert!(is_on(&[]) && is_on(&[2, 0]) && is_on(&[6]) && !is_on(&[3, 0]));
        assert!(is_on(&record(true, 5)) && !is_on(&record(false, 5)));
        assert_eq!(record(false, 5).len(), 12);
    }
}
