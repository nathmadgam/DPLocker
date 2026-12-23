//! The main window: menus, toolbar, folder list, file list and status bar.

use super::icons::Icon;
use super::*;
use crate::locker::{Locker, Welcome};
use crate::storage::{self, MAX_FILE_MB};
use crate::vault::Entry;
use crate::{copies, files, metadata, platform, updater};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as Memory};
use std::sync::Arc;
use std::time::Duration;
use wxdragon::event::{MenuEvents, TextEvents, WindowEvents};

pub const ALL: &str = "All Files";
pub const RECENT: &str = "Recent";
pub const TRASH: &str = "Trash";
const RECENT_COUNT: usize = 10;

/// What a menu entry, toolbar button or shortcut does.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(i32)]
pub enum Command {
    Add = 6100,
    Open,
    Export,
    Properties,
    Lock,
    Exit,
    Rename,
    Trash,
    Restore,
    Delete,
    SelectAll,
    Find,
    Details,
    LargeIcons,
    SortName,
    SortType,
    SortLocation,
    SortAdded,
    SortSize,
    Toolbar,
    Refresh,
    CleanMetadata,
    DriveSpace,
    ChangePassword,
    Relink,
    Settings,
    Updates,
    Website,
    Licenses,
    About,
}

const EVERY_COMMAND: [Command; 30] = {
    use Command::*;
    [
        Add, Open, Export, Properties, Lock, Exit, Rename, Trash, Restore, Delete, SelectAll, Find, Details, LargeIcons, SortName,
        SortType, SortLocation, SortAdded, SortSize, Toolbar, Refresh, CleanMetadata, DriveSpace, ChangePassword, Relink, Settings,
        Updates, Website, Licenses, About,
    ]
};

impl Command {
    fn from_id(id: i32) -> Option<Command> {
        EVERY_COMMAND.into_iter().find(|command| *command as i32 == id)
    }

    /// Menu text with its shortcut, and the hint in the status bar.
    fn text(self) -> (&'static str, &'static str) {
        match self {
            Command::Add => ("&Add Files…\tCtrl+O", "Encrypt files and add them to the locker"),
            Command::Open => ("&Open", "Open a temporary copy in its usual program"),
            Command::Export => ("&Export…\tCtrl+E", "Save a decrypted copy outside the locker"),
            Command::Properties => ("&Properties\tAlt+Enter", "See details and edit metadata"),
            Command::Lock => ("&Lock\tCtrl+L", "Close the locker and ask for the password again"),
            Command::Exit => ("E&xit\tCtrl+Q", "Lock the files and close DPLocker"),
            Command::Rename => ("Rena&me…\tF2", "Give the selected file a new name"),
            Command::Trash => ("Move to &Trash\tDel", "Move the selected files to Trash"),
            Command::Restore => ("&Restore\tCtrl+R", "Move the selected files out of Trash"),
            Command::Delete => ("&Delete Permanently…\tShift+Del", "Delete the selected files from the drive for good"),
            Command::SelectAll => ("Select &All\tCtrl+A", "Select every file in the list"),
            Command::Find => ("&Find\tCtrl+F", "Search file names"),
            Command::Details => ("&Details\tCtrl+1", "Show files as a list with columns"),
            Command::LargeIcons => ("Large &Icons\tCtrl+2", "Show files as icons"),
            Command::SortName => ("&Name", "Sort by name"),
            Command::SortType => ("&Type", "Sort by type"),
            Command::SortLocation => ("&Location", "Sort by location"),
            Command::SortAdded => ("&Date Added", "Sort by the date a file was added"),
            Command::SortSize => ("&Size", "Sort by size"),
            Command::Toolbar => ("&Toolbar", "Show or hide the toolbar"),
            Command::Refresh => ("&Refresh\tF5", "Read the file list and drive space again"),
            Command::CleanMetadata => ("Remove &Metadata…", "Remove author, company and edit history from the selected files"),
            Command::DriveSpace => ("&Drive Space…", "See how much space each type of file uses"),
            Command::ChangePassword => ("Change &Password…", "Set a new password for this locker"),
            Command::Relink => ("Link New &Authenticator…", "Switch to a new phone or authenticator app"),
            Command::Settings => ("&Settings…\tCtrl+,", "Metadata, updates and reminders"),
            Command::Updates => ("Check for &Updates…", "Look for a newer version on GitHub"),
            Command::Website => ("DATAL Projects &Website", "Open datalprojects.com in your browser"),
            Command::Licenses => ("&Licenses…", "DPLocker’s license and those of the software it uses"),
            Command::About => ("&About DPLocker", "Version, website and developer"),
        }
    }
}

/// None is a separator.
fn menu(items: &[Option<Command>]) -> Menu {
    let menu = Menu::builder().build();
    for item in items {
        match item {
            Some(command) => {
                let (text, hint) = command.text();
                let kind = match command {
                    Command::Details | Command::LargeIcons => ItemKind::Radio,
                    Command::Toolbar => ItemKind::Check,
                    _ => ItemKind::Normal,
                };
                menu.append(*command as i32, text, hint, kind);
            }
            None => menu.append_separator(),
        }
    }
    menu
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Column {
    Name,
    Type,
    Location,
    Added,
    Size,
}

const COLUMNS: [(Column, &str, i32); 5] = [
    (Column::Name, "Name", 260),
    (Column::Type, "Type", 110),
    (Column::Location, "Location", 190),
    (Column::Added, "Date added", 140),
    (Column::Size, "Size", 80),
];

fn type_label(category: &str) -> &'static str {
    storage::CATEGORIES.iter().find(|item| item.folder == category).map_or("File", |item| item.label)
}

fn compare(column: Column, a: &Entry, b: &Entry) -> Ordering {
    let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
    match column {
        Column::Name => by_name(),
        Column::Type => type_label(&a.category).cmp(type_label(&b.category)).then_with(by_name),
        Column::Location => (&a.category, &a.month).cmp(&(&b.category, &b.month)).then_with(by_name),
        Column::Added => a.modified.cmp(&b.modified).then_with(by_name),
        Column::Size => a.size.cmp(&b.size).then_with(by_name),
    }
}

#[derive(Default)]
struct Files {
    current: Vec<Entry>,
    trash: Vec<Entry>,
    /// What the list shows now, in the same order as its rows.
    shown: Vec<Entry>,
}

pub struct Main {
    pub frame: Frame,
    pub locker: Arc<Locker>,
    menu_bar: MenuBar,
    tool_bar: Option<ToolBar>,
    status_bar: StatusBar,
    pub folders: ListCtrl,
    heading: StaticText,
    pub search: SearchCtrl,
    pub reminder: Panel,
    pub details: ListCtrl,
    pub icons: ListCtrl,
    pub empty: Panel,
    pub empty_text: StaticText,
    left: Panel,
    right: Panel,
    portable: bool,
    files: RefCell<Files>,
    sort: Cell<(Column, bool)>,
    icon_view: Cell<bool>,
    busy: Cell<bool>,
    filling: Cell<bool>,
    update_queued: Cell<bool>,
    status_number: Cell<u64>,
    quitting: Cell<bool>,
    last_folder: RefCell<Option<PathBuf>>,
}

thread_local! {
    static MAIN: RefCell<Option<Rc<Main>>> = const { RefCell::new(None) };
}

/// The main window, once a locker has been opened.
pub fn main_window() -> Option<Rc<Main>> {
    MAIN.with_borrow(|main| main.clone())
}

fn with_main(work: impl FnOnce(&Rc<Main>)) {
    if let Some(main) = main_window() {
        work(&main);
    }
}

/// Runs something on the main window after a while.
fn after(delay: Duration, work: impl FnOnce(&Rc<Main>) + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        later(move || with_main(work));
    });
}

fn empty_frame() -> Frame {
    let frame = Frame::builder().with_title(APP_NAME).build();
    if let Some(icon) = icons::program_icon(frame.from_dip_int(32)) {
        frame.set_icon(&icon);
    }
    frame
}

/// Everything from the start of the program to the first look at the files.
pub fn start(program_folder: PathBuf) {
    // Dialogs shown before the main window need a parent, so an empty frame stands in.
    let frame = empty_frame();
    wxdragon::app::set_top_window(&frame);
    soon(move || {
        std::thread::spawn(|| {
            copies::remove_leftovers();
            loop {
                std::thread::sleep(Duration::from_secs(20));
                copies::remove_old();
            }
        });
        let opened = unlock::choose_locker(&frame, &program_folder).and_then(|locker| {
            let welcome = unlock::unlock(&frame, &locker)?;
            Some((locker, welcome))
        });
        match opened {
            Some((locker, welcome)) => {
                let main = Main::build(frame, locker, storage::is_removable(&program_folder));
                MAIN.set(Some(main.clone()));
                main.show(welcome);
            }
            None => frame.destroy(),
        }
    });
}

/// Shows the window for a locker that is already open, without asking for a password.
#[cfg(feature = "dptest")]
pub fn show_for_test(locker: Arc<Locker>) {
    if let Some(old) = MAIN.take() {
        old.quitting.set(true);
        old.frame.destroy();
    }
    let main = Main::build(empty_frame(), locker, true);
    MAIN.set(Some(main.clone()));
    main.show(Welcome { upgraded: false, short_password: false });
}

impl Main {
    fn build(frame: Frame, locker: Arc<Locker>, portable: bool) -> Rc<Main> {
        use Command::*;
        let dip = |value| frame.from_dip_int(value);
        frame.set_title(&format!("{} - {APP_NAME}", locker.title()));

        let view = menu(&[Some(Details), Some(LargeIcons), None]);
        let sort = menu(&[Some(SortName), Some(SortType), Some(SortLocation), Some(SortAdded), Some(SortSize)]);
        view.append_submenu(sort, "&Sort By", "Choose the order of the file list");
        view.append_separator();
        for command in [Toolbar, Refresh] {
            let kind = if command == Toolbar { ItemKind::Check } else { ItemKind::Normal };
            view.append(command as i32, command.text().0, command.text().1, kind);
        }
        let menu_bar = MenuBar::builder()
            .append(menu(&[Some(Add), Some(Open), Some(Export), None, Some(Properties), None, Some(Lock), Some(Exit)]), "&File")
            .append(menu(&[Some(Rename), Some(Trash), Some(Restore), Some(Delete), None, Some(SelectAll), Some(Find)]), "&Edit")
            .append(view, "&View")
            .append(
                menu(&[Some(CleanMetadata), Some(DriveSpace), None, Some(ChangePassword), Some(Relink), None, Some(Settings)]),
                "&Tools",
            )
            .append(menu(&[Some(Updates), Some(Website), None, Some(Licenses), Some(About)]), "&Help")
            .build();
        frame.set_menu_bar(menu_bar);
        let menu_bar = frame.get_menu_bar().expect("just set");
        menu_bar.check_item(Toolbar as i32, true);

        let tool_bar = Self::build_tool_bar(&frame);
        let status_bar = StatusBar::builder(&frame).with_fields_count(3).with_status_widths(vec![-1, dip(190), dip(190)]).build();
        frame.set_existing_status_bar(Some(&status_bar));

        let splitter = SplitterWindow::builder(&frame).with_style(SplitterWindowStyle::LiveUpdate | SplitterWindowStyle::ThinSash).build();
        splitter.set_minimum_pane_size(dip(150));
        let left = Panel::builder(&splitter).build();
        let right = Panel::builder(&splitter).build();

        let folders = ListCtrl::builder(&left)
            .with_style(ListCtrlStyle::Report | ListCtrlStyle::SingleSel | ListCtrlStyle::NoHeader)
            .build();
        folders.set_name("folders");
        folders.set_accessibility_label("Folders");
        folders.insert_column(0, "Folder", ListColumnFormat::Left, dip(180));
        let bundles: Vec<BitmapBundle> = Self::folder_names().map(|name| icons::folder(name, 20)).collect();
        folders.set_image_list(icons::image_list(&folders, 20, &bundles), image_list_type::SMALL);
        for (row, name) in Self::folder_names().enumerate() {
            folders.insert_item(row as i64, name, Some(row as i32));
        }
        let left_sizer = BoxSizer::builder(Orientation::Vertical).build();
        left_sizer.add(&folders, 1, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Top | SizerFlag::Bottom, dip(6));
        left.set_sizer(left_sizer, true);

        let column = BoxSizer::builder(Orientation::Vertical).build();
        let top = BoxSizer::builder(Orientation::Horizontal).build();
        let heading = StaticText::builder(&right).with_label(ALL).build();
        if let Some(mut font) = heading.get_font() {
            font.set_point_size(font.get_point_size() + 2);
            font.make_bold();
            heading.set_font(&font);
        }
        let search = SearchCtrl::builder(&right).with_size(frame.from_dip(Size::new(220, -1))).build();
        search.set_name("search");
        search.set_accessibility_label("Search files");
        top.add(&heading, 1, SizerFlag::AlignCenterVertical, 0);
        top.add(&search, 0, SizerFlag::AlignCenterVertical, 0);
        column.add_sizer(&top, 0, SizerFlag::Expand | SizerFlag::All, dip(6));

        let reminder = Self::build_reminder(&right);
        column.add(&reminder, 0, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom, dip(6));

        let details = ListCtrl::builder(&right).with_style(ListCtrlStyle::Report).build();
        details.set_name("details");
        for (position, (kind, title, width)) in COLUMNS.into_iter().enumerate() {
            let format = if kind == Column::Size { ListColumnFormat::Right } else { ListColumnFormat::Left };
            details.insert_column(position as i64, title, format, dip(width));
        }
        let icons = ListCtrl::builder(&right).with_style(ListCtrlStyle::Icon | ListCtrlStyle::AutoArrange).build();
        icons.set_name("icons");
        for (list, size, kind) in [(&details, 20, image_list_type::SMALL), (&icons, 56, image_list_type::NORMAL)] {
            let bundles: Vec<BitmapBundle> = CATEGORIES.iter().map(|category| icons::document(category.folder, size)).collect();
            list.set_image_list(icons::image_list(list, size, &bundles), kind);
            list.set_accessibility_label("Files");
            column.add(list, 1, SizerFlag::Expand | SizerFlag::Left | SizerFlag::Right | SizerFlag::Bottom, dip(6));
        }

        let empty = Panel::builder(&right).build();
        let empty_text = StaticText::builder(&empty).with_label("").with_style(StaticTextStyle::AlignCenterHorizontal).build();
        empty_text.set_name("emptyText");
        let empty_sizer = BoxSizer::builder(Orientation::Vertical).build();
        empty_sizer.add_stretch_spacer(2);
        empty_sizer.add(&empty_text, 0, SizerFlag::Expand | SizerFlag::All, dip(24));
        empty_sizer.add_stretch_spacer(3);
        empty.set_sizer(empty_sizer, true);
        column.add(&empty, 1, SizerFlag::Expand, 0);
        right.set_sizer(column, true);
        splitter.split_vertically(&left, &right, dip(200));

        let main = Rc::new(Main {
            frame,
            locker,
            menu_bar,
            tool_bar,
            status_bar,
            folders,
            heading,
            search,
            reminder,
            details,
            icons,
            empty,
            empty_text,
            left,
            right,
            portable,
            files: RefCell::default(),
            sort: Cell::new((Column::Added, false)),
            icon_view: Cell::new(false),
            busy: Cell::new(false),
            filling: Cell::new(false),
            update_queued: Cell::new(false),
            status_number: Cell::new(0),
            quitting: Cell::new(false),
            last_folder: RefCell::new(None),
        });
        main.connect();
        frame.set_min_size(frame.from_dip(Size::new(640, 400)));
        frame.set_size(frame.from_dip(Size::new(980, 620)));
        frame.center_on_screen();
        main
    }

    fn build_tool_bar(frame: &Frame) -> Option<ToolBar> {
        // Icons with their names beside them.
        const TEXT_BESIDE_ICON: i64 = 0x0100 | 0x0800;
        let style = ToolBarStyle::Default | ToolBarStyle::Flat | ToolBarStyle::from_bits_retain(TEXT_BESIDE_ICON);
        let bar = frame.create_tool_bar(Some(style), ID_ANY as Id)?;
        let groups: [&[(Command, &str, Icon)]; 3] = [
            &[(Command::Add, "Add", Icon::Add), (Command::Open, "Open", Icon::Open), (Command::Export, "Export", Icon::Export)],
            &[
                (Command::Properties, "Properties", Icon::Properties),
                (Command::Trash, "Trash", Icon::Trash),
                (Command::Restore, "Restore", Icon::Restore),
                (Command::Delete, "Delete", Icon::Delete),
            ],
            &[(Command::Lock, "Lock", Icon::Lock)],
        ];
        for (position, group) in groups.into_iter().enumerate() {
            if position > 0 {
                bar.add_separator();
            }
            for (command, label, icon) in group {
                bar.add_tool_bundle(*command as i32, label, &icons::icon(*icon, 20), command.text().1);
            }
        }
        bar.realize();
        Some(bar)
    }

    fn build_reminder(parent: &Panel) -> Panel {
        let panel = Panel::builder(parent).with_style(PanelStyle::BorderTheme | PanelStyle::TabTraversal).build();
        panel.set_name("reminder");
        let row = BoxSizer::builder(Orientation::Horizontal).build();
        let border = panel.from_dip_int(8);
        let sign = StaticBitmap::builder(&panel).with_bitmap_bundle(Some(icons::icon(Icon::Warning, 20))).build();
        let text = StaticText::builder(&panel)
            .with_label("Keep a second copy of important files, and eject the drive before you unplug it.\nA forgotten password or lost authenticator can’t be recovered.")
            .build();
        let hide = Button::builder(&panel).with_label("&Hide").build();
        hide.on_click(|_| {
            with_main(|main| {
                let mut settings = main.locker.settings();
                settings.warning_dismissed = true;
                let _ = main.locker.save_settings(&settings);
                main.apply_settings();
            })
        });
        row.add(&sign, 0, SizerFlag::AlignCenterVertical | SizerFlag::All, border);
        row.add(&text, 1, SizerFlag::AlignCenterVertical | SizerFlag::Top | SizerFlag::Bottom, border);
        row.add(&hide, 0, SizerFlag::AlignCenterVertical | SizerFlag::All, border);
        panel.set_sizer(row, true);
        panel
    }

    fn connect(&self) {
        self.frame.on_menu_selected(|event| {
            if let Some(command) = Command::from_id(event.event().get_id()) {
                with_main(|main| main.run(command));
            }
        });
        self.frame.on_close(|event| {
            with_main(|main| {
                if main.quitting.get() {
                    event.skip(true);
                    return;
                }
                if let WindowEventData::General(event) = &event {
                    if event.can_veto() {
                        event.veto();
                    }
                }
                event.skip(false);
                later(|| with_main(|main| main.quit()));
            })
        });
        self.folders.on_item_selected(|_| {
            with_main(|main| {
                if !main.filling.get() {
                    main.fill_list();
                }
            })
        });
        self.left.on_size(|event| {
            event.skip(true);
            with_main(|main| main.fit_folders());
        });
        self.search.on_text_updated(|_| {
            with_main(|main| {
                main.search.show_cancel_button(!main.search.get_value().is_empty());
                main.fill_list();
            })
        });
        self.search.on_cancel_button_clicked(|_| with_main(|main| main.search.set_value("")));
        self.free_text_keys_while_searching();
        for list in [&self.details, &self.icons] {
            list.on_item_activated(|_| with_main(|main| main.run(Command::Open)));
            list.on_item_selected(|_| with_main(|main| main.selection_changed()));
            list.on_item_deselected(|_| with_main(|main| main.selection_changed()));
        }
        self.details.on_column_click(|event| {
            let column = event.get_column().and_then(|column| COLUMNS.get(column as usize));
            if let Some((column, ..)) = column {
                with_main(|main| main.sort_by(*column));
            }
        });
        // Waits until the click that asked for the menu has finished selecting.
        self.right.on_context_menu(|_| later(|| with_main(|main| main.context_menu())));
        self.right.on_size(|event| {
            event.skip(true);
            // After the list itself has its new size.
            soon(|| with_main(|main| main.fit_columns()));
        });
        self.empty.on_size(|event| {
            event.skip(true);
            with_main(|main| main.wrap_empty_text());
        });
        FileDropTarget::builder(&self.frame)
            .with_on_drop_files(|paths, _, _| {
                let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
                // Lets the program the files came from finish its side of the drag first.
                later(move || with_main(|main| main.add_files(paths)));
                true
            })
            .build();
    }

    /// Del and Ctrl+A belong to the text while the search box is being typed in, so the
    /// menu gives those keys up for as long.
    fn free_text_keys_while_searching(&self) {
        let set = |on: bool| {
            with_main(|main| {
                for command in [Command::Trash, Command::Delete, Command::SelectAll] {
                    let text = command.text().0;
                    let label = if on { text } else { text.split('\t').next().unwrap_or(text) };
                    if let Some(item) = main.menu_bar.find_item(command as i32) {
                        item.set_label(label);
                    }
                }
            })
        };
        let (gained, lost) = (
            move |event: WindowEventData| {
                event.skip(true);
                set(false);
            },
            move |event: WindowEventData| {
                event.skip(true);
                set(true);
            },
        );
        // On Windows the box is a frame around a text field, and that has the focus.
        match self.search_text() {
            Some(text) => {
                text.on_set_focus(gained);
                text.on_kill_focus(lost);
            }
            None => {
                self.search.on_set_focus(gained);
                self.search.on_kill_focus(lost);
            }
        }
    }

    fn search_text(&self) -> Option<TextCtrl> {
        self.search.find_window_by_name("text")?.as_widget::<TextCtrl>()
    }

    // ---- Showing, locking and leaving ----

    fn show(self: &Rc<Self>, welcome: Welcome) {
        let settings = self.locker.settings();
        self.filling.set(true);
        self.select_folder(ALL);
        self.filling.set(false);
        self.icon_view.set(settings.view == "icons");
        self.refresh();
        self.apply_settings();
        self.frame.show(true);
        self.frame.raise();
        self.list().set_focus();
        if welcome.upgraded {
            show_information(
                &self.frame,
                "This locker now has stronger protection.",
                "From now on it opens only in DPLocker 2 or newer. If you use it on another computer, update DPLocker there too. Your files, password and authenticator are the same.",
            );
        }
        if welcome.short_password {
            let detail = format!(
                "Someone who copies this drive can try passwords without a limit, so a short one is the weakest part. Choose one with {} characters or more in Tools > Change Password.",
                crate::auth::MIN_PASSWORD
            );
            show_information(&self.frame, "Your password is short.", &detail);
        }
        if !settings.update_check_disabled {
            after(Duration::from_millis(1500), |main| main.check_updates(false));
        }
    }

    /// Files opened in other programs are readable copies in this computer's temporary
    /// folder. This removes them, and says so if one is still in use.
    fn remove_copies(&self) {
        loop {
            let open = copies::remove_all();
            if open.is_empty() {
                return;
            }
            let detail = format!(
                "Close {} in the other program, then choose Try Again, so its readable copy can be deleted. If you choose Cancel, the copy stays on this computer until DPLocker next runs here.",
                open.join(", ")
            );
            if !retry(&self.frame, "A file you opened is still in use.", &detail, "Try Again") {
                return;
            }
        }
    }

    pub fn quit(&self) {
        if self.busy.get() || open_form().is_some() {
            return;
        }
        self.remove_copies();
        self.locker.lock();
        self.quitting.set(true);
        self.frame.destroy();
    }

    /// Forgets the key and the file names, then asks for the password again.
    fn lock(self: &Rc<Self>) {
        self.remove_copies();
        self.frame.show(false);
        *self.files.borrow_mut() = Files::default();
        self.search.set_value("");
        self.details.delete_all_items();
        self.icons.delete_all_items();
        self.locker.lock();
        match unlock::unlock(&self.frame, &self.locker) {
            Some(welcome) => self.show(welcome),
            None => self.quit(),
        }
    }

    pub fn apply_settings(&self) {
        self.reminder.show(!self.locker.settings().warning_dismissed);
        self.right.layout();
    }

    // ---- Lists ----

    pub fn is_busy(&self) -> bool {
        self.busy.get()
    }

    fn folder_names() -> impl Iterator<Item = &'static str> {
        [ALL, RECENT].into_iter().chain(CATEGORIES.iter().map(|category| category.folder)).chain([TRASH])
    }

    pub fn folder(&self) -> &'static str {
        Self::folder_names().nth(self.folders.get_first_selected_item().max(0) as usize).unwrap_or(ALL)
    }

    pub fn select_folder(&self, name: &str) {
        let both = ListItemState::Selected | ListItemState::Focused;
        if let Some(row) = Self::folder_names().position(|folder| folder == name) {
            self.folders.set_item_state(row as i64, both, both);
        }
    }

    fn in_trash(&self) -> bool {
        self.folder() == TRASH
    }

    fn fit_folders(&self) {
        self.folders.set_column_width(0, self.folders.get_client_size().width);
    }

    /// The name takes whatever width the other columns leave.
    fn fit_columns(&self) {
        let others: i32 = (1..COLUMNS.len() as i64).map(|column| self.details.get_column_width(column)).sum();
        let left = self.details.get_client_size().width - others;
        self.details.set_column_width(0, left.max(self.frame.from_dip_int(160)));
    }

    pub fn list(&self) -> &ListCtrl {
        if self.icon_view.get() {
            &self.icons
        } else {
            &self.details
        }
    }

    pub fn refresh(&self) {
        {
            let mut files = self.files.borrow_mut();
            files.current = self.locker.list(false);
            files.trash = self.locker.list(true);
        }
        for (row, name) in Self::folder_names().enumerate() {
            let count = self.in_folder(name).len();
            let text = if count > 0 && name != RECENT { format!("{name} ({count})") } else { name.to_string() };
            self.folders.set_item_text(row as i64, &text);
        }
        self.fit_folders();
        let (total, free) = self.locker.space();
        if total > 0 {
            self.status_bar.set_status_text(&format!("{} free of {}", format_size(free), format_size(total)), 2);
        }
        self.fill_list();
    }

    fn in_folder(&self, folder: &str) -> Vec<Entry> {
        let files = self.files.borrow();
        match folder {
            ALL => files.current.clone(),
            TRASH => files.trash.clone(),
            RECENT => {
                let mut newest = files.current.clone();
                newest.sort_by(|a, b| compare(Column::Added, b, a));
                newest.truncate(RECENT_COUNT);
                newest
            }
            category => files.current.iter().filter(|entry| entry.category == category).cloned().collect(),
        }
    }

    fn fill_list(&self) {
        let folder = self.folder();
        let wanted = self.search.get_value().trim().to_lowercase();
        let (column, ascending) = self.sort.get();
        let mut shown = self.in_folder(folder);
        shown.retain(|entry| entry.name.to_lowercase().contains(&wanted));
        shown.sort_by(|a, b| if ascending { compare(column, a, b) } else { compare(column, b, a) });

        self.filling.set(true);
        self.heading.set_label(folder);
        let (list, other) = if self.icon_view.get() { (&self.icons, &self.details) } else { (&self.details, &self.icons) };
        list.freeze();
        self.details.delete_all_items();
        self.icons.delete_all_items();
        for (row, entry) in shown.iter().enumerate() {
            let row = row as i64;
            let picture = CATEGORIES.iter().position(|category| category.folder == entry.category).unwrap_or(4);
            list.insert_item(row, &entry.name, Some(picture as i32));
            if !self.icon_view.get() {
                list.set_item_text_by_column(row, 1, type_label(&entry.category));
                list.set_item_text_by_column(row, 2, &format!("{} / {}", entry.category, entry.month));
                list.set_item_text_by_column(row, 3, &platform::format_time(entry.modified));
                list.set_item_text_by_column(row, 4, &format_size(entry.size as u64));
            }
        }
        list.thaw();
        let position = COLUMNS.iter().position(|(kind, ..)| *kind == column).unwrap_or(0);
        // The arrow in the column header; the toolkit's wrapper has no safe call for it yet.
        let raw = self.details.handle_ptr();
        if !raw.is_null() {
            unsafe { wxdragon::ffi::wxd_ListCtrl_ShowSortIndicator(raw as *mut _, position as i32, ascending) };
        }

        let nothing = shown.is_empty();
        list.show(!nothing);
        other.show(false);
        self.empty.show(nothing);
        self.files.borrow_mut().shown = shown;
        self.filling.set(false);
        self.wrap_empty_text();
        self.right.layout();
        self.update_commands();
    }

    fn wrap_empty_text(&self) {
        if !self.files.borrow().shown.is_empty() {
            return;
        }
        let text = if !self.search.get_value().trim().is_empty() {
            "No files match your search.".to_string()
        } else if self.in_trash() {
            "Trash is empty. Files you delete wait here until you restore them or delete them permanently.".into()
        } else {
            format!("No files here yet. Drag files into this window, or choose File > Add Files.\n\nPDF, Word, Excel, PowerPoint, OpenDocument and text files, up to {MAX_FILE_MB} MB each.")
        };
        self.empty_text.set_label(&text);
        let width = self.empty.get_client_size().width - self.empty.from_dip_int(48);
        if width > 0 {
            self.empty_text.wrap(width);
        }
        self.empty.layout();
    }

    pub fn shown(&self) -> Vec<Entry> {
        self.files.borrow().shown.clone()
    }

    pub fn selected(&self) -> Vec<Entry> {
        let files = self.files.borrow();
        let mut entries = Vec::new();
        let mut row = -1;
        loop {
            row = self.list().get_next_item(row as i64, ListNextItemFlag::All, ListItemState::Selected);
            match usize::try_from(row).ok().and_then(|row| files.shown.get(row)) {
                Some(entry) => entries.push(entry.clone()),
                None => return entries,
            }
        }
    }

    /// Selecting many files reports each one, so the menus are updated once at the end.
    fn selection_changed(&self) {
        if !self.filling.get() && !self.update_queued.replace(true) {
            later(|| {
                with_main(|main| {
                    main.update_queued.set(false);
                    main.update_commands();
                })
            });
        }
    }

    fn update_commands(&self) {
        let entries = self.selected();
        let (some, one, trashed) = (!entries.is_empty(), entries.len() == 1, self.in_trash());
        let states = [
            (Command::Open, some),
            (Command::Export, some),
            (Command::Properties, one),
            (Command::Rename, one && !trashed),
            (Command::CleanMetadata, some && !trashed),
            (Command::Trash, some && !trashed),
            (Command::Restore, some && trashed),
            (Command::Delete, some && trashed),
        ];
        for (command, on) in states {
            self.menu_bar.enable_item(command as i32, on);
            if let Some(bar) = &self.tool_bar {
                bar.enable_tool(command as i32, on);
            }
        }
        let view = if self.icon_view.get() { Command::LargeIcons } else { Command::Details };
        self.menu_bar.check_item(view as i32, true);
        let size = |entries: &[Entry]| format_size(entries.iter().map(|entry| entry.size as u64).sum());
        let text = if some {
            format!("{} selected, {}", count_files(entries.len()), size(&entries))
        } else {
            let files = self.files.borrow();
            format!("{}, {}", count_files(files.shown.len()), size(&files.shown))
        };
        self.status_bar.set_status_text(&text, 1);
    }

    pub fn is_enabled(&self, command: Command) -> bool {
        self.menu_bar.is_item_enabled(command as i32)
    }

    fn sort_by(&self, column: Column) {
        let (current, ascending) = self.sort.get();
        self.sort.set((column, current != column || !ascending));
        self.fill_list();
    }

    fn change_view(&self, icon_view: bool) {
        self.icon_view.set(icon_view);
        self.fill_list();
        self.list().set_focus();
        let mut settings = self.locker.settings();
        settings.view = if icon_view { "icons" } else { "details" }.into();
        let _ = self.locker.save_settings(&settings);
    }

    /// What the right-click menu offers for the current selection.
    pub fn context_commands(&self) -> Vec<Option<Command>> {
        use Command::*;
        if self.selected().is_empty() {
            vec![Some(Add), Some(SelectAll)]
        } else if self.in_trash() {
            vec![Some(Open), Some(Export), None, Some(Restore), Some(Delete), None, Some(Properties)]
        } else {
            vec![Some(Open), Some(Export), None, Some(Rename), Some(CleanMetadata), Some(Trash), None, Some(Properties)]
        }
    }

    fn context_menu(&self) {
        if self.busy.get() || !self.frame.is_shown() {
            return;
        }
        let commands = self.context_commands();
        let mut menu = menu(&commands);
        for command in commands.into_iter().flatten() {
            menu.enable_item(command as i32, self.is_enabled(command));
        }
        self.frame.popup_menu(&mut menu, None);
    }

    /// Shows a message in the status bar for a few seconds.
    pub fn status(&self, text: &str) {
        self.status_bar.set_status_text(text, 0);
        let number = self.status_number.get() + 1;
        self.status_number.set(number);
        after(Duration::from_secs(6), move |main| {
            if main.status_number.get() == number {
                main.status_bar.set_status_text("", 0);
            }
        });
    }

    // ---- Commands ----

    pub fn run(self: &Rc<Self>, command: Command) {
        if self.busy.get() || open_form().is_some() || !self.locker.is_open() {
            return;
        }
        match command {
            Command::Add => {
                let paths = self.pick_files_to_add();
                self.add_files(paths);
            }
            Command::Open => self.open_selected(),
            Command::Export => self.export_selected(),
            Command::Properties => self.show_properties(),
            Command::Lock => self.lock(),
            Command::Exit => self.quit(),
            Command::Rename => {
                if let [entry] = self.selected().as_slice() {
                    if !self.in_trash() && dialogs::rename(&self.frame, &self.locker, entry) {
                        self.refresh();
                    }
                }
            }
            Command::Trash if !self.in_trash() => {
                self.over_selected("Moving to Trash…", |count| format!("Moved {count} to Trash."), |locker, entry| locker.set_trashed(entry, true))
            }
            Command::Restore if self.in_trash() => {
                self.over_selected("Restoring…", |count| format!("Restored {count}."), |locker, entry| locker.set_trashed(entry, false))
            }
            Command::Delete if self.in_trash() => self.delete_selected(),
            Command::Trash | Command::Restore | Command::Delete => {}
            Command::SelectAll => {
                for row in 0..self.list().get_item_count() {
                    self.list().set_item_state(row as i64, ListItemState::Selected, ListItemState::Selected);
                }
                self.list().set_focus();
            }
            Command::Find => {
                self.search.set_focus();
                if let Some(text) = self.search_text() {
                    text.select_all();
                }
            }
            Command::Details => self.change_view(false),
            Command::LargeIcons => self.change_view(true),
            Command::SortName => self.sort_by(Column::Name),
            Command::SortType => self.sort_by(Column::Type),
            Command::SortLocation => self.sort_by(Column::Location),
            Command::SortAdded => self.sort_by(Column::Added),
            Command::SortSize => self.sort_by(Column::Size),
            Command::Toolbar => {
                if let Some(bar) = &self.tool_bar {
                    bar.show(!bar.is_shown());
                    self.menu_bar.check_item(Command::Toolbar as i32, bar.is_shown());
                    // The frame makes room for its toolbar only when it is resized.
                    let size = self.frame.get_size();
                    self.frame.set_size(Size::new(size.width, size.height + 1));
                    self.frame.set_size(size);
                }
            }
            Command::Refresh => self.refresh(),
            Command::CleanMetadata => {
                let entries = self.selected();
                if !entries.is_empty() && !self.in_trash() && dialogs::confirm_clean(&self.frame, &entries) {
                    self.over_selected(
                        "Removing metadata…",
                        |count| format!("Removed metadata from {count}."),
                        |locker, entry| locker.edit_metadata(entry, metadata::Edit::RemoveAll),
                    );
                }
            }
            Command::DriveSpace => {
                let files = self.files.borrow();
                let (current, trash) = (files.current.clone(), files.trash.clone());
                drop(files);
                dialogs::drive_space(&self.frame, &self.locker, &current, &trash);
            }
            Command::ChangePassword => dialogs::change_password(&self.frame, &self.locker),
            Command::Relink => dialogs::relink(&self.frame, &self.locker),
            Command::Settings => {
                dialogs::settings(&self.frame, &self.locker);
                self.apply_settings();
            }
            Command::Updates => self.check_updates(true),
            Command::Website => open_page(&self.frame, WEBSITE),
            Command::Licenses => dialogs::licenses(&self.frame),
            Command::About => dialogs::about(&self.frame),
        }
    }

    /// Works through a list on another thread, with a progress dialog if it takes a
    /// while. Problems are collected and shown once at the end.
    fn for_each<T: Send + Sync + 'static>(
        self: &Rc<Self>,
        label: &'static str,
        items: Vec<T>,
        name: impl Fn(&T) -> String + Send + 'static,
        work: impl Fn(&T) -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&Rc<Main>, usize) + 'static,
    ) {
        if items.is_empty() || self.busy.replace(true) {
            return;
        }
        let count = items.len();
        let cancelled = Arc::new(AtomicBool::new(false));
        let (finished, progress) = (Rc::new(Cell::new(false)), Rc::new(RefCell::new(None::<(Form, Gauge)>)));
        let finish = {
            let (finished, progress) = (finished.clone(), progress.clone());
            move |(successes, problems): (usize, Vec<String>)| {
                finished.set(true);
                if let Some((form, _)) = progress.take() {
                    form.accept();
                }
                // Runs after the progress dialog has closed.
                in_background(|| (), move |()| {
                    with_main(|main| {
                        main.busy.set(false);
                        main.refresh();
                        done(main, successes);
                        main.show_problems(problems);
                    })
                });
            }
        };
        let stop = cancelled.clone();
        in_background(
            move || {
                let mut problems = Vec::new();
                let mut successes = 0;
                for (position, item) in items.iter().enumerate() {
                    if stop.load(Memory::Relaxed) {
                        break;
                    }
                    match work(item) {
                        Ok(()) => successes += 1,
                        Err(error) => problems.push(format!("{}: {error}", name(item))),
                    }
                    later(move || PROGRESS.set(position as i32 + 1));
                }
                (successes, problems)
            },
            finish,
        );
        PROGRESS.set(0);
        let main = self.clone();
        in_background(
            || std::thread::sleep(Duration::from_millis(400)),
            move |()| {
                if finished.get() {
                    return;
                }
                let form = Form::new(&main.frame, APP_NAME, 340, false);
                form.text(label);
                let gauge = Gauge::builder(&form.dialog).with_range(count as i32).with_size(form.dialog.from_dip(Size::new(340, 16))).build();
                form.column.add(&gauge, 0, all(true, false) | SizerFlag::Expand, form.dip(12));
                let timer = Timer::new(&form.dialog);
                timer.on_tick(move |_| gauge.set_value(PROGRESS.get()));
                timer.start(100, false);
                let cancel = form.button(&form.dialog, "Cancel", ID_CANCEL, move || cancelled.store(true, Memory::Relaxed));
                form.button_row(&[], &[cancel]);
                *progress.borrow_mut() = Some((form.clone(), gauge));
                form.run();
                timer.stop();
            },
        );
    }

    fn show_problems(&self, problems: Vec<String>) {
        if problems.is_empty() {
            return;
        }
        let mut shown: Vec<String> = problems.iter().take(8).cloned().collect();
        if problems.len() > shown.len() {
            shown.push(format!("and {} more", problems.len() - shown.len()));
        }
        let title = if problems.len() == 1 { "One file had a problem.".into() } else { format!("{} files had problems.", problems.len()) };
        show_error(&self.frame, &title, &shown.join("\n"));
    }

    pub fn add_files(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let locker = self.locker.clone();
        let cleaned = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = cleaned.clone();
        self.for_each(
            "Encrypting files…",
            paths,
            |path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
            move |path| {
                if locker.add(path)? {
                    count.fetch_add(1, Memory::Relaxed);
                }
                Ok(())
            },
            move |main, added| {
                if added > 0 {
                    let mut text = format!("Added {}.", count_files(added));
                    let cleaned = cleaned.load(Memory::Relaxed);
                    if cleaned > 0 {
                        text += &format!(" Metadata removed from {}.", count_files(cleaned));
                    }
                    main.status(&text);
                }
            },
        );
    }

    fn over_selected(
        self: &Rc<Self>,
        label: &'static str,
        message: impl Fn(String) -> String + 'static,
        work: impl Fn(&Locker, &Entry) -> Result<(), String> + Send + 'static,
    ) {
        let locker = self.locker.clone();
        self.for_each(
            label,
            self.selected(),
            |entry| entry.name.clone(),
            move |entry| work(&locker, entry),
            move |main, count| {
                if count > 0 {
                    main.status(&message(count_files(count)));
                }
            },
        );
    }

    fn open_selected(self: &Rc<Self>) {
        let count = self.selected().len();
        if count > 5 && !confirm(&self.frame, &format!("Open {}?", count_files(count)), "Each one opens in its own window.", "Open") {
            return;
        }
        self.over_selected(
            "Opening files…",
            |count| format!("Opened {count}. Edits aren’t saved back to the locker."),
            |locker, entry| locker.open(entry, launch),
        );
    }

    fn export_selected(self: &Rc<Self>) {
        let entries = self.selected();
        if let [entry] = entries.as_slice() {
            let Some(destination) = self.pick_export_file(&entry.name) else { return };
            self.over_selected(
                "Exporting…",
                |count| format!("Exported {count}. The copy isn’t encrypted."),
                move |locker, entry| locker.export(entry, &destination),
            );
        } else if !entries.is_empty() {
            let Some(folder) = self.pick_export_folder() else { return };
            self.over_selected(
                "Exporting…",
                |count| format!("Exported {count}. The copies aren’t encrypted."),
                move |locker, entry| locker.export(entry, &files::free_path(&folder, &entry.name)),
            );
        }
    }

    fn delete_selected(self: &Rc<Self>) {
        let entries = self.selected();
        if entries.is_empty() {
            return;
        }
        if confirm(&self.frame, &format!("Permanently delete {}?", describe(&entries)), "This can’t be undone.", "Delete") {
            self.over_selected("Deleting…", |count| format!("Deleted {count}."), |locker, entry| locker.delete(entry));
        }
    }

    fn show_properties(self: &Rc<Self>) {
        let entries = self.selected();
        let [entry] = entries.as_slice() else { return };
        let (entry, trashed) = (entry.clone(), self.in_trash());
        self.busy.set(true);
        let (locker, wanted) = (self.locker.clone(), entry.clone());
        in_background(
            move || if trashed { None } else { Some(locker.metadata(&wanted)) },
            move |details| {
                with_main(|main| {
                    main.busy.set(false);
                    if dialogs::properties(&main.frame, &main.locker, &entry, details) {
                        main.refresh();
                    }
                })
            },
        );
    }

    fn check_updates(self: &Rc<Self>, asked: bool) {
        if asked {
            self.status("Checking GitHub for updates…");
        }
        let portable = self.portable;
        in_background(updater::latest, move |result| {
            with_main(|main| {
                if asked {
                    main.status("");
                }
                // Never interrupts another dialog, or appears over a locked locker.
                if !main.frame.is_shown() || main.busy.get() || open_form().is_some() {
                    return;
                }
                match result {
                    Err(error) if asked => show_error(&main.frame, "DPLocker couldn’t check for updates.", &sentence(&error)),
                    Ok(release) if release.is_update(portable) => {
                        let skipped = main.locker.settings().skipped_version == release.version();
                        if (asked || !skipped) && dialogs::update(&main.frame, &main.locker, release, portable) {
                            main.quit();
                        }
                    }
                    Ok(_) if asked => {
                        let detail = format!("Version {} is the latest version.", crate::VERSION);
                        show_information(&main.frame, "DPLocker is up to date.", &detail);
                    }
                    _ => {}
                }
            })
        });
    }

    // ---- System file dialogs ----

    /// Starts in Documents, then in the last folder used. Without this it would start
    /// next to DPLocker, which for a portable copy is the USB drive itself.
    fn start_folder(&self) -> String {
        let last = self.last_folder.borrow().clone();
        last.map_or_else(|| StandardPaths::documents_dir(), |folder| folder.to_string_lossy().into_owned())
    }

    fn remember(&self, folder: Option<&Path>) {
        if let Some(folder) = folder {
            *self.last_folder.borrow_mut() = Some(folder.to_path_buf());
        }
    }

    fn pick_files_to_add(&self) -> Vec<PathBuf> {
        #[cfg(feature = "dptest")]
        if let Some(paths) = PICKED.lock().unwrap().take() {
            return paths;
        }
        let dialog = FileDialog::builder(&self.frame)
            .with_message("Add Files")
            .with_default_dir(&self.start_folder())
            .with_wildcard(&file_filter())
            .with_style(FileDialogStyle::Open | FileDialogStyle::FileMustExist | FileDialogStyle::Multiple)
            .build();
        if dialog.show_modal() != ID_OK {
            return Vec::new();
        }
        let paths: Vec<PathBuf> = dialog.get_paths().into_iter().map(PathBuf::from).collect();
        self.remember(paths.first().and_then(|path| path.parent()));
        paths
    }

    fn pick_export_file(&self, name: &str) -> Option<PathBuf> {
        #[cfg(feature = "dptest")]
        if let Some(paths) = PICKED.lock().unwrap().take() {
            return paths.into_iter().next();
        }
        let extension = files::split_name(name).1;
        let dialog = FileDialog::builder(&self.frame)
            .with_message("Export File")
            .with_default_dir(&self.start_folder())
            .with_default_file(name)
            .with_wildcard(&format!("{} (*{extension})|*{extension}|All files|*.*", extension.trim_start_matches('.').to_uppercase()))
            .with_style(FileDialogStyle::Save | FileDialogStyle::OverwritePrompt)
            .build();
        if dialog.show_modal() != ID_OK {
            return None;
        }
        let path = PathBuf::from(dialog.get_path()?);
        self.remember(path.parent());
        Some(path)
    }

    fn pick_export_folder(&self) -> Option<PathBuf> {
        #[cfg(feature = "dptest")]
        if let Some(paths) = PICKED.lock().unwrap().take() {
            return paths.into_iter().next();
        }
        let dialog = DirDialog::builder(&self.frame, "Export Files To", &self.start_folder()).build();
        if dialog.show_modal() != ID_OK {
            return None;
        }
        let folder = PathBuf::from(dialog.get_path()?);
        self.remember(Some(&folder));
        Some(folder)
    }
}

/// Tests answer the system file dialogs with this.
#[cfg(feature = "dptest")]
pub static PICKED: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);
/// Tests see what would have been opened, instead of starting programs.
#[cfg(feature = "dptest")]
pub static LAUNCHED: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn launch(target: &str) -> Result<(), String> {
    #[cfg(feature = "dptest")]
    if let Some(launched) = LAUNCHED.lock().unwrap().as_mut() {
        launched.push(target.into());
        return Ok(());
    }
    platform::launch(target)
}

pub fn open_page(parent: &dyn WxWidget, address: &str) {
    if launch(address).is_err() {
        show_error(parent, "DPLocker couldn’t open your browser.", &format!("The page is {address}"));
    }
}

/// “Budget.xlsx”, or "3 files".
pub fn describe(entries: &[Entry]) -> String {
    match entries {
        [entry] => format!("“{}”", entry.name),
        _ => count_files(entries.len()),
    }
}

thread_local! {
    static PROGRESS: Cell<i32> = const { Cell::new(0) };
}
