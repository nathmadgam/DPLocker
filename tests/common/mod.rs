//! Throwaway lockers in temporary folders, shared by the tests.
#![allow(dead_code)]

use dplocker::{locker::Locker, totp};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The locker in testdata/locker-1.0.0 was made by the released DPLocker 1.0.0.
pub const OLD_PASSWORD: &str = "throwaway-1.0.0";
pub const OLD_SECRET: &str = "BCK6E22UKTKTDZTJMKFURX4IBU7PAGUE";
pub const NEW_PASSWORD: &str = "made-up-password";

/// A folder that stands in for a USB drive and is removed afterwards.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("dplocker-test-{}-{number}", std::process::id())).join(name);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn data(&self) -> PathBuf {
        self.0.join("DPLocker Data")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

pub fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for item in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(item.file_name());
        if item.path().is_dir() {
            copy_folder(&item.path(), &target);
        } else {
            fs::copy(item.path(), target).unwrap();
        }
    }
}

pub fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata")
}

pub fn sample(name: &str) -> PathBuf {
    testdata().join("files").join(name)
}

pub fn drive_with_old_locker() -> Folder {
    let drive = Folder::new("USB Drive");
    copy_folder(&testdata().join("locker-1.0.0"), &drive.data());
    drive
}

pub fn code_now(secret: &str) -> String {
    totp::code(secret, totp::now() / totp::PERIOD).unwrap()
}

/// A code that can't be right by chance.
pub fn wrong_code(secret: &str) -> String {
    let step = totp::now() / totp::PERIOD;
    let near: Vec<String> = (step - 3..step + 4).map(|step| totp::code(secret, step).unwrap()).collect();
    (0..).map(|number| format!("{number:06}")).find(|code| !near.contains(code)).unwrap()
}

pub fn locker_on(drive: &Folder) -> Locker {
    Locker::on_drive(&drive.0).unwrap()
}
