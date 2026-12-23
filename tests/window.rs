//! Drives the real window against throwaway lockers in temporary folders.
//! Run with: cargo test --features dptest --test window [-- part of a test name]
//! Set DPLOCKER_SHOTS to a folder and DPLOCKER_SHOT_COMMAND to a program that takes a
//! window handle and a file name to save screenshots along the way.

mod common;
use common::*;
use dplocker::locker::{Locker, Welcome};
use dplocker::metadata::Field;
use dplocker::storage::MAX_FILE_MB;
use dplocker::ui::window::{main_window, show_for_test, Command, Main, LAUNCHED, PICKED};
use dplocker::ui::{self, open_form, unlock, Form, Kind, ANSWER};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wxdragon::prelude::*;

// ---- Reaching the interface from the test thread ----

fn on_ui<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (send, receive) = channel();
    ui::later(move || drop(send.send(work())));
    receive.recv_timeout(Duration::from_secs(20)).expect("the interface answers")
}

/// Like on_ui, for work that may open a dialog and only return once it closes.
fn start<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (send, receive) = channel();
    ui::later(move || drop(send.send(work())));
    receive
}

#[track_caller]
fn wait(what: &str, ready: impl Fn() -> bool + Send + Sync + 'static) {
    let ready = Arc::new(ready);
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        let ready = ready.clone();
        if on_ui(move || ready()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let front = on_ui(|| open_form().map(|form| (form.dialog.get_label(), form.error_text())));
    panic!("timed out waiting for {what} (dialog in front: {front:?})");
}

#[track_caller]
fn dialog(title: &'static str) {
    wait(title, move || open_form().is_some_and(|form| form.dialog.is_enabled() && form.dialog.get_label().is_some_and(|label| label.starts_with(title))));
}

#[track_caller]
fn no_dialog() {
    wait("dialogs to close", || open_form().is_none());
}

fn input(form: &Form, name: &str) -> Option<TextCtrl> {
    form.dialog.find_window_by_name(name)?.as_widget::<TextCtrl>()
}

#[track_caller]
fn type_in(name: &'static str, text: &str) {
    let text = text.to_string();
    let found = on_ui(move || open_form().and_then(|form| input(&form, name)).map(|field| field.set_value(&text)).is_some());
    assert!(found, "no field {name}");
}

fn read_field(name: &'static str) -> String {
    on_ui(move || open_form().and_then(|form| input(&form, name)).map(|field| field.get_value()).unwrap_or_default())
}

#[track_caller]
fn click(label: &'static str) {
    // Not waited for, because the click may open another dialog.
    let clicked = start(move || open_form().is_some_and(|form| form.click(label)));
    if let Ok(false) = clicked.recv_timeout(Duration::from_millis(300)) {
        panic!("no button {label}");
    }
}

#[track_caller]
fn expect_error(part: &'static str) {
    wait(part, move || open_form().is_some_and(|form| form.dialog.is_enabled() && form.error_text().contains(part)));
}

fn main_ui<T: Send + 'static>(work: impl FnOnce(&Rc<Main>) -> T + Send + 'static) -> T {
    on_ui(move || work(&main_window().expect("a main window")))
}

fn run(command: Command) {
    start(move || main_window().expect("a main window").run(command));
}

#[track_caller]
fn idle() {
    std::thread::sleep(Duration::from_millis(30));
    wait("work to finish", || main_window().is_some_and(|main| !main.is_busy()));
}

fn listed() -> Vec<String> {
    main_ui(|main| (0..main.list().get_item_count()).map(|row| main.list().get_item_text(row as i64, 0)).collect())
}

fn show_folder(name: &'static str) {
    main_ui(move |main| main.select_folder(name));
}

#[track_caller]
fn pick(names: &'static [&'static str]) {
    let count = main_ui(move |main| {
        let list = main.list();
        let mut count = 0;
        for row in 0..list.get_item_count() as i64 {
            let wanted = names.contains(&list.get_item_text(row, 0).as_str());
            count += usize::from(wanted);
            list.set_item_state(row, if wanted { ListItemState::Selected } else { ListItemState::None }, ListItemState::Selected);
        }
        count
    });
    assert_eq!(count, names.len(), "looking for {names:?} in {:?}", listed());
    std::thread::sleep(Duration::from_millis(40));
}

/// The next message boxes get this answer. Returns what they said.
fn answer(yes: bool) -> Arc<Mutex<Vec<(Kind, String)>>> {
    let said: Arc<Mutex<Vec<(Kind, String)>>> = Arc::default();
    let log = said.clone();
    *ANSWER.lock().unwrap() = Some(Box::new(move |kind, text| {
        log.lock().unwrap().push((kind, text.into()));
        yes
    }));
    said
}

#[track_caller]
fn expect_said(said: &Arc<Mutex<Vec<(Kind, String)>>>, parts: &[&str]) {
    let said = said.lock().unwrap();
    for part in parts {
        assert!(said.iter().any(|(_, text)| text.contains(part)), "nothing said {part:?} in {said:?}");
    }
}

fn shot(name: &str) {
    let (Ok(folder), Ok(command)) = (std::env::var("DPLOCKER_SHOTS"), std::env::var("DPLOCKER_SHOT_COMMAND")) else { return };
    std::thread::sleep(Duration::from_millis(400));
    let id = on_ui(|| match open_form() {
        Some(form) => form.dialog.get_handle() as usize,
        None => main_window().map_or(0, |main| main.frame.get_handle() as usize),
    });
    let mut words = command.split(' ');
    let picture = PathBuf::from(folder).join(format!("{name}.png"));
    let result = std::process::Command::new(words.next().unwrap()).args(words).arg(id.to_string()).arg(picture).output();
    if !result.as_ref().is_ok_and(|output| output.status.success()) {
        println!("screenshot {name} failed: {result:?}");
    }
}

// ---- Lockers ----

fn quiet(locker: &Locker) {
    let mut settings = locker.settings();
    settings.update_check_disabled = true;
    locker.save_settings(&settings).unwrap();
}

fn open_old_locker() -> (Folder, Arc<Locker>) {
    let drive = drive_with_old_locker();
    std::env::set_var("DPLOCKER_FAKE_DRIVES", &drive.0);
    let locker = Arc::new(locker_on(&drive));
    quiet(&locker);
    locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).unwrap();
    let shown = locker.clone();
    on_ui(move || show_for_test(shown));
    (drive, locker)
}

/// Shows setup or unlock for a drive, like the start of the program.
fn ask_to_unlock(drive: &Folder) -> (Arc<Locker>, Receiver<Option<Welcome>>) {
    let locker = Arc::new(locker_on(drive));
    quiet(&locker);
    let shown = locker.clone();
    let result = start(move || {
        let parent = Frame::builder().with_title("parent").build();
        let welcome = unlock::unlock(&parent, &shown);
        parent.destroy();
        welcome
    });
    (locker, result)
}

fn finished<T>(result: Receiver<T>) -> T {
    result.recv_timeout(Duration::from_secs(20)).expect("the dialog closes")
}

// ---- Tests ----

fn first_run_creates_a_locker() {
    let drive = Folder::new("USB Drive");
    let (locker, unlocked) = ask_to_unlock(&drive);
    dialog("Set Up DPLocker");
    shot("setup");
    let secret = read_field("linkKey").replace(' ', "");
    type_in("password", NEW_PASSWORD);
    type_in("repeat", "different");
    type_in("code", &code_now(&secret));
    click("Create Locker");
    expect_error("don’t match");
    type_in("password", "short");
    type_in("repeat", "short");
    click("Create Locker");
    expect_error("10 characters");
    type_in("password", NEW_PASSWORD);
    type_in("repeat", NEW_PASSWORD);
    type_in("code", &wrong_code(&secret));
    click("Create Locker");
    expect_error("code doesn’t match");
    assert!(!locker.is_open(), "a wrong code created a locker");
    type_in("code", &code_now(&secret));
    click("Create Locker");
    assert!(finished(unlocked).is_some(), "setup didn’t open the locker");

    let shown = locker.clone();
    on_ui(move || show_for_test(shown));
    shot("empty");
    assert!(main_ui(|main| main.empty.is_shown() && main.empty_text.get_label().contains("No files here yet")));
    main_ui(|main| main.add_files(vec![sample("Client Contract.docx")]));
    idle();
    assert_eq!(listed(), ["Client Contract.docx"]);
    let plain = fs::read(sample("Client Contract.docx")).unwrap();
    for item in fs::read_dir(drive.data().join("store")).unwrap().flatten() {
        let content = fs::read(item.path()).unwrap();
        assert!(!content.windows(64).any(|part| part == &plain[..64]), "a stored file is readable");
    }
    locker.lock();
    locker.forget_attempts();
    locker.unlock(NEW_PASSWORD, &code_now(&secret)).expect("the new locker opens again");
}

fn unlocking() {
    let drive = drive_with_old_locker();
    let (locker, unlocked) = ask_to_unlock(&drive);
    dialog("Unlock DPLocker");
    shot("unlock");
    let attempt = |password: &str, code: &str| {
        type_in("password", password);
        type_in("code", code);
        click("Unlock");
    };
    attempt("wrong password", &code_now(OLD_SECRET));
    expect_error("Wrong password or code");
    shot("unlock-wrong");
    on_ui(|| open_form().unwrap().show_error(""));
    attempt(OLD_PASSWORD, &wrong_code(OLD_SECRET));
    expect_error("Wrong password or code");
    assert!(!locker.is_open(), "files are readable without unlocking");
    for _ in 0..3 {
        on_ui(|| open_form().unwrap().show_error(""));
        attempt(OLD_PASSWORD, &wrong_code(OLD_SECRET));
        wait("an answer", || open_form().is_some_and(|form| form.dialog.is_enabled() && !form.error_text().is_empty()));
    }
    on_ui(|| open_form().unwrap().show_error(""));
    attempt(OLD_PASSWORD, &code_now(OLD_SECRET));
    expect_error("Too many attempts");
    locker.forget_attempts();
    type_in("password", OLD_PASSWORD);
    type_in("code", &code_now(OLD_SECRET));
    press_enter("code");
    let welcome = finished(unlocked).expect("the right password didn’t open the 1.0.0 locker");
    assert!(welcome.upgraded);
}

/// Enter must unlock, not press Cancel.
#[cfg(windows)]
fn press_enter(field: &'static str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP};
    on_ui(move || {
        let field = input(&open_form().unwrap(), field).unwrap();
        field.set_focus();
        for message in [WM_KEYDOWN, WM_CHAR, WM_KEYUP] {
            unsafe { PostMessageW(field.get_handle() as _, message, 13, 0x1c0001) };
        }
    });
}

#[cfg(not(windows))]
fn press_enter(_: &'static str) {
    click("Unlock");
}

fn cancelling_unlock() {
    let drive = drive_with_old_locker();
    let (locker, unlocked) = ask_to_unlock(&drive);
    dialog("Unlock DPLocker");
    click("Cancel");
    assert!(finished(unlocked).is_none() && !locker.is_open());
}

fn a_damaged_locker_explains_itself() {
    let drive = drive_with_old_locker();
    fs::write(drive.data().join("auth.json"), "not json").unwrap();
    let said = answer(true);
    let (_, unlocked) = ask_to_unlock(&drive);
    assert!(finished(unlocked).is_none());
    expect_said(&said, &["can’t be opened"]);
}

fn exporting_old_files() {
    let (_drive, _) = open_old_locker();
    shot("main");
    assert_eq!(listed().len(), 5);
    let folder = Folder::new("exports");
    for name in ["Client Contract.docx", "Budget 2026.xlsx", "Invoice 0042.pdf"] {
        pick(match name {
            "Client Contract.docx" => &["Client Contract.docx"],
            "Budget 2026.xlsx" => &["Budget 2026.xlsx"],
            _ => &["Invoice 0042.pdf"],
        });
        *PICKED.lock().unwrap() = Some(vec![folder.0.join(name)]);
        run(Command::Export);
        idle();
        assert_eq!(fs::read(folder.0.join(name)).unwrap(), fs::read(sample(name)).unwrap(), "{name} differs");
    }
    // Several at once go to a folder and never replace what is there.
    fs::write(folder.0.join("Meeting Notes.txt"), "already here").unwrap();
    run(Command::SelectAll);
    std::thread::sleep(Duration::from_millis(80));
    *PICKED.lock().unwrap() = Some(vec![folder.0.clone()]);
    run(Command::Export);
    idle();
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 9);
    assert_eq!(fs::read(folder.0.join("Meeting Notes.txt")).unwrap(), b"already here");
    show_folder("Trash");
    assert_eq!(listed(), ["Supplier List.csv"]);
}

fn adding_and_rejecting() {
    let (_drive, _) = open_old_locker();
    let bad = Folder::new("bad");
    fs::write(bad.0.join("blocked.exe"), "not a program").unwrap();
    fs::write(bad.0.join("too big.txt"), vec![0; MAX_FILE_MB as usize * 1024 * 1024 + 1]).unwrap();
    fs::create_dir(bad.0.join("Folder.pdf")).unwrap();
    let said = answer(true);
    *PICKED.lock().unwrap() = Some(vec![
        sample("Quarterly Review.pptx"),
        bad.0.join("blocked.exe"),
        sample("Workshop Notes.odt"),
        bad.0.join("too big.txt"),
        bad.0.join("Folder.pdf"),
        sample("Project Proposal.pdf"),
    ]);
    run(Command::Add);
    idle();
    wait("problems", || true);
    expect_said(&said, &["3 files had problems", "blocked.exe", "too big.txt", "Folder.pdf"]);
    assert_eq!(listed().len(), 8);
    show_folder("Presentations");
    assert_eq!(listed(), ["Quarterly Review.pptx"]);
}

fn searching_and_sorting() {
    let (_drive, _) = open_old_locker();
    main_ui(|main| main.search.set_value("NOTES"));
    assert_eq!(listed().len(), 2);
    shot("search");
    main_ui(|main| main.search.set_value("nothing like this"));
    assert!(main_ui(|main| main.empty.is_shown() && main.empty_text.get_label().contains("No files match")));
    main_ui(|main| main.search.set_value(""));
    run(Command::SortName);
    let mut sorted = listed();
    assert_eq!(sorted[0], "Budget 2026.xlsx");
    sorted.reverse();
    run(Command::SortName);
    assert_eq!(listed(), sorted);
    run(Command::SortSize);
    let sizes = main_ui(|main| main.shown().iter().map(|entry| entry.size).collect::<Vec<_>>());
    assert!(sizes.is_sorted(), "{sizes:?}");
}

fn icon_view_is_remembered() {
    let (_drive, locker) = open_old_locker();
    run(Command::LargeIcons);
    assert!(main_ui(|main| main.icons.is_shown() && !main.details.is_shown()));
    assert_eq!(listed().len(), 5);
    pick(&["Invoice 0042.pdf"]);
    shot("icons");
    assert_eq!(main_ui(|main| main.selected().len()), 1);
    assert_eq!(locker.settings().view, "icons");
    on_ui(move || show_for_test(locker));
    assert!(main_ui(|main| main.icons.is_shown()));
}

fn right_click_menu() {
    let (_drive, _) = open_old_locker();
    let offers = || main_ui(|main| main.context_commands().into_iter().flatten().collect::<Vec<_>>());
    pick(&[]);
    assert!(offers().contains(&Command::Add));
    pick(&["Invoice 0042.pdf"]);
    assert!(offers().contains(&Command::Trash) && offers().contains(&Command::Rename));
    show_folder("Trash");
    pick(&["Supplier List.csv"]);
    assert!(offers().contains(&Command::Restore) && !offers().contains(&Command::Trash));
}

fn opening_a_copy() {
    let (_drive, _) = open_old_locker();
    *LAUNCHED.lock().unwrap() = Some(Vec::new());
    pick(&["Invoice 0042.pdf"]);
    run(Command::Open);
    idle();
    let opened = PathBuf::from(&LAUNCHED.lock().unwrap().as_ref().unwrap()[0]);
    assert_eq!(fs::read(&opened).unwrap(), fs::read(sample("Invoice 0042.pdf")).unwrap());
    // Locking removes the readable copy.
    let said = answer(true);
    run(Command::Lock);
    dialog("Unlock DPLocker");
    assert!(!opened.exists(), "a readable copy stayed behind");
    assert!(said.lock().unwrap().is_empty());
    assert!(on_ui(|| main_window().is_some_and(|main| !main.frame.is_shown() && main.details.get_item_count() == 0)));
    click("Cancel");
    no_dialog();
}

fn rename_trash_restore_delete() {
    let (drive, _) = open_old_locker();
    pick(&["Meeting Notes (2).txt"]);
    run(Command::Rename);
    dialog("Rename");
    shot("rename");
    type_in("newName", " ");
    click("OK");
    expect_error("isn’t allowed");
    type_in("newName", "Weekly Notes");
    click("OK");
    no_dialog();
    assert!(listed().contains(&"Weekly Notes.txt".to_string()));
    pick(&["Weekly Notes.txt", "Budget 2026.xlsx"]);
    run(Command::Trash);
    idle();
    assert_eq!(listed().len(), 3);
    show_folder("Trash");
    assert_eq!(listed().len(), 3);
    pick(&["Budget 2026.xlsx"]);
    shot("trash");
    assert!(main_ui(|main| main.is_enabled(Command::Restore) && !main.is_enabled(Command::Trash) && !main.is_enabled(Command::Rename)));
    run(Command::Restore);
    idle();
    assert_eq!(listed().len(), 2);
    pick(&["Weekly Notes.txt"]);
    let said = answer(false);
    run(Command::Delete);
    idle();
    expect_said(&said, &["Permanently delete “Weekly Notes.txt”?"]);
    assert_eq!(listed().len(), 2, "Cancel deleted the file");
    answer(true);
    run(Command::Delete);
    idle();
    assert_eq!(listed(), ["Supplier List.csv"]);
    assert_eq!(fs::read_dir(drive.data().join("store")).unwrap().count(), 5);
}

fn properties_and_metadata() {
    let (_drive, locker) = open_old_locker();
    let entry = |name: &str| locker.list(false).into_iter().find(|entry| entry.name == name).expect("file");
    pick(&["Client Contract.docx"]);
    run(Command::Properties);
    dialog("Client Contract.docx Properties");
    shot("properties");
    on_ui(|| {
        let tabs = open_form().unwrap().dialog.find_window_by_name("notebook").and_then(|window| window.as_widget::<Notebook>());
        tabs.map(|tabs| tabs.set_selection(1));
    });
    shot("metadata");
    type_in("fieldAuthor", "Test Author");
    type_in("fileName", "Signed Contract");
    click("OK");
    no_dialog();
    let author = |name: &str| locker.metadata(&entry(name)).unwrap().fields.get(&Field::Author).cloned().unwrap_or_default();
    assert_eq!(author("Signed Contract.docx"), "Test Author");
    pick(&["Signed Contract.docx", "Budget 2026.xlsx"]);
    let said = answer(true);
    run(Command::CleanMetadata);
    idle();
    expect_said(&said, &["Remove all metadata from 2 files?"]);
    assert_eq!(author("Signed Contract.docx"), "");
    assert_eq!(author("Budget 2026.xlsx"), "");
    pick(&["Meeting Notes.txt"]);
    run(Command::Properties);
    dialog("Meeting Notes.txt Properties");
    click("Cancel");
    no_dialog();
}

fn settings_are_saved() {
    let (_drive, locker) = open_old_locker();
    run(Command::Settings);
    dialog("Settings");
    shot("settings");
    on_ui(|| {
        for (name, on) in [("autoClean", true), ("reminder", false)] {
            let window = open_form().unwrap().dialog.find_window_by_name(name).unwrap();
            window.as_widget::<CheckBox>().unwrap().set_value(on);
        }
    });
    click("OK");
    no_dialog();
    let saved = locker.settings();
    assert!(saved.auto_clean && saved.warning_dismissed && saved.update_check_disabled);
    assert!(main_ui(|main| !main.reminder.is_shown()));
    main_ui(|main| main.add_files(vec![sample("Onboarding Checklist.docx")]));
    idle();
    let entry = locker.list(false).into_iter().find(|entry| entry.name.starts_with("Onboarding")).unwrap();
    assert_eq!(locker.metadata(&entry).unwrap().fields.get(&Field::Author).map_or("", |author| author), "");
}

fn changing_the_password() {
    let (_drive, locker) = open_old_locker();
    locker.forget_attempts();
    let said = answer(true);
    run(Command::ChangePassword);
    dialog("Change Password");
    shot("change-password");
    type_in("current", "wrong password");
    type_in("next", NEW_PASSWORD);
    type_in("repeat", NEW_PASSWORD);
    type_in("code", &code_now(OLD_SECRET));
    click("Change Password");
    wait("an error", || open_form().is_some_and(|form| form.dialog.is_enabled() && !form.error_text().is_empty()));
    locker.forget_attempts();
    type_in("current", OLD_PASSWORD);
    type_in("code", &code_now(OLD_SECRET));
    click("Change Password");
    no_dialog();
    expect_said(&said, &["Your password was changed"]);
    locker.lock();
    locker.forget_attempts();
    assert!(locker.unlock(OLD_PASSWORD, &code_now(OLD_SECRET)).is_err());
    locker.forget_attempts();
    locker.unlock(NEW_PASSWORD, &code_now(OLD_SECRET)).expect("the new password works");
}

fn linking_a_new_authenticator() {
    let (_drive, locker) = open_old_locker();
    let said = answer(true);
    run(Command::Relink);
    dialog("Link New Authenticator");
    shot("relink");
    let secret = read_field("linkKey").replace(' ', "");
    type_in("password", OLD_PASSWORD);
    type_in("code", &code_now(&secret));
    click("Switch Authenticator");
    no_dialog();
    expect_said(&said, &["new authenticator is linked"]);
    locker.lock();
    locker.forget_attempts();
    assert!(locker.unlock(OLD_PASSWORD, &wrong_code(&secret)).is_err());
    locker.forget_attempts();
    locker.unlock(OLD_PASSWORD, &code_now(&secret)).expect("the new authenticator works");
}

fn information_dialogs() {
    let (_drive, _) = open_old_locker();
    *LAUNCHED.lock().unwrap() = Some(Vec::new());
    for (command, title, picture) in [
        (Command::DriveSpace, "Drive Space", "drive-space"),
        (Command::Licenses, "Licenses", "licenses"),
        (Command::About, "About DPLocker", "about"),
    ] {
        run(command);
        dialog(title);
        shot(picture);
        click("Close");
        no_dialog();
    }
    run(Command::Website);
    wait("the website", || LAUNCHED.lock().unwrap().as_ref().is_some_and(|opened| opened == &["https://datalprojects.com"]));
}

fn choosing_a_drive() {
    let (first, second) = (drive_with_old_locker(), Folder::new("Second Drive"));
    let list = std::env::join_paths([&first.0, &second.0]).unwrap();
    std::env::set_var("DPLOCKER_FAKE_DRIVES", list);
    let program = std::env::temp_dir().join("not a drive");
    // One drive has a locker, so nothing needs to be asked.
    let result = start({
        let program = program.clone();
        move || {
            let parent = Frame::builder().build();
            let locker = unlock::choose_locker(&parent, &program);
            parent.destroy();
            locker
        }
    });
    let locker = finished(result).expect("the only locker is chosen");
    assert!(matches!(locker.state(), dplocker::auth::State::Ready { old: true }));
    copy_folder(&testdata().join("locker-1.0.0"), &second.data());
    let result = start(move || {
        let parent = Frame::builder().build();
        let locker = unlock::choose_locker(&parent, &program);
        parent.destroy();
        locker
    });
    dialog("Choose USB Drive");
    shot("drives");
    click("Open");
    assert!(finished(result).is_some());
    std::env::remove_var("DPLOCKER_FAKE_DRIVES");
}

/// Windows must know the window takes dropped files. The drop itself ends in add_files,
/// which other tests cover.
fn accepts_dropped_files() {
    let (_drive, _) = open_old_locker();
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetPropW;
        let name: Vec<u16> = "OleDropTargetInterface\0".encode_utf16().collect();
        assert!(main_ui(move |main| unsafe { !GetPropW(main.frame.get_handle() as _, name.as_ptr()).is_null() }));
    }
}

/// Typing in the search box must never move files to Trash.
fn delete_key_in_search_edits_text() {
    let (_drive, locker) = open_old_locker();
    pick(&["Invoice 0042.pdf"]);
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN};
        let press = |on_list: bool| {
            main_ui(move |main| {
                let window = if on_list { main.list().get_handle() } else { main.search.find_window_by_name("text").unwrap().get_handle() };
                if on_list { main.list().set_focus() } else { main.search.set_focus() }
                unsafe { PostMessageW(window as _, WM_KEYDOWN, 0x2e, 0x0153_0001) };
            });
            std::thread::sleep(Duration::from_millis(200));
            idle();
        };
        press(false);
        assert_eq!(locker.list(false).len(), 5, "Del in the search box moved a file to Trash");
        press(true);
        assert_eq!(locker.list(false).len(), 4, "Del in the file list did nothing");
    }
    let _ = locker;
}

const TESTS: &[(&str, fn())] = &[
    ("first_run_creates_a_locker", first_run_creates_a_locker),
    ("unlocking", unlocking),
    ("cancelling_unlock", cancelling_unlock),
    ("a_damaged_locker_explains_itself", a_damaged_locker_explains_itself),
    ("exporting_old_files", exporting_old_files),
    ("adding_and_rejecting", adding_and_rejecting),
    ("searching_and_sorting", searching_and_sorting),
    ("icon_view_is_remembered", icon_view_is_remembered),
    ("right_click_menu", right_click_menu),
    ("opening_a_copy", opening_a_copy),
    ("rename_trash_restore_delete", rename_trash_restore_delete),
    ("properties_and_metadata", properties_and_metadata),
    ("settings_are_saved", settings_are_saved),
    ("changing_the_password", changing_the_password),
    ("linking_a_new_authenticator", linking_a_new_authenticator),
    ("information_dialogs", information_dialogs),
    ("choosing_a_drive", choosing_a_drive),
    ("accepts_dropped_files", accepts_dropped_files),
    ("delete_key_in_search_edits_text", delete_key_in_search_edits_text),
];

fn main() {
    static FAILED: AtomicBool = AtomicBool::new(false);
    let filters: Vec<String> = std::env::args().skip(1).filter(|argument| !argument.starts_with('-')).collect();
    let _ = wxdragon::main(move |app| {
        app.set_app_name("DPLocker");
        // DPLOCKER_LOOK is for screenshots.
        wxdragon::app::set_appearance(match std::env::var("DPLOCKER_LOOK").as_deref() {
            Ok("light") => wxdragon::appearance::Appearance::Light,
            Ok("dark") => wxdragon::appearance::Appearance::Dark,
            _ => wxdragon::appearance::Appearance::System,
        });
        // Never shown; keeps the program running between tests.
        let keep = Frame::builder().with_title("tests").build();
        wxdragon::app::set_top_window(&keep);
        std::thread::spawn(move || {
            let (mut passed, mut failed) = (0, 0);
            for (name, test) in TESTS {
                if !filters.is_empty() && !filters.iter().any(|filter| name.contains(filter)) {
                    continue;
                }
                let began = Instant::now();
                *ANSWER.lock().unwrap() = None;
                *PICKED.lock().unwrap() = None;
                let ok = catch_unwind(AssertUnwindSafe(test)).is_ok();
                println!("{} {name} ({:.1}s)", if ok { "ok  " } else { "FAIL" }, began.elapsed().as_secs_f32());
                if ok {
                    passed += 1;
                } else {
                    failed += 1;
                    // A dialog left open would hold up the next test.
                    for _ in 0..3 {
                        on_ui(|| open_form().map(|form| form.dialog.end_modal(ID_CANCEL)));
                    }
                }
            }
            println!("window tests: {passed} passed, {failed} failed");
            FAILED.store(failed > 0, Ordering::Relaxed);
            std::process::exit(i32::from(failed > 0));
        });
    });
    std::process::exit(i32::from(FAILED.load(Ordering::Relaxed)));
}
