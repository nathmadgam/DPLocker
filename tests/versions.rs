//! Checks this version against a locker an older program made, and leaves it upgraded so
//! the older program can be tried on it again. Skipped unless both variables are set.

mod common;
use common::*;

#[test]
fn opens_a_locker_from_another_program() {
    let (Ok(drive), Ok(secret)) = (std::env::var("DPLOCKER_OLD_DRIVE"), std::env::var("DPLOCKER_OLD_SECRET")) else { return };
    let locker = dplocker::locker::Locker::on_drive(drive.as_ref()).unwrap();
    let began = std::time::Instant::now();
    let welcome = locker.unlock("short77", &code_now(&secret)).unwrap();
    println!("unlocked in {:?}, upgraded {}, short password {}", began.elapsed(), welcome.upgraded, welcome.short_password);
    let files = locker.list(false);
    for entry in &files {
        assert_eq!(*locker.read(entry).unwrap(), std::fs::read(sample(&entry.name)).unwrap(), "{}", entry.name);
    }
    println!("{} files match", files.len());
}

/// Reaches the real release page, so it only runs when asked for.
#[test]
#[ignore = "needs the internet"]
fn finds_the_latest_release() {
    let release = dplocker::updater::latest().unwrap();
    assert!(!release.draft && release.assets.len() >= 4, "{} with {} files", release.tag_name, release.assets.len());
    println!("latest release: {}", release.tag_name);
}
