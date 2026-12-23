//! What is shown before the locker opens: picking a drive, first-time setup, unlocking.

use super::*;
use crate::auth::{self, State, MIN_PASSWORD};
use crate::locker::{Locker, Welcome};
use crate::{storage, totp};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Locked files only ever live on a USB drive. Portable: the drive the program is on.
/// Installed: a plugged-in drive, picked by the user if there are several.
pub fn choose_locker(parent: &dyn WxWidget, program_folder: &Path) -> Option<Arc<Locker>> {
    if storage::is_removable(program_folder) {
        return open_drive(parent, program_folder);
    }
    loop {
        let drives = storage::drives();
        if !drives.is_empty() {
            return match storage::preferred(&drives) {
                Some(drive) => open_drive(parent, &drive.path),
                None => pick_drive(parent),
            };
        }
        let detail = "DPLocker keeps your files only on a USB drive, never on this computer. Plug in your USB flash drive, then choose Try Again.";
        if !retry(parent, "Plug in your USB drive", detail, "Try Again") {
            return None;
        }
    }
}

fn open_drive(parent: &dyn WxWidget, path: &Path) -> Option<Arc<Locker>> {
    match Locker::on_drive(path) {
        Ok(locker) => Some(Arc::new(locker)),
        Err(error) => {
            show_error(parent, "DPLocker couldn’t open its folder on this drive.", &sentence(&error.to_string()));
            None
        }
    }
}

fn pick_drive(parent: &dyn WxWidget) -> Option<Arc<Locker>> {
    let form = Form::new(parent, "Choose USB Drive", 460, true);
    form.text("DPLocker keeps your files only on a USB drive, never on this computer. Choose the drive to open.");
    let list = ListCtrl::builder(&form.dialog)
        .with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel)
        .with_size(form.dialog.from_dip(Size::new(460, 170)))
        .build();
    list.set_name("driveList");
    list.set_accessibility_label("USB drives");
    list.set_image_list(icons::image_list(&list, 20, &[icons::icon(icons::Icon::Drive, 20)]), image_list_type::SMALL);
    for (column, (title, width)) in [("Drive", 200), ("Locker", 110), ("Free space", 140)].into_iter().enumerate() {
        list.insert_column(column as i64, title, ListColumnFormat::Left, form.dip(width));
    }
    form.column.add(&list, 1, all(true, false) | SizerFlag::Expand, form.dip(12));
    form.error_line();

    let drives = Rc::new(RefCell::new(Vec::new()));
    let chosen: Rc<RefCell<Option<Arc<Locker>>>> = Rc::default();
    let accept = {
        let (form, drives, chosen) = (form.clone(), drives.clone(), chosen.clone());
        move || {
            let selected = usize::try_from(list.get_first_selected_item()).ok();
            let path = selected.and_then(|row| drives.borrow().get(row).map(|drive: &storage::Drive| drive.path.clone()));
            match path.map(|path| Locker::on_drive(&path)) {
                Some(Ok(locker)) => {
                    *chosen.borrow_mut() = Some(Arc::new(locker));
                    form.accept();
                }
                Some(Err(error)) => form.show_error(&format!("couldn’t open this drive: {error}")),
                None => form.show_error("Choose a drive first."),
            }
        }
    };
    let open = form.button(&form.dialog, "&Open", ID_OK, accept.clone());
    let fill = move || {
        *drives.borrow_mut() = storage::drives();
        list.delete_all_items();
        for (row, drive) in drives.borrow().iter().enumerate() {
            list.insert_item(row as i64, &drive.title(), Some(0));
            list.set_item_text_by_column(row as i64, 1, if drive.has_locker { "Has a locker" } else { "None yet" });
            list.set_item_text_by_column(row as i64, 2, &format!("{} of {}", format_size(drive.free), format_size(drive.total)));
        }
        list.set_item_state(0, ListItemState::Selected | ListItemState::Focused, ListItemState::Selected | ListItemState::Focused);
        open.enable(!drives.borrow().is_empty());
    };
    fill();
    let refresh = form.button(&form.dialog, "&Refresh", ID_ANY as Id, fill);
    list.on_item_activated(move |_| accept());
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[refresh], &[open, cancel]);
    list.set_focus();
    if form.run() {
        chosen.take()
    } else {
        None
    }
}

/// Shows setup or unlock, whichever this locker needs. None means the user backed out.
pub fn unlock(parent: &dyn WxWidget, locker: &Arc<Locker>) -> Option<Welcome> {
    match locker.state() {
        State::Ready { .. } => show_unlock(parent, locker),
        State::New => show_setup(parent, locker),
        State::Damaged => {
            show_error(
                parent,
                "This locker can’t be opened.",
                "There are locked files on this drive, but the key file “auth.json” in the “DPLocker Data” folder is missing or damaged. If you have a copy of that folder, put it back. DPLocker left everything as it was.",
            );
            None
        }
    }
}

fn show_unlock(parent: &dyn WxWidget, locker: &Arc<Locker>) -> Option<Welcome> {
    let form = Form::new(parent, "Unlock DPLocker", 320, false);
    let header = BoxSizer::builder(Orientation::Horizontal).build();
    let picture = icons::program_icon(form.dip(48)).map(|icon| StaticBitmap::builder(&form.dialog).with_bitmap(Some(icon)).build());
    if let Some(picture) = picture {
        header.add(&picture, 0, SizerFlag::Right, form.dip(12));
    }
    let text = format!("Enter your password and the code from your authenticator app to open the locker on {}.", locker.title());
    let label = StaticText::builder(&form.dialog).with_label(&plain(&text)).build();
    label.wrap(form.dip(320));
    header.add(&label, 1, SizerFlag::AlignCenterVertical, 0);
    form.column.add_sizer(&header, 0, SizerFlag::All | SizerFlag::Expand, form.dip(12));
    let grid = form.grid();
    let (password, code) = (password_field(&form.dialog, "password"), code_field(&form.dialog));
    row(&grid, &form.dialog, "&Password:", &password);
    row(&grid, &form.dialog, "&Authenticator code:", &code);
    form.column.add_sizer(&grid, 0, SizerFlag::All | SizerFlag::Expand, form.dip(12));
    if locker.state() == (State::Ready { old: true }) {
        form.text("This locker was made by DPLocker 1. Unlocking it moves its key to stronger protection. After that, it opens only in DPLocker 2 or newer. Your files, password and authenticator stay the same.");
    }
    form.error_line();
    let welcome: Arc<OnceLock<Welcome>> = Arc::default();
    let accept = {
        let (form, locker, welcome) = (form.clone(), locker.clone(), welcome.clone());
        move || {
            let (typed, digits) = (zeroize::Zeroizing::new(password.get_value()), code.get_value());
            let (locker, welcome) = (locker.clone(), welcome.clone());
            let work = move || {
                let result = locker.unlock(&typed, &digits)?;
                let _ = welcome.set(result);
                Ok(())
            };
            form.submit(work, move || {
                code.set_value("");
                code.set_focus();
            });
        }
    };
    let unlock = form.button(&form.dialog, "&Unlock", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[unlock, cancel]);
    password.set_focus();
    form.run();
    welcome.get().copied()
}

/// Puts the QR code and the typed key into `column`, and keeps both in step with the
/// account name. Returns the new authenticator secret.
pub fn link_section(form: &Form, parent: &impl WxWidget, column: &impl AddTo, account: TextCtrl) -> String {
    let secret = totp::new_secret();
    let size = form.dip(200);
    let draw = {
        let secret = secret.clone();
        move || icons::qr_code(&totp::link_address(&secret, account.get_value().trim()), size)
    };
    let picture = StaticBitmap::builder(parent).with_bitmap(draw()).with_size(Size::new(size, size)).build();
    picture.set_scale_mode(ScaleMode::None);
    picture.set_accessibility_label("QR code for your authenticator app");
    column.put(&picture, SizerFlag::AlignCenterHorizontal | SizerFlag::All, form.dip(8));
    let label = StaticText::builder(parent).with_label("Can’t scan? Type this &key instead:").build();
    column.put(&label, all(true, false), form.dip(8));
    let key = field(parent, "linkKey", &auth::wrap_text(&secret), TextCtrlStyle::ReadOnly);
    key.set_min_size(Size::new(form.dip(300), -1));
    key.set_accessibility_label("Key for your authenticator app");
    column.put(&key, SizerFlag::Expand | SizerFlag::All, form.dip(8));
    account.on_text_changed(move |_| {
        if let Some(bitmap) = draw() {
            picture.set_bitmap(&bitmap);
        }
    });
    secret
}

/// Both sizer types the QR section goes into.
pub trait AddTo {
    fn put(&self, window: &impl WxWidget, flags: SizerFlag, border: i32);
}

impl AddTo for BoxSizer {
    fn put(&self, window: &impl WxWidget, flags: SizerFlag, border: i32) {
        self.add(window, 0, flags, border);
    }
}

impl AddTo for StaticBoxSizer {
    fn put(&self, window: &impl WxWidget, flags: SizerFlag, border: i32) {
        self.add(window, 0, flags, border);
    }
}

pub fn account_field(parent: &impl WxWidget) -> TextCtrl {
    let field = field(parent, "account", "USB Drive", TextCtrlStyle::Default);
    field.set_max_length(40);
    field
}

fn show_setup(parent: &dyn WxWidget, locker: &Arc<Locker>) -> Option<Welcome> {
    let form = Form::new(parent, "Set Up DPLocker", 700, false);
    form.text(&format!(
        "Set a password and link an authenticator app. You need both every time you open the locker on {}.",
        locker.title()
    ));
    let columns = BoxSizer::builder(Orientation::Horizontal).build();
    let left_box = StaticBox::builder(&form.dialog).with_label("1. Scan with your authenticator app").build();
    let right_box = StaticBox::builder(&form.dialog).with_label("2. Choose a password and confirm the code").build();
    let left = StaticBoxSizerBuilder::new_with_box(&left_box, Orientation::Vertical).build();
    let right = StaticBoxSizerBuilder::new_with_box(&right_box, Orientation::Vertical).build();
    let account = account_field(&right_box);
    let secret = link_section(&form, &left_box, &left, account);
    let grid = super::grid(&form.dialog);
    let (password, repeat, code) = (password_field(&right_box, "password"), password_field(&right_box, "repeat"), code_field(&right_box));
    row(&grid, &right_box, "&Name in authenticator:", &account);
    row(&grid, &right_box, "&Password:", &password);
    row(&grid, &right_box, "&Repeat password:", &repeat);
    row(&grid, &right_box, "Authenticator &code:", &code);
    right.add_sizer(&grid, 0, SizerFlag::All | SizerFlag::Expand, form.dip(8));
    let hint = format!("Use {MIN_PASSWORD} characters or more. A few random words are strong and easy to remember.");
    let warning = "There is no password recovery. If you lose your password or your authenticator, nobody can open the files again. Write the password down somewhere safe and keep a second copy of important files.";
    for text in [hint.as_str(), warning] {
        let label = StaticText::builder(&right_box).with_label(text).build();
        label.wrap(form.dip(380));
        right.add(&label, 0, SizerFlag::All | SizerFlag::Expand, form.dip(8));
    }
    columns.add_sizer(&left, 0, SizerFlag::Right | SizerFlag::Expand, form.dip(12));
    columns.add_sizer(&right, 1, SizerFlag::Expand, 0);
    form.column.add_sizer(&columns, 1, all(true, false) | SizerFlag::Expand, form.dip(12));
    form.error_line();
    let accept = {
        let (form, locker) = (form.clone(), locker.clone());
        move || {
            if password.get_value() != repeat.get_value() {
                form.show_error("The two passwords don’t match. Type them again.");
                repeat.set_focus();
                return;
            }
            let (typed, digits, name) = (zeroize::Zeroizing::new(password.get_value()), code.get_value(), account.get_value());
            let (locker, secret) = (locker.clone(), secret.clone());
            form.submit(move || locker.set_up(&typed, &digits, name.trim(), &secret), move || {
                code.select_all();
                code.set_focus();
            });
        }
    };
    let create = form.button(&form.dialog, "Create &Locker", ID_OK, accept);
    let cancel = form.cancel_button("Cancel");
    form.button_row(&[], &[create, cancel]);
    password.set_focus();
    form.run().then_some(Welcome { upgraded: false, short_password: false })
}
