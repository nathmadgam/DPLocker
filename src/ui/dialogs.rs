//! The dialogs opened from the main window's menus.

use super::unlock::{account_field, link_section};
use super::window::{describe, open_page};
use super::*;
use crate::auth::MIN_PASSWORD;
use crate::files::split_name;
use crate::locker::Locker;
use crate::metadata::{Edit, Field, Fields, Metadata};
use crate::updater::{self, Release};
use crate::vault::Entry;
use std::sync::Arc;
use zeroize::Zeroizing;

const LICENSE: &str = include_str!("../../LICENSE");
const NOTICES: &str = include_str!("../../THIRD_PARTY_NOTICES.txt");

pub fn confirm_clean(parent: &dyn WxWidget, entries: &[Entry]) -> bool {
    confirm(
        parent,
        &format!("Remove all metadata from {}?", describe(entries)),
        "This removes the author, title, company, comments, software and edit history. The content stays the same. This can’t be undone.",
        "Remove Metadata",
    )
}

/// File name, details and editable metadata. Returns true if anything was changed.
/// `details` is None for files in Trash, which can only be looked at.
pub fn properties(parent: &dyn WxWidget, locker: &Arc<Locker>, entry: &Entry, details: Option<Result<Metadata, String>>) -> bool {
    let form = Form::new(parent, &format!("{} Properties", entry.name), 420, true);
    let tabs = Notebook::builder(&form.dialog).build();
    let border = form.dip(12);

    let general = Panel::builder(&tabs).build();
    let general_grid = grid(&general);
    let (base, extension) = split_name(&entry.name);
    let picture = StaticBitmap::builder(&general).with_bitmap_bundle(Some(icons::document(&entry.category, 32))).build();
    general_grid.add(&picture, 0, SizerFlag::AlignCenterVertical, 0);
    let name_row = BoxSizer::builder(Orientation::Horizontal).build();
    let name = field(&general, "fileName", base, TextCtrlStyle::Default);
    name.set_accessibility_label("Name");
    name.enable(details.is_some());
    name_row.add(&name, 1, SizerFlag::AlignCenterVertical, 0);
    name_row.add(&value_text(&general, extension), 0, SizerFlag::AlignCenterVertical | SizerFlag::Left, form.dip(4));
    general_grid.add_sizer(&name_row, 1, SizerFlag::Expand, 0);
    let label = crate::storage::CATEGORIES.iter().find(|category| category.folder == entry.category).map_or("File", |category| category.label);
    for (title, value) in [
        ("Type:", format!("{label} ({})", extension.to_lowercase())),
        ("Location:", format!("{} / {}", entry.category, entry.month)),
        ("Size:", format!("{} ({} bytes)", format_size(entry.size as u64), grouped(entry.size))),
        ("Added:", crate::platform::format_time(entry.modified)),
    ] {
        row(&general_grid, &general, title, &value_text(&general, &value));
    }
    pad(&general, &general_grid, border);
    tabs.add_page(&general, "General", true, None);

    let changed = Rc::new(Cell::new(false));
    let mut original = Fields::new();
    let mut inputs: Vec<(Field, TextCtrl)> = Vec::new();
    if let Some(result) = details {
        let page = Panel::builder(&tabs).build();
        let column = BoxSizer::builder(Orientation::Vertical).build();
        let note = |text: &str| {
            let label = StaticText::builder(&page).with_label(&plain(text)).build();
            label.wrap(form.dip(420));
            column.add(&label, 0, SizerFlag::Expand | SizerFlag::Bottom, form.dip(10));
        };
        match result {
            Err(error) => note(&sentence(&error)),
            Ok(data) if !data.supported => note(&data.notes.join(" ")),
            Ok(data) => {
                note(&format!("{}. Other people can see this when you share the file.", data.format));
                let fields = grid(&page);
                for (key, value) in &data.fields {
                    let style = if *key == Field::Comments { TextCtrlStyle::MultiLine } else { TextCtrlStyle::Default };
                    let input = field(&page, &format!("field{key:?}"), value, style);
                    if *key == Field::Comments {
                        input.set_min_size(Size::new(form.dip(240), form.dip(56)));
                    }
                    row(&fields, &page, &format!("{}:", key.label()), &input);
                    inputs.push((*key, input));
                }
                for (title, value) in &data.info {
                    let value = if matches!(*title, "Created" | "Last saved") { format_metadata_date(value) } else { value.clone() };
                    let text = value_text(&page, &value);
                    text.wrap(form.dip(290));
                    row(&fields, &page, &format!("{title}:"), &text);
                }
                column.add_sizer(&fields, 0, SizerFlag::Expand | SizerFlag::Bottom, form.dip(10));
                if !data.notes.is_empty() {
                    note(&data.notes.join(" "));
                }
                original = data.fields;
                let clean = {
                    let (form, locker, entry, changed) = (form.clone(), locker.clone(), entry.clone(), changed.clone());
                    move || {
                        if !confirm_clean(&form.dialog, std::slice::from_ref(&entry)) {
                            return;
                        }
                        changed.set(true);
                        let (locker, entry) = (locker.clone(), entry.clone());
                        form.submit(move || locker.edit_metadata(&entry, Edit::RemoveAll), || ());
                    }
                };
                let button = form.button(&page, "&Remove All Metadata…", ID_ANY as Id, clean);
                column.add(&button, 0, SizerFlag::AlignLeft, 0);
            }
        }
        pad(&page, &column, border);
        tabs.add_page(&page, "Metadata", false, None);
    }
    form.column.add(&tabs, 1, SizerFlag::Expand | SizerFlag::All, border);
    form.error_line();

    let accept = {
        let (form, locker, entry, changed) = (form.clone(), locker.clone(), entry.clone(), changed.clone());
        let base = base.to_string();
        move || {
            let edited: Fields = inputs.iter().map(|(key, input)| (*key, input.get_value())).collect();
            // Text boxes may change line endings, which isn't an edit.
            let same = |a: &Fields, b: &Fields| a.iter().all(|(key, value)| b.get(key).map(|other| other.replace('\r', "")) == Some(value.replace('\r', "")));
            let edited = (!same(&edited, &original)).then_some(edited);
            let wanted = name.get_value();
            let wanted = (wanted != base).then_some(wanted);
            if edited.is_none() && wanted.is_none() {
                return form.accept();
            }
            changed.set(true);
            let (locker, entry) = (locker.clone(), entry.clone());
            let work = move || {
                // In this order, because changed contents are stored as a new item.
                if let Some(name) = &wanted {
                    locker.rename(&entry, name)?;
                }
                edited.map_or(Ok(()), |fields| locker.edit_metadata(&entry, Edit::Set(&fields)))
            };
            form.submit(work, || ());
        }
    };
    let ok = form.button(&form.dialog, "OK", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[ok, cancel]);
    form.run();
    changed.get()
}

/// 1234567 as 1,234,567.
fn grouped(number: i64) -> String {
    let digits = number.to_string();
    let mut result = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position) % 3 == 0 {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

/// Puts a sizer into a window with space around it.
fn pad(window: &Panel, content: &impl WxSizer, border: i32) {
    let outer = BoxSizer::builder(Orientation::Vertical).build();
    outer.add_sizer(content, 1, SizerFlag::Expand | SizerFlag::All, border);
    window.set_sizer(outer, true);
}

pub fn rename(parent: &dyn WxWidget, locker: &Arc<Locker>, entry: &Entry) -> bool {
    let form = Form::new(parent, "Rename", 340, false);
    let (base, extension) = split_name(&entry.name);
    let label = StaticText::builder(&form.dialog).with_label("&New name:").build();
    form.column.add(&label, 0, SizerFlag::Left | SizerFlag::Right | SizerFlag::Top, form.dip(12));
    let name_row = BoxSizer::builder(Orientation::Horizontal).build();
    let name = field(&form.dialog, "newName", base, TextCtrlStyle::Default);
    name.set_min_size(Size::new(form.dip(320), -1));
    name.set_accessibility_label("New name");
    name_row.add(&name, 1, SizerFlag::AlignCenterVertical, 0);
    name_row.add(&value_text(&form.dialog, extension), 0, SizerFlag::AlignCenterVertical | SizerFlag::Left, form.dip(4));
    form.column.add_sizer(&name_row, 0, SizerFlag::All | SizerFlag::Expand, form.dip(12));
    form.error_line();
    let accept = {
        let (form, locker, entry) = (form.clone(), locker.clone(), entry.clone());
        move || match locker.rename(&entry, &name.get_value()) {
            Ok(()) => form.accept(),
            Err(error) => form.show_error(&error),
        }
    };
    let ok = form.button(&form.dialog, "OK", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[ok, cancel]);
    name.set_focus();
    name.select_all();
    form.run()
}

fn secret_text(field: &TextCtrl) -> Zeroizing<String> {
    Zeroizing::new(field.get_value())
}

pub fn change_password(parent: &dyn WxWidget, locker: &Arc<Locker>) {
    let form = Form::new(parent, "Change Password", 400, false);
    let fields = form.grid();
    let window = &form.dialog;
    let (current, next) = (password_field(window, "current"), password_field(window, "next"));
    let (repeat, code) = (password_field(window, "repeat"), code_field(window));
    row(&fields, window, "&Current password:", &current);
    row(&fields, window, "&New password:", &next);
    row(&fields, window, "&Repeat new password:", &repeat);
    row(&fields, window, "&Authenticator code:", &code);
    form.column.add_sizer(&fields, 0, SizerFlag::All | SizerFlag::Expand, form.dip(12));
    form.text(&format!("Use {MIN_PASSWORD} characters or more. A few random words are strong and easy to remember."));
    form.error_line();
    let accept = {
        let (form, locker) = (form.clone(), locker.clone());
        move || {
            if next.get_value() != repeat.get_value() {
                form.show_error("The new passwords don’t match. Type them again.");
                repeat.set_focus();
                return;
            }
            let (old, new, digits) = (secret_text(&current), secret_text(&next), code.get_value());
            let locker = locker.clone();
            form.submit(move || locker.change_password(&old, &digits, &new), || ());
        }
    };
    let change = form.button(&form.dialog, "Change &Password", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[change, cancel]);
    current.set_focus();
    if form.run() {
        show_information(parent, "Your password was changed.", "Use the new one the next time you open DPLocker.");
    }
}

pub fn relink(parent: &dyn WxWidget, locker: &Arc<Locker>) {
    let form = Form::new(parent, "Link New Authenticator", 420, false);
    form.text("Use this if you got a new phone or reinstalled your authenticator app. Scan the code, then enter your password and the code the new entry shows.");
    let account = account_field(&form.dialog);
    let secret = link_section(&form, &form.dialog, &form.column, account);
    let fields = form.grid();
    let (password, code) = (password_field(&form.dialog, "password"), code_field(&form.dialog));
    row(&fields, &form.dialog, "&Name in authenticator:", &account);
    row(&fields, &form.dialog, "&Password:", &password);
    row(&fields, &form.dialog, "New &code:", &code);
    form.column.add_sizer(&fields, 0, SizerFlag::All | SizerFlag::Expand, form.dip(12));
    form.error_line();
    let accept = {
        let (form, locker) = (form.clone(), locker.clone());
        move || {
            let (typed, digits, name) = (secret_text(&password), code.get_value(), account.get_value());
            let (locker, secret) = (locker.clone(), secret.clone());
            form.submit(move || locker.relink(&typed, &digits, name.trim(), &secret), || ());
        }
    };
    let switch = form.button(&form.dialog, "&Switch Authenticator", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[switch, cancel]);
    password.set_focus();
    if form.run() {
        show_information(parent, "The new authenticator is linked.", "You can remove the old entry from your authenticator app.");
    }
}

pub fn settings(parent: &dyn WxWidget, locker: &Arc<Locker>) {
    let form = Form::new(parent, "Settings", 440, false);
    let current = locker.settings();
    form.column.add_spacer(form.dip(12));
    let option = |name: &str, title: &str, help: &str, checked: bool| {
        let check = CheckBox::builder(&form.dialog).with_label(title).build();
        check.set_name(name);
        check.set_value(checked);
        form.column.add(&check, 0, all(true, false), form.dip(12));
        let label = StaticText::builder(&form.dialog).with_label(help).build();
        label.wrap(form.dip(420));
        label.set_foreground_color(SystemSettings::get_colour(SystemColour::GrayText));
        let indented = BoxSizer::builder(Orientation::Horizontal).build();
        indented.add_spacer(form.dip(30));
        indented.add(&label, 1, SizerFlag::Right | SizerFlag::Bottom | SizerFlag::Top, form.dip(6));
        form.column.add_sizer(&indented, 0, SizerFlag::Expand, 0);
        form.column.add_spacer(form.dip(6));
        check
    };
    let clean = option(
        "autoClean",
        "Remove &metadata from files when they are added",
        "Removes author, company, comments, software and edit history from new PDF, Word, Excel, PowerPoint and OpenDocument files.",
        current.auto_clean,
    );
    let updates = option(
        "autoUpdate",
        "Check for &updates when DPLocker opens",
        "Looks for a newer release on GitHub. Nothing is installed unless you choose to.",
        !current.update_check_disabled,
    );
    let reminder = option(
        "reminder",
        "Show the &backup reminder",
        "The reminder above the file list to keep a second copy of your files.",
        !current.warning_dismissed,
    );
    let accept = {
        let (form, locker) = (form.clone(), locker.clone());
        move || {
            let mut settings = locker.settings();
            settings.auto_clean = clean.is_checked();
            settings.update_check_disabled = !updates.is_checked();
            settings.warning_dismissed = !reminder.is_checked();
            match locker.save_settings(&settings) {
                Ok(()) => form.accept(),
                Err(error) => show_error(&form.dialog, "The settings couldn’t be saved.", &sentence(&error.to_string())),
            }
        }
    };
    let ok = form.button(&form.dialog, "OK", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[ok, cancel]);
    form.run();
}

pub fn drive_space(parent: &dyn WxWidget, locker: &Arc<Locker>, current: &[Entry], trash: &[Entry]) {
    let form = Form::new(parent, "Drive Space", 400, true);
    let (total, free) = locker.space();
    if total > 0 {
        form.text(&format!("{} has {} free of {}.", locker.title(), format_size(free), format_size(total)));
        let gauge = Gauge::builder(&form.dialog).with_range(1000).with_size(form.dialog.from_dip(Size::new(400, 16))).build();
        gauge.set_value(((total - free) as f64 / total as f64 * 1000.0) as i32);
        gauge.set_accessibility_label("Space used on the drive");
        form.column.add(&gauge, 0, all(true, false) | SizerFlag::Expand, form.dip(12));
    }
    let table = ListCtrl::builder(&form.dialog)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel)
        .with_size(form.dialog.from_dip(Size::new(400, 200)))
        .build();
    table.set_accessibility_label("Space used by each type of file");
    let names: Vec<&str> = CATEGORIES.iter().map(|category| category.folder).chain([window::TRASH]).collect();
    let bundles: Vec<BitmapBundle> = names.iter().map(|name| icons::folder(name, 20)).collect();
    table.set_image_list(icons::image_list(&table, 20, &bundles), image_list_type::SMALL);
    for (column, (title, width, format)) in
        [("Type", 200, ListColumnFormat::Left), ("Files", 80, ListColumnFormat::Right), ("Size", 100, ListColumnFormat::Right)].into_iter().enumerate()
    {
        table.insert_column(column as i64, title, format, form.dip(width));
    }
    for (position, name) in names.iter().enumerate() {
        let sizes: Vec<u64> = if *name == window::TRASH {
            trash.iter().map(|entry| entry.size as u64).collect()
        } else {
            current.iter().filter(|entry| entry.category == *name).map(|entry| entry.size as u64).collect()
        };
        table.insert_item(position as i64, name, Some(position as i32));
        table.set_item_text_by_column(position as i64, 1, &sizes.len().to_string());
        table.set_item_text_by_column(position as i64, 2, &format_size(sizes.iter().sum()));
    }
    form.column.add(&table, 1, SizerFlag::Expand | SizerFlag::All, form.dip(12));
    form.text("Files in Trash still use space on the drive until you delete them permanently.");
    let close = form.cancel_button("Close");
    form.button_row(&[], &[close]);
    form.run();
}

fn bold(text: &StaticText, larger: i32) {
    if let Some(mut font) = text.get_font() {
        font.set_point_size(font.get_point_size() + larger);
        font.make_bold();
        text.set_font(&font);
    }
}

pub fn about(parent: &dyn WxWidget) {
    let form = Form::new(parent, "About DPLocker", 360, false);
    let border = form.dip(12);
    let header = BoxSizer::builder(Orientation::Horizontal).build();
    if let Some(logo) = icons::program_icon(form.dip(64)) {
        let logo = StaticBitmap::builder(&form.dialog).with_bitmap(Some(logo)).build();
        header.add(&logo, 0, SizerFlag::Right, form.dip(16));
    }
    let words = BoxSizer::builder(Orientation::Vertical).build();
    let title = StaticText::builder(&form.dialog).with_label(&format!("DPLocker {}", crate::VERSION)).build();
    bold(&title, 4);
    words.add(&title, 0, SizerFlag::Bottom, form.dip(8));
    for text in [
        "An open-source file locker for USB drives. Files are encrypted on the drive behind a password and an authenticator code.",
        "MIT License, 2026 DATAL Projects. Made in Las Piñas City, Philippines.",
    ] {
        let label = StaticText::builder(&form.dialog).with_label(text).build();
        label.wrap(form.dip(340));
        words.add(&label, 0, SizerFlag::Bottom, form.dip(8));
    }
    let link = HyperlinkCtrl::builder(&form.dialog).with_label("datalprojects.com").with_url(WEBSITE).build();
    let dialog = form.dialog;
    link.on_clicked(move |_| open_page(&dialog, WEBSITE));
    words.add(&link, 0, SizerFlag::AlignLeft, 0);
    header.add_sizer(&words, 1, SizerFlag::Expand, 0);
    form.column.add_sizer(&header, 0, SizerFlag::All | SizerFlag::Expand, border);

    let group = StaticBox::builder(&form.dialog).with_label("Developer").build();
    let developer = StaticBoxSizerBuilder::new_with_box(&group, Orientation::Horizontal).build();
    if let Some(photo) = icons::photo(form.dip(56)) {
        let photo = StaticBitmap::builder(&group).with_bitmap(Some(photo)).build();
        photo.set_accessibility_label("Photo of John Nathaniel Joseph G. Madrid");
        developer.add(&photo, 0, SizerFlag::All, form.dip(8));
    }
    let person = BoxSizer::builder(Orientation::Vertical).build();
    let name = StaticText::builder(&group).with_label("John Nathaniel Joseph G. Madrid").build();
    bold(&name, 0);
    person.add(&name, 0, SizerFlag::Bottom, form.dip(2));
    person.add(&StaticText::builder(&group).with_label("Chief Technology Officer, DATAL Projects").build(), 0, SizerFlag::AlignLeft, 0);
    developer.add_sizer(&person, 1, SizerFlag::AlignCenterVertical | SizerFlag::All, form.dip(8));
    form.column.add_sizer(&developer, 0, all(true, false) | SizerFlag::Expand, border);

    let more = form.button(&form.dialog, "&Licenses…", ID_ANY as Id, move || licenses(&dialog));
    let close = form.cancel_button("Close");
    form.button_row(&[more], &[close]);
    form.run();
}

fn reading_box(parent: &dyn WxWidget, text: &str, size: Size) -> TextCtrl {
    TextCtrl::builder(parent)
        .with_value(text)
        .with_style(TextCtrlStyle::MultiLine | TextCtrlStyle::ReadOnly | TextCtrlStyle::Rich2)
        .with_size(size)
        .build()
}

pub fn licenses(parent: &dyn WxWidget) {
    let form = Form::new(parent, "Licenses", 660, true);
    let tabs = Notebook::builder(&form.dialog).build();
    let size = form.dialog.from_dip(Size::new(660, 400));
    for (title, text) in [("DPLocker", LICENSE), ("Third-party software", NOTICES)] {
        let page = Panel::builder(&tabs).build();
        let view = reading_box(&page, text, size);
        if let Some(font) = Font::builder().with_family(FontFamily::Teletype).with_point_size(9).build() {
            view.set_font(&font);
        }
        view.set_insertion_point(0);
        let column = BoxSizer::builder(Orientation::Vertical).build();
        column.add(&view, 1, SizerFlag::Expand, 0);
        page.set_sizer(column, true);
        tabs.add_page(&page, title, false, None);
    }
    tabs.set_selection(0);
    form.column.add(&tabs, 1, SizerFlag::Expand | SizerFlag::All, form.dip(12));
    let close = form.cancel_button("Close");
    form.button_row(&[], &[close]);
    form.run();
}

/// Returns true if DPLocker has to close so the update can take its place.
pub fn update(parent: &dyn WxWidget, locker: &Arc<Locker>, release: Release, portable: bool) -> bool {
    let form = Form::new(parent, "Update Available", 480, true);
    form.text(&format!("DPLocker {} is available. You have {}.", release.version(), crate::VERSION));
    let notes = reading_box(&form.dialog, release.body.trim(), form.dialog.from_dip(Size::new(480, 220)));
    notes.set_accessibility_label("What is new");
    form.column.add(&notes, 1, all(true, false) | SizerFlag::Expand, form.dip(12));
    form.error_line();
    let skip = {
        let (dialog, locker, version) = (form.dialog, locker.clone(), release.version().to_string());
        move || {
            let mut settings = locker.settings();
            settings.skipped_version = version.clone();
            let _ = locker.save_settings(&settings);
            dialog.end_modal(ID_CANCEL);
        }
    };
    let skip = form.button(&form.dialog, "&Skip This Version", ID_ANY as Id, skip);
    let accept = {
        let form = form.clone();
        move || {
            if !updater::CAN_INSTALL {
                open_page(&form.dialog, &release.html_url);
                form.dialog.end_modal(ID_CANCEL);
                return;
            }
            let button = form.dialog.find_window_by_id(ID_OK);
            if let Some(button) = &button {
                button.set_label("Downloading…");
            }
            let release = release.clone();
            form.submit(move || updater::install(&release, portable), move || {
                if let Some(button) = &button {
                    button.set_label("&Update Now");
                }
            });
        }
    };
    let label = if updater::CAN_INSTALL { "&Update Now" } else { "Open &Download Page" };
    let install = form.button(&form.dialog, label, ID_OK, accept);
    let not_now = form.cancel_button("&Not Now");
    form.button_row(&[skip], &[install, not_now]);
    form.run()
}
