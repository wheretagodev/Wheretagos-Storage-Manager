//! Core of Wheretago's Storage Manager: scanning, app/game detection delete suggestions and autosort.
//! No UI code here, so it can be tested and reused on other platforms.

pub mod ai;
pub mod cloud;
pub mod data;
pub mod dupes;
pub mod find;
pub mod grown;
#[cfg(windows)]
mod mft;
pub mod junk;
pub mod kinds;
pub mod lessons;
pub mod migrate;
pub mod owners;
pub mod peek;
pub mod quota;
pub mod scan;
pub mod sort;
pub mod startup;
pub mod suggest;
pub mod zones;
