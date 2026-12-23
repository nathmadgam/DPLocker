//! An open or locked locker on one drive: what the window works with.

use crate::auth::{Auth, State};
use crate::metadata::{self, Edit, Metadata};
use crate::storage::{self, Settings, MAX_FILE_MB};
use crate::vault::{Entry, Vault};
use crate::{copies, files, platform};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zeroize::Zeroizing;

pub struct Locker {
    base: PathBuf,
    root: PathBuf,
    auth: Mutex<Auth>,
    vault: Mutex<Option<Vault>>,
}

/// What the window tells the user after unlocking.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Welcome {
    pub upgraded: bool,
    pub short_password: bool,
}

const LOCKED: &str = "the locker is locked";

impl Locker {
    pub fn on_drive(base: &Path) -> io::Result<Locker> {
        let root = storage::prepare(base)?;
        Ok(Locker { base: base.into(), auth: Mutex::new(Auth::new(&root)), root, vault: Mutex::new(None) })
    }

    pub fn state(&self) -> State {
        self.auth.lock().unwrap().state()
    }

    pub fn title(&self) -> String {
        let name = platform::drive_name(&self.base);
        let drive = storage::drives().into_iter().find(|drive| platform::drive_name(&drive.path) == name);
        drive.map_or(name, |drive| drive.title())
    }

    pub fn space(&self) -> (u64, u64) {
        platform::disk_space(&self.base)
    }

    pub fn settings(&self) -> Settings {
        Settings::load(&self.root)
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        settings.save(&self.root)
    }

    pub fn set_up(&self, password: &str, code: &str, account: &str, secret: &str) -> Result<(), String> {
        let key = self.auth.lock().unwrap().set_up(password, code, account, secret)?;
        *self.vault.lock().unwrap() = Some(Vault::open(&self.root, key)?);
        Ok(())
    }

    pub fn unlock(&self, password: &str, code: &str) -> Result<Welcome, String> {
        let unlocked = self.auth.lock().unwrap().unlock(password, code)?;
        *self.vault.lock().unwrap() = Some(Vault::open(&self.root, unlocked.key)?);
        Ok(Welcome { upgraded: unlocked.upgraded, short_password: unlocked.short_password })
    }

    pub fn change_password(&self, current: &str, code: &str, new: &str) -> Result<(), String> {
        self.auth.lock().unwrap().change_password(current, code, new)
    }

    pub fn relink(&self, password: &str, code: &str, account: &str, secret: &str) -> Result<(), String> {
        self.auth.lock().unwrap().relink(password, code, account, secret)
    }

    #[cfg(feature = "dptest")]
    pub fn forget_attempts(&self) {
        self.auth.lock().unwrap().forget_attempts();
    }

    /// Forgets the key and the file names.
    pub fn lock(&self) {
        *self.vault.lock().unwrap() = None;
    }

    pub fn is_open(&self) -> bool {
        self.vault.lock().unwrap().is_some()
    }

    fn with<T>(&self, work: impl FnOnce(&mut Vault) -> Result<T, String>) -> Result<T, String> {
        work(self.vault.lock().unwrap().as_mut().ok_or(LOCKED)?)
    }

    pub fn list(&self, trashed: bool) -> Vec<Entry> {
        self.with(|vault| Ok(vault.list(trashed))).unwrap_or_default()
    }

    pub fn read(&self, entry: &Entry) -> Result<Zeroizing<Vec<u8>>, String> {
        self.with(|vault| vault.read(&entry.id))
    }

    /// Checks type and size, then encrypts the file into the locker. Returns whether
    /// metadata was removed on the way in.
    pub fn add(&self, path: &Path) -> Result<bool, String> {
        let name = files::clean_name(&path.file_name().unwrap_or_default().to_string_lossy());
        let category = storage::category_for(&name).filter(|_| files::is_safe_name(&name)).ok_or("file type not allowed")?;
        if !path.is_file() {
            return Err("not a file".into());
        }
        let limit = MAX_FILE_MB * 1024 * 1024;
        let mut content = Zeroizing::new(Vec::new());
        File::open(path)
            .and_then(|file| file.take(limit + 1).read_to_end(&mut content))
            .map_err(|_| "could not read the file")?;
        if content.len() as u64 > limit {
            return Err(format!("larger than {MAX_FILE_MB} MB"));
        }
        let mut cleaned = false;
        if self.settings().auto_clean && metadata::has_metadata(&name) {
            if let Ok(without) = metadata::edit(&name, &content, Edit::RemoveAll) {
                content = Zeroizing::new(without);
                cleaned = true;
            }
        }
        let month = chrono::Local::now().format("%Y-%m").to_string();
        self.with(|vault| vault.add(&name, category.folder, &month, &content))?;
        Ok(cleaned)
    }

    /// Opens a temporary decrypted copy in its usual program. Edits are not saved back.
    pub fn open(&self, entry: &Entry, launch: impl Fn(&str) -> Result<(), String>) -> Result<(), String> {
        let content = self.read(entry)?;
        let path = copies::create(&entry.name, &content).map_err(|_| "could not make a temporary copy")?;
        launch(&path.to_string_lossy()).inspect_err(|_| copies::remove_one(&path))
    }

    /// Writes a decrypted copy to a place the user picked.
    pub fn export(&self, entry: &Entry, destination: &Path) -> Result<(), String> {
        let content = self.read(entry)?;
        files::write_atomic(destination, &content).map_err(|error| format!("could not write the copy ({error})"))
    }

    pub fn set_trashed(&self, entry: &Entry, trashed: bool) -> Result<(), String> {
        self.with(|vault| vault.set_trashed(&entry.id, trashed))
    }

    pub fn delete(&self, entry: &Entry) -> Result<(), String> {
        self.with(|vault| vault.delete(&entry.id))
    }

    pub fn rename(&self, entry: &Entry, base: &str) -> Result<(), String> {
        self.with(|vault| vault.rename(&entry.id, base))
    }

    pub fn metadata(&self, entry: &Entry) -> Result<Metadata, String> {
        metadata::read(&entry.name, &self.read(entry)?)
    }

    pub fn edit_metadata(&self, entry: &Entry, edit: Edit) -> Result<(), String> {
        let updated = Zeroizing::new(metadata::edit(&entry.name, &self.read(entry)?, edit)?);
        self.with(|vault| vault.replace(&entry.id, &updated))
    }
}
