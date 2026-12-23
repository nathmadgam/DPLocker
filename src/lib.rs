//! DPLocker: a portable, offline file locker for USB drives, with a native window on
//! Windows and Linux.

pub mod auth;
pub mod copies;
pub mod crypto;
pub mod files;
pub mod locker;
pub mod metadata;
pub mod platform;
pub mod storage;
pub mod totp;
pub mod ui;
pub mod updater;
pub mod vault;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
