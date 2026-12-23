//! The window. Everything here runs on the interface thread; slow work goes through
//! [`in_background`].

pub mod dialogs;
pub mod icons;
pub mod unlock;
pub mod window;

use crate::storage::CATEGORIES;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Mutex;
use wxdragon::prelude::*;

pub const APP_NAME: &str = "DPLocker";
pub const WEBSITE: &str = "https://datalprojects.com";

// ---- Work between threads ----

type Task = Box<dyn FnOnce() + Send>;
static QUEUE: Mutex<VecDeque<Task>> = Mutex::new(VecDeque::new());

/// Runs something on the interface thread, soon. Works from any thread.
pub fn later(task: impl FnOnce() + Send + 'static) {
    QUEUE.lock().unwrap().push_back(Box::new(task));
    wxdragon::call_after(Box::new(run_next));
    wxdragon::app::wake_up_idle();
}

/// Runs one task. The toolkit hands over several callbacks at once, and a task that opens
/// a dialog would hold the rest back until it closes, so the next one is queued first.
fn run_next() {
    let task = {
        let mut queue = QUEUE.lock().unwrap();
        let task = queue.pop_front();
        if !queue.is_empty() {
            wxdragon::call_after(Box::new(run_next));
        }
        task
    };
    if let Some(task) = task {
        task();
    }
}

type Finish = Box<dyn FnOnce(Box<dyn Any + Send>)>;

thread_local! {
    static WAITING: RefCell<HashMap<u64, Finish>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static FORMS: RefCell<Vec<Form>> = const { RefCell::new(Vec::new()) };
}

/// Runs slow work (key derivation, downloads, big files) on another thread and comes back
/// to the interface with the result.
pub fn in_background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let number = NEXT.with(|next| next.replace(next.get() + 1));
    let finish: Finish = Box::new(move |result| done(*result.downcast::<T>().expect("same type on both ends")));
    WAITING.with_borrow_mut(|waiting| waiting.insert(number, finish));
    std::thread::spawn(move || {
        let result: Box<dyn Any + Send> = Box::new(work());
        later(move || {
            let finish = WAITING.with_borrow_mut(|waiting| waiting.remove(&number));
            if let Some(finish) = finish {
                finish(result);
            }
        });
    });
}

/// Runs something once the current event has been dealt with. Interface thread only.
pub fn soon(task: impl FnOnce() + 'static) {
    let number = NEXT.with(|next| next.replace(next.get() + 1));
    WAITING.with_borrow_mut(|waiting| waiting.insert(number, Box::new(|_| task())));
    later(move || {
        let task = WAITING.with_borrow_mut(|waiting| waiting.remove(&number));
        if let Some(task) = task {
            task(Box::new(()));
        }
    });
}

// ---- Dialogs ----

/// A dialog with a column of rows, and the pieces its handlers share.
#[derive(Clone)]
pub struct Form {
    pub dialog: Dialog,
    pub column: BoxSizer,
    error: Rc<Cell<Option<StaticText>>>,
    width: i32,
    #[allow(clippy::type_complexity)]
    buttons: Rc<RefCell<Vec<(String, Rc<dyn Fn()>)>>>,
}

fn all(horizontal: bool, vertical: bool) -> SizerFlag {
    match (horizontal, vertical) {
        (true, true) => SizerFlag::All,
        (true, false) => SizerFlag::Left | SizerFlag::Right,
        _ => SizerFlag::Top | SizerFlag::Bottom,
    }
}

impl Form {
    /// `width` is how wide text runs before it wraps, in unscaled pixels.
    pub fn new(parent: &dyn WxWidget, title: &str, width: i32, resizable: bool) -> Form {
        let mut style = DialogStyle::DefaultDialogStyle;
        if resizable {
            style |= DialogStyle::ResizeBorder;
        }
        // While the main window is hidden, a dialog needs its own taskbar button.
        if !parent.is_shown() {
            style |= DialogStyle::NoParent;
        }
        let dialog = Dialog::builder(parent, title).with_style(style).build();
        if let Some(icon) = icons::program_icon(32) {
            dialog.set_icon(&icon);
        }
        let column = BoxSizer::builder(Orientation::Vertical).build();
        Form { dialog, column, error: Rc::default(), width, buttons: Rc::default() }
    }

    pub fn dip(&self, value: i32) -> i32 {
        self.dialog.from_dip_int(value)
    }

    pub fn text(&self, text: &str) -> StaticText {
        let label = StaticText::builder(&self.dialog).with_label(&plain(text)).build();
        label.wrap(self.dip(self.width));
        self.column.add(&label, 0, SizerFlag::All | SizerFlag::Expand, self.dip(12));
        label
    }

    pub fn grid(&self) -> FlexGridSizer {
        grid(&self.dialog)
    }

    /// Red text that stays hidden until something goes wrong.
    pub fn error_line(&self) {
        let label = StaticText::builder(&self.dialog).with_label("").build();
        label.set_foreground_color(if is_dark() { Colour::rgb(255, 153, 164) } else { Colour::rgb(196, 43, 28) });
        label.show(false);
        self.column.add(&label, 0, all(true, false) | SizerFlag::Expand, self.dip(12));
        self.error.set(Some(label));
    }

    pub fn show_error(&self, text: &str) {
        let Some(label) = self.error.get() else { return };
        label.set_label(&plain(&sentence(text)));
        label.wrap(self.dip(self.width));
        label.show(!text.is_empty());
        self.fit();
    }

    /// Grows the dialog if its content needs more room; never shrinks what the user resized.
    pub fn fit(&self) {
        self.dialog.layout();
        let (best, now) = (self.dialog.get_best_size(), self.dialog.get_size());
        if best.width > now.width || best.height > now.height {
            self.dialog.set_size(Size::new(best.width.max(now.width), best.height.max(now.height)));
        }
        self.dialog.layout();
    }

    /// Adds the button row: `left` buttons at the left edge, then the closing ones in the
    /// order the system expects. The first of `right` is the default.
    pub fn button_row(&self, left: &[Button], right: &[Button]) {
        let row = BoxSizer::builder(Orientation::Horizontal).build();
        for button in left {
            row.add(button, 0, SizerFlag::Right, self.dip(8));
        }
        row.add_stretch_spacer(1);
        // Linux desktops put the main button last, Windows puts it first.
        let mut ordered: Vec<&Button> = right.iter().collect();
        if cfg!(target_os = "linux") {
            ordered.reverse();
        }
        for button in ordered {
            row.add(button, 0, SizerFlag::Left, self.dip(8));
        }
        if let Some(first) = right.first() {
            first.set_default();
        }
        self.column.add_sizer(&row, 0, SizerFlag::All | SizerFlag::Expand, self.dip(12));
    }

    pub fn button(&self, parent: &dyn WxWidget, label: &str, id: Id, clicked: impl Fn() + 'static) -> Button {
        let button = Button::builder(parent).with_id(id).with_label(label).build();
        let clicked: Rc<dyn Fn()> = Rc::new(clicked);
        self.buttons.borrow_mut().push((label.replace('&', ""), clicked.clone()));
        button.on_click(move |event| {
            // Otherwise the toolkit closes the dialog by itself for OK, whatever happened.
            event.event.skip(false);
            clicked();
        });
        button
    }

    /// Cancel or Close: also what Esc and the title bar's X do.
    pub fn cancel_button(&self, label: &str) -> Button {
        let dialog = self.dialog;
        self.button(&self.dialog, label, ID_CANCEL, move || dialog.end_modal(ID_CANCEL))
    }

    pub fn accept(&self) {
        self.dialog.end_modal(ID_OK);
    }

    /// Lays out, shows and destroys the dialog. True means it was accepted.
    pub fn run(self) -> bool {
        self.dialog.set_sizer_and_fit(self.column, true);
        self.dialog.set_min_size(self.dialog.get_size());
        self.dialog.centre();
        FORMS.with_borrow_mut(|forms| forms.push(self.clone()));
        let accepted = self.dialog.show_modal() == ID_OK;
        FORMS.with_borrow_mut(|forms| forms.pop());
        self.dialog.destroy();
        accepted
    }

    /// Runs slow work with the dialog greyed out. An error is shown in place; success
    /// closes the dialog.
    pub fn submit(&self, work: impl FnOnce() -> Result<(), String> + Send + 'static, failed: impl FnOnce() + 'static) {
        self.dialog.enable(false);
        let form = self.clone();
        in_background(work, move |result| {
            form.dialog.enable(true);
            match result {
                Ok(()) => form.accept(),
                Err(message) => {
                    form.show_error(&message);
                    failed();
                }
            }
        });
    }

    #[cfg(feature = "dptest")]
    pub fn error_text(&self) -> String {
        self.error.get().filter(|label| label.is_shown()).map(|label| label.get_label().replace('\n', " ")).unwrap_or_default()
    }

    #[cfg(feature = "dptest")]
    pub fn click(&self, label: &str) -> bool {
        let found = self.buttons.borrow().iter().find(|(name, _)| name == label).map(|(_, clicked)| clicked.clone());
        found.map(|clicked| clicked()).is_some()
    }
}

/// The dialog in front, or None.
pub fn open_form() -> Option<Form> {
    FORMS.with_borrow(|forms| forms.last().cloned())
}

pub fn grid(parent: &impl WxWidget) -> FlexGridSizer {
    let gap = Size::new(parent.from_dip_int(10), parent.from_dip_int(8));
    let grid = FlexGridSizer::builder(0, 2).with_vgap(gap.height).with_hgap(gap.width).build();
    grid.add_growable_col(1, 1);
    grid
}

/// A label with a control after it. The & in the label is its Alt shortcut.
pub fn row(grid: &FlexGridSizer, parent: &impl WxWidget, label: &str, control: &impl WxWidget) {
    let caption = StaticText::builder(parent).with_label(label).build();
    grid.add(&caption, 0, SizerFlag::AlignCenterVertical, 0);
    grid.add(control, 1, SizerFlag::Expand | SizerFlag::AlignCenterVertical, 0);
    control.set_accessibility_label(label.replace('&', "").trim_end_matches(':'));
}

pub fn field(parent: &impl WxWidget, name: &str, value: &str, style: TextCtrlStyle) -> TextCtrl {
    let field = TextCtrl::builder(parent).with_value(value).with_style(style).build();
    field.set_name(name);
    field.set_min_size(Size::new(parent.from_dip_int(240), -1));
    field
}

pub fn password_field(parent: &impl WxWidget, name: &str) -> TextCtrl {
    field(parent, name, "", TextCtrlStyle::Password)
}

pub fn code_field(parent: &impl WxWidget) -> TextCtrl {
    let field = field(parent, "code", "", TextCtrlStyle::Default);
    // Apps show codes as "123 456".
    field.set_max_length(7);
    field
}

/// Text the user can select and copy, without a box around it.
pub fn value_text(parent: &impl WxWidget, text: &str) -> StaticText {
    StaticText::builder(parent).with_label(&plain(text)).build()
}

// ---- Messages ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Error,
    Information,
    /// Asks before something that can't be undone; Cancel is the default button.
    Confirm,
    Retry,
}

#[cfg(feature = "dptest")]
#[allow(clippy::type_complexity)]
pub static ANSWER: Mutex<Option<Box<dyn Fn(Kind, &str) -> bool + Send>>> = Mutex::new(None);

fn message(parent: &dyn WxWidget, kind: Kind, message: &str, detail: &str, action: &str) -> bool {
    #[cfg(feature = "dptest")]
    if let Some(answer) = ANSWER.lock().unwrap().as_ref() {
        return answer(kind, &format!("{message} {detail}"));
    }
    let style = match kind {
        Kind::Error => MessageDialogStyle::OK | MessageDialogStyle::IconError,
        Kind::Information => MessageDialogStyle::OK | MessageDialogStyle::IconInformation,
        Kind::Confirm => MessageDialogStyle::OK | MessageDialogStyle::Cancel | MessageDialogStyle::CancelDefault | MessageDialogStyle::IconWarning,
        Kind::Retry => MessageDialogStyle::OK | MessageDialogStyle::Cancel | MessageDialogStyle::IconInformation,
    };
    let dialog = MessageDialog::builder(parent, &format!("{message}\n\n{detail}"), APP_NAME).with_style(style).build();
    if matches!(kind, Kind::Confirm | Kind::Retry) {
        dialog.set_ok_cancel_labels(action, "Cancel");
    }
    dialog.show_modal() == ID_OK
}

pub fn show_error(parent: &dyn WxWidget, text: &str, detail: &str) {
    message(parent, Kind::Error, text, detail, "");
}

pub fn show_information(parent: &dyn WxWidget, text: &str, detail: &str) {
    message(parent, Kind::Information, text, detail, "");
}

pub fn confirm(parent: &dyn WxWidget, text: &str, detail: &str, action: &str) -> bool {
    message(parent, Kind::Confirm, text, detail, action)
}

pub fn retry(parent: &dyn WxWidget, text: &str, detail: &str, action: &str) -> bool {
    message(parent, Kind::Retry, text, detail, action)
}

// ---- Wording ----

pub fn is_dark() -> bool {
    let window = SystemSettings::get_colour(SystemColour::Window);
    u32::from(window.r) + u32::from(window.g) + u32::from(window.b) < 384
}

/// Labels treat & as a shortcut mark, so names that contain one need it doubled.
pub fn plain(text: &str) -> String {
    text.replace('&', "&&")
}

/// Problems are short lowercase phrases in the code; on screen they are sentences.
pub fn sentence(text: &str) -> String {
    let mut characters = text.chars();
    let Some(first) = characters.next() else { return String::new() };
    let mut result: String = first.to_uppercase().chain(characters).collect();
    if !result.ends_with(['.', '!', '?']) {
        result.push('.');
    }
    result
}

pub fn count_files(count: usize) -> String {
    if count == 1 {
        "1 file".into()
    } else {
        format!("{count} files")
    }
}

pub fn format_size(size: u64) -> String {
    let (mut value, mut unit) = (size as f64, 0);
    let units = ["bytes", "KB", "MB", "GB", "TB"];
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 10.0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// PDF dates look like D:20261110172935+08'00'; the others use ISO 8601.
pub fn format_metadata_date(value: &str) -> String {
    use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
    let local = |time: NaiveDateTime| Local.from_local_datetime(&time).earliest().map(|time| time.timestamp_millis());
    let pdf = value.strip_prefix("D:").and_then(|digits| digits.get(..12)).and_then(|digits| NaiveDateTime::parse_from_str(digits, "%Y%m%d%H%M").ok());
    let milliseconds = pdf
        .and_then(local)
        .or_else(|| DateTime::parse_from_rfc3339(value).ok().map(|time| time.timestamp_millis()))
        .or_else(|| NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").ok().and_then(local))
        .or_else(|| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok().and_then(|day| day.and_hms_opt(0, 0, 0)).and_then(local));
    milliseconds.map_or_else(|| value.to_string(), crate::platform::format_time)
}

/// The file types the locker takes, for the Open dialog.
fn file_filter() -> String {
    let own = |extensions: &[&str]| extensions.iter().map(|extension| format!("*.{extension}")).collect::<Vec<_>>().join(";");
    let every: Vec<String> = CATEGORIES.iter().map(|category| own(category.extensions)).collect();
    let every = every.join(";");
    let mut filter = format!("All accepted files|{every}");
    for category in &CATEGORIES {
        filter += &format!("|{} ({1})|{1}", category.folder, own(category.extensions));
    }
    filter
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wording() {
        assert_eq!(sentence("file not found"), "File not found.");
        assert_eq!(sentence("ñ?"), "Ñ?");
        assert_eq!(format_size(0), "0 bytes");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(12 * 1024 * 1024), "12 MB");
        assert!(format_metadata_date("D:20261110172935+08'00'").contains("2026"));
        assert_eq!(format_metadata_date("last week"), "last week");
        assert!(file_filter().starts_with("All accepted files|*.pdf;*.doc;"));
    }
}
