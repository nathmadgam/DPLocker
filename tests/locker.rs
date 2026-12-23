//! The locker itself, without a window. Run with `cargo test --features dptest`.
#![cfg(feature = "dptest")]

mod common;

use common::*;
use dplocker::auth::State;
use dplocker::metadata::{self, Edit, Field, Fields};
use dplocker::vault::Entry;
use dplocker::{copies, locker::Locker, totp};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

fn error<T>(result: Result<T, String>) -> String {
    result.err().expect("this should have failed")
}

fn named(locker: &Locker, name: &str) -> Entry {
    locker.list(false).into_iter().find(|entry| entry.name == name).unwrap_or_else(|| panic!("no {name}"))
}

fn all_files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for item in fs::read_dir(folder).unwrap().flatten() {
        if item.path().is_dir() {
            found.extend(all_files(&item.path()));
        } else {
            found.push((item.path().display().to_string(), fs::read(item.path()).unwrap()));
        }
    }
    found
}

fn contains(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|window| window == part)
}

#[test]
fn opens_and_upgrades_a_1_0_0_locker() {
    let drive = drive_with_old_locker();
    let before: Vec<_> = all_files(&drive.data().join("store"));
    let locker = locker_on(&drive);
    assert_eq!(locker.state(), State::Ready { old: true });
    let welcome = locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    assert!(welcome.upgraded && !welcome.short_password);
    assert_eq!(locker.list(false).len(), 5);
    assert_eq!(locker.list(true)[0].name, "Supplier List.csv");
    for name in ["Client Contract.docx", "Budget 2026.xlsx", "Invoice 0042.pdf", "Meeting Notes.txt"] {
        assert_eq!(*locker.read(&named(&locker, name)).unwrap(), fs::read(sample(name)).unwrap(), "{name}");
    }
    // Only the key file changed, and it no longer gives anything away.
    assert_eq!(all_files(&drive.data().join("store")), before);
    let auth = fs::read(drive.data().join("auth.json")).unwrap();
    assert!(!contains(&auth, OLD_SECRET.as_bytes()) && !contains(&auth, b"$2a$") && !contains(&auth, b"wrappedKey"));
    assert!(!drive.data().join("auth.json.old").exists() && !drive.data().join("auth.json.new").exists());

    let again = locker_on(&drive);
    assert_eq!(again.state(), State::Ready { old: false });
    again.forget_attempts();
    assert!(!again.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap().upgraded);
    assert_eq!(again.list(false).len(), 5);
}

#[test]
fn wrong_attempts_change_nothing_and_survive_a_restart() {
    let drive = drive_with_old_locker();
    let auth = fs::read(drive.data().join("auth.json")).unwrap();
    let locker = locker_on(&drive);
    assert!(error(locker.unlock("wrong password", &code_now(OLD_SECRET))).contains("Wrong password or code"));
    assert!(error(locker.unlock(OLD_PASSWORD, &wrong_code(OLD_SECRET))).contains("Wrong password or code"));
    assert!(!locker.is_open() && locker.list(false).is_empty());
    assert_eq!(fs::read(drive.data().join("auth.json")).unwrap(), auth);
    // Three more, across "restarts", reach the limit of five.
    for _ in 0..3 {
        assert!(error(locker_on(&drive).unlock("wrong password", "123456")).contains("Wrong password"));
    }
    assert!(error(locker_on(&drive).unlock(OLD_PASSWORD, &code_now(OLD_SECRET))).contains("Too many attempts"));
    locker.forget_attempts();
    assert!(locker_on(&drive).unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).is_ok());
}

#[test]
fn a_code_works_once() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    let code = code_now(OLD_SECRET);
    locker.unlock(OLD_PASSWORD, &code).unwrap();
    assert!(error(locker_on(&drive).unlock(OLD_PASSWORD, &code)).contains("already used"));
}

#[test]
fn new_locker_keeps_nothing_readable() {
    let drive = Folder::new("USB Drive");
    let locker = locker_on(&drive);
    assert_eq!(locker.state(), State::New);
    let secret = totp::new_secret();
    assert!(error(locker.set_up("short", &code_now(&secret), "USB Drive", &secret)).contains("at least 10"));
    assert!(error(locker.set_up(NEW_PASSWORD, &wrong_code(&secret), "USB Drive", &secret)).contains("doesn’t match"));
    assert_eq!(locker.state(), State::New);
    locker.set_up(NEW_PASSWORD, &code_now(&secret), "My phone", &secret).unwrap();
    locker.add(&sample("Client Contract.docx")).unwrap();
    let plain = fs::read(sample("Client Contract.docx")).unwrap();
    for (path, content) in all_files(&drive.0) {
        for readable in [&plain[..64], b"Client Contract", secret.as_bytes(), NEW_PASSWORD.as_bytes(), b"My phone"] {
            assert!(!contains(&content, readable), "{path} holds something readable");
        }
    }
    locker.forget_attempts();
    let again = locker_on(&drive);
    again.unlock(NEW_PASSWORD, &code_now(&secret)).unwrap();
    assert_eq!(*again.read(&named(&again, "Client Contract.docx")).unwrap(), plain);
    assert!(error(again.set_up(NEW_PASSWORD, "1", "", &secret)).contains("already has a locker"));
}

#[test]
fn changes_password_and_authenticator() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    locker.forget_attempts();
    assert!(error(locker.change_password("wrong", &code_now(OLD_SECRET), NEW_PASSWORD)).contains("Wrong password"));
    assert!(error(locker.change_password(OLD_PASSWORD, &code_now(OLD_SECRET), "short")).contains("at least 10"));
    locker.change_password(OLD_PASSWORD, &code_now(OLD_SECRET), NEW_PASSWORD).unwrap();
    let secret = totp::new_secret();
    assert!(error(locker.relink("wrong", &code_now(&secret), "", &secret)).contains("Wrong password"));
    assert!(error(locker.relink(NEW_PASSWORD, &wrong_code(&secret), "", &secret)).contains("doesn’t match"));
    locker.relink(NEW_PASSWORD, &code_now(&secret), "New phone", &secret).unwrap();
    locker.forget_attempts();
    let again = locker_on(&drive);
    assert!(again.unlock(OLD_PASSWORD, &code_now(&secret)).is_err());
    assert!(again.unlock(NEW_PASSWORD, &code_now(OLD_SECRET)).is_err());
    again.unlock(NEW_PASSWORD, &code_now(&secret)).unwrap();
    assert_eq!(again.list(false).len(), 5);
}

#[test]
fn survives_a_drive_pulled_during_the_upgrade() {
    // Between the two renames: the old file is set aside and the new one not in place yet.
    let drive = drive_with_old_locker();
    let auth = drive.data().join("auth.json");
    fs::rename(&auth, drive.data().join("auth.json.old")).unwrap();
    fs::write(drive.data().join("auth.json.new"), "half a fi").unwrap();
    assert!(locker_on(&drive).unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap().upgraded);
    // After both renames: the old file is still around and has to go.
    fs::copy(testdata().join("locker-1.0.0/auth.json"), drive.data().join("auth.json.old")).unwrap();
    let locker = locker_on(&drive);
    assert!(!drive.data().join("auth.json.old").exists());
    locker.forget_attempts();
    assert!(!locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap().upgraded);
}

#[test]
fn never_sets_up_over_existing_files() {
    for (missing, state) in [("auth.json", State::Damaged), ("index", State::Ready { old: true })] {
        let drive = drive_with_old_locker();
        fs::remove_file(drive.data().join(missing)).unwrap();
        let locker = locker_on(&drive);
        assert_eq!(locker.state(), state);
        let secret = totp::new_secret();
        assert!(error(locker.set_up(NEW_PASSWORD, &code_now(&secret), "", &secret)).contains("already has a locker"));
        if missing == "index" {
            assert!(error(locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET))).contains("file list is missing"));
            assert!(!drive.data().join("index").exists());
        }
    }
    let drive = drive_with_old_locker();
    fs::write(drive.data().join("auth.json"), "{ damaged").unwrap();
    assert_eq!(locker_on(&drive).state(), State::Damaged);
}

#[test]
fn notices_changed_files() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let entry = named(&locker, "Meeting Notes.txt");
    let blob = drive.data().join("store").join(&entry.id);
    let mut data = fs::read(&blob).unwrap();
    data[20] ^= 1;
    fs::write(&blob, data).unwrap();
    assert!(error(locker.read(&entry)).contains("damaged"));
    // Weaker key settings written into the key file are refused, not followed.
    let auth = drive.data().join("auth.json");
    let text = fs::read_to_string(&auth).unwrap().replace("\"passes\": 4", "\"passes\": 1");
    fs::write(&auth, text).unwrap();
    locker.forget_attempts();
    assert!(locker_on(&drive).unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).is_err());
}

#[test]
fn accepts_only_documents_up_to_25_mb() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let outside = Folder::new("outside");
    let file = |name: &str, size: usize| {
        let path = outside.0.join(name);
        fs::write(&path, vec![b'a'; size]).unwrap();
        path
    };
    assert!(error(locker.add(&file("program.exe", 5))).contains("not allowed"));
    assert!(error(locker.add(&file("no extension", 5))).contains("not allowed"));
    assert!(error(locker.add(&file("big.txt", 25 * 1024 * 1024 + 1))).contains("larger than 25 MB"));
    fs::create_dir(outside.0.join("Folder.pdf")).unwrap();
    assert!(error(locker.add(&outside.0.join("Folder.pdf"))).contains("not a file"));
    locker.add(&file("exactly.txt", 25 * 1024 * 1024)).unwrap();
    locker.add(&sample("Meeting Notes.txt")).unwrap();
    assert!(locker.list(false)[0].name.starts_with("Meeting Notes"));
}

#[test]
fn renames_trashes_and_deletes() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let entry = named(&locker, "Meeting Notes (2).txt");
    assert!(error(locker.rename(&entry, "  ")).contains("isn’t allowed"));
    locker.rename(&entry, "Meeting Notes").unwrap();
    assert_eq!(locker.list(false).iter().filter(|entry| entry.name == "Meeting Notes (2).txt").count(), 1);
    locker.rename(&entry, r"..\Weekly").unwrap();
    let entry = named(&locker, "Weekly.txt");
    assert!(locker.delete(&entry).is_err(), "only files in Trash can be deleted");
    locker.set_trashed(&entry, true).unwrap();
    locker.delete(&entry).unwrap();
    assert!(!drive.data().join("store").join(&entry.id).exists());
    assert_eq!((locker.list(false).len(), locker.list(true).len()), (4, 1));
}

#[test]
fn edits_and_removes_metadata() {
    for name in ["Client Contract.docx", "Budget 2026.xlsx", "Quarterly Review.pptx", "Workshop Notes.odt", "Invoice 0042.pdf", "Project Proposal.pdf"] {
        let original = fs::read(sample(name)).unwrap();
        let before = metadata::read(name, &original).unwrap();
        assert!(before.supported && !before.fields[&Field::Author].is_empty(), "{name}: {before:?}");
        let mut fields: Fields = before.fields.clone();
        fields.insert(Field::Author, "Ana <Ñ> & \"Co\"".into());
        fields.insert(Field::Keywords, "one, two".into());
        fields.insert(Field::Subject, String::new());
        let edited = metadata::edit(name, &original, Edit::Set(&fields)).unwrap();
        assert_eq!(metadata::read(name, &edited).unwrap().fields, fields, "{name}");

        let clean = metadata::edit(name, &edited, Edit::RemoveAll).unwrap();
        let after = metadata::read(name, &clean).unwrap();
        assert!(after.fields.values().all(String::is_empty), "{name}: {after:?}");
        assert!(after.info.is_empty(), "{name}: {:?}", after.info);
        for part in ["Ana <Ñ>", before.fields[&Field::Author].as_str()] {
            assert!(!contains(&clean, part.as_bytes()), "{name} still holds {part}");
        }
        // A cleaned file can be filled in again.
        let refilled = metadata::edit(name, &clean, Edit::Set(&fields)).unwrap();
        assert_eq!(metadata::read(name, &refilled).unwrap().fields[&Field::Author], fields[&Field::Author], "{name}");
        if let Ok(folder) = std::env::var("DPLOCKER_KEEP") {
            fs::write(Path::new(&folder).join(format!("edited {name}")), &edited).unwrap();
            fs::write(Path::new(&folder).join(format!("clean {name}")), &clean).unwrap();
        }
    }
    assert!(!metadata::read("notes.txt", b"hello").unwrap().supported);
    assert!(metadata::read("broken.docx", b"hello").is_err() && metadata::read("broken.pdf", b"hello").is_err());
}

#[test]
fn removes_metadata_while_adding() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let mut settings = locker.settings();
    settings.auto_clean = true;
    locker.save_settings(&settings).unwrap();
    assert_eq!(locker.settings(), settings);
    assert!(locker.add(&sample("Onboarding Checklist.docx")).unwrap());
    let result = locker.metadata(&named(&locker, "Onboarding Checklist.docx")).unwrap();
    assert_eq!(result.fields[&Field::Author], "");
    assert!(!locker.add(&sample("Supplier List.csv")).unwrap());
}

#[test]
fn opened_copies_are_removed() {
    let drive = drive_with_old_locker();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let entry = named(&locker, "Meeting Notes.txt");
    let opened = Mutex::new(String::new());
    locker.open(&entry, |path| { *opened.lock().unwrap() = path.into(); Ok(()) }).unwrap();
    let path = opened.into_inner().unwrap();
    assert!(path.ends_with(".txt") && !path.contains("Meeting"));
    assert_eq!(fs::read(&path).unwrap(), fs::read(sample("Meeting Notes.txt")).unwrap());
    copies::remove_old();
    assert!(Path::new(&path).exists());
    #[cfg(windows)]
    {
        // Another program has it open: it stays on the list and is named.
        let held = fs::File::open(&path).unwrap();
        assert_eq!(copies::remove_all(), ["Meeting Notes.txt"]);
        drop(held);
    }
    assert!(copies::remove_all().is_empty());
    assert!(!Path::new(&path).exists());
    let mut failed = Mutex::new(String::new());
    let result = locker.open(&entry, |path| { *failed.lock().unwrap() = path.into(); Err("no program".into()) });
    assert_eq!(error(result), "no program");
    assert!(!Path::new(failed.get_mut().unwrap().as_str()).exists());
}

#[test]
fn imports_plain_files_from_early_builds_but_not_the_users_own() {
    let drive = drive_with_old_locker();
    fs::remove_file(drive.data().join("index")).unwrap();
    fs::remove_dir_all(drive.data().join("store")).unwrap();
    let month = drive.0.join("PDFs/2025-11");
    fs::create_dir_all(&month).unwrap();
    fs::copy(sample("Invoice 0042.pdf"), month.join("Invoice 0042.pdf")).unwrap();
    let own = drive.0.join("Presentations/My talk");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("slides.pptx"), "mine").unwrap();
    let locker = locker_on(&drive);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let entries = locker.list(false);
    assert_eq!((entries.len(), entries[0].month.as_str()), (1, "2025-11"));
    assert_eq!(*locker.read(&entries[0]).unwrap(), fs::read(sample("Invoice 0042.pdf")).unwrap());
    assert!(!drive.0.join("PDFs").exists() && !drive.data().join("PDFs").exists());
    assert_eq!(fs::read(own.join("slides.pptx")).unwrap(), b"mine");
}
