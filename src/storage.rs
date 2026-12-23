//! Where a locker lives, which files it accepts, and the settings stored with it.

use crate::files::write_atomic;
use crate::platform;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MAX_FILE_MB: u64 = 25;
const DATA_FOLDER: &str = "DPLocker Data";
const LEGACY_DATA_FOLDER: &str = "Backup Data";

pub struct Category {
    pub folder: &'static str,
    pub label: &'static str,
    pub extensions: &'static [&'static str],
}

/// An allow-list on purpose: blocking known-bad extensions misses new ones.
pub const CATEGORIES: [Category; 5] = [
    Category { folder: "PDFs", label: "PDF document", extensions: &["pdf"] },
    Category { folder: "Word Documents", label: "Document", extensions: &["doc", "docx", "odt", "rtf"] },
    Category { folder: "Spreadsheets", label: "Spreadsheet", extensions: &["xls", "xlsx", "ods", "csv"] },
    Category { folder: "Presentations", label: "Presentation", extensions: &["ppt", "pptx", "odp"] },
    Category { folder: "Text Files", label: "Text file", extensions: &["txt", "md"] },
];

pub fn category_for(name: &str) -> Option<&'static Category> {
    let extension = crate::files::split_name(name).1.trim_start_matches('.').to_lowercase();
    CATEGORIES.iter().find(|category| category.extensions.contains(&extension.as_str()))
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub path: PathBuf,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub has_locker: bool,
}

impl Drive {
    /// "USB Drive (E:)", or just "E:" without a label. Linux has long mount paths instead
    /// of letters, so there the label is enough.
    pub fn title(&self) -> String {
        let name = platform::drive_name(&self.path);
        if self.label.is_empty() || self.label == name {
            name
        } else if name.starts_with('/') {
            self.label.clone()
        } else {
            format!("{} ({name})", self.label)
        }
    }
}

/// With the `dptest` feature, folders listed in DPLOCKER_FAKE_DRIVES stand in for USB
/// drives. Released builds are made without it and always ask the system.
#[cfg(feature = "dptest")]
fn fake_drives() -> Vec<PathBuf> {
    std::env::var_os("DPLOCKER_FAKE_DRIVES").map(|list| std::env::split_paths(&list).collect()).unwrap_or_default()
}

pub fn is_removable(path: &Path) -> bool {
    #[cfg(feature = "dptest")]
    return fake_drives().iter().any(|drive| path.starts_with(drive));
    #[cfg(not(feature = "dptest"))]
    platform::is_usb_drive(path)
}

pub fn drives() -> Vec<Drive> {
    #[cfg(feature = "dptest")]
    let mut drives: Vec<Drive> = fake_drives()
        .into_iter()
        .map(|path| {
            let (total, free) = platform::disk_space(&path);
            let label = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or("USB Drive".into());
            Drive { label, total, free, has_locker: false, path }
        })
        .collect();
    #[cfg(not(feature = "dptest"))]
    let mut drives = platform::usb_drives();
    for drive in &mut drives {
        drive.has_locker = has_locker(&drive.path);
    }
    drives
}

fn has_locker(base: &Path) -> bool {
    [DATA_FOLDER, LEGACY_DATA_FOLDER].iter().any(|folder| base.join(folder).is_dir())
}

/// One drive, or exactly one drive that already holds a locker, needs no question.
pub fn preferred(drives: &[Drive]) -> Option<&Drive> {
    if let [only] = drives {
        return Some(only);
    }
    let mut with_locker = drives.iter().filter(|drive| drive.has_locker);
    with_locker.next().filter(|_| with_locker.next().is_none())
}

/// Finds or creates the locker folder on a drive and returns its path.
pub fn prepare(base: &Path) -> io::Result<PathBuf> {
    let root = base.join(DATA_FOLDER);
    // Early builds used another name; renaming it carries the files and login over.
    if !root.exists() {
        let _ = fs::rename(base.join(LEGACY_DATA_FOLDER), &root);
    }
    fs::create_dir_all(&root)?;
    platform::hide_folder(&root);
    // The first builds kept their folders right next to the program.
    for folder in CATEGORIES.iter().map(|category| category.folder).chain(["Trash"]) {
        let (old, new) = (base.join(folder), root.join(folder));
        if old.is_dir() && !new.exists() && looks_like_ours(&old, folder == "Trash") {
            let _ = fs::rename(old, new);
        }
    }
    // 1.0.0 kept a web view cache here.
    let _ = fs::remove_dir_all(root.join("WebView"));
    Ok(root)
}

/// The first builds sorted files into month folders like "PDFs/2026-07". Anything else
/// called "PDFs" on the drive belongs to the user and stays where it is.
fn looks_like_ours(folder: &Path, trash: bool) -> bool {
    let is_month = |name: &str| {
        let bytes = name.as_bytes();
        bytes.len() == 7 && bytes[4] == b'-' && bytes.iter().enumerate().all(|(at, byte)| at == 4 || byte.is_ascii_digit())
    };
    let names = |folder: &Path| -> Vec<(String, bool)> {
        fs::read_dir(folder)
            .map(|items| items.flatten().map(|item| (item.file_name().to_string_lossy().into_owned(), item.path().is_dir())).collect())
            .unwrap_or_default()
    };
    let items = names(folder);
    !items.is_empty()
        && items.iter().all(|(name, is_folder)| {
            if trash {
                *is_folder && CATEGORIES.iter().any(|category| category.folder == name) && looks_like_ours(&folder.join(name), false)
            } else {
                *is_folder && is_month(name)
            }
        })
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub auto_clean: bool,
    pub warning_dismissed: bool,
    pub update_check_disabled: bool,
    pub skipped_version: String,
    pub view: String,
}

impl Settings {
    pub fn load(root: &Path) -> Settings {
        fs::read(root.join("settings.json")).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        write_atomic(&root.join("settings.json"), &serde_json::to_vec_pretty(self)?)
    }
}
