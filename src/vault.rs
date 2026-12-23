//! Encrypted storage. Each file's contents, and one index with all the names, are sealed
//! with AES-256-GCM under a random master key. Someone who images the drive sees only
//! random data. The format is the one DPLocker 1.x uses.

use crate::crypto::{self, Key};
use crate::files::{self, write_atomic};
use crate::storage::CATEGORIES;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub month: String,
    pub size: i64,
    /// Milliseconds since 1970.
    pub modified: i64,
    pub trashed: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Index {
    entries: Option<Vec<Entry>>,
}

pub struct Vault {
    root: PathBuf,
    key: Key,
    entries: Vec<Entry>,
}

fn now_milliseconds() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Vault {
    pub fn open(root: &Path, key: Key) -> Result<Vault, String> {
        let mut vault = Vault { root: root.to_path_buf(), key, entries: Vec::new() };
        fs::create_dir_all(vault.store()).map_err(|error| format!("Could not open the locker: {error}."))?;
        match fs::read(vault.index_path()) {
            Ok(data) => {
                let plain = crypto::open(&vault.key, &data, b"").ok_or("The locker’s file list couldn’t be opened.")?;
                let index: Index = serde_json::from_slice(&plain).map_err(|_| "The locker’s file list is damaged.")?;
                vault.entries = index.entries.unwrap_or_default();
                Ok(vault)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // Never start an empty list on top of files that are still there.
                if fs::read_dir(vault.store()).is_ok_and(|mut items| items.next().is_some()) {
                    return Err("The locker’s file list is missing from the drive.".into());
                }
                vault.save_index().map_err(|error| format!("Could not open the locker: {error}."))?;
                vault.import_unencrypted().map_err(|error| format!("Could not open the locker: {error}."))?;
                Ok(vault)
            }
            Err(error) => Err(format!("The locker’s file list couldn’t be read: {error}.")),
        }
    }

    fn store(&self) -> PathBuf {
        self.root.join("store")
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("index")
    }

    fn save_index(&self) -> io::Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(&Index { entries: Some(self.entries.clone()) })?);
        write_atomic(&self.index_path(), &crypto::seal(&self.key, &plain, b""))
    }

    fn write_blob(&self, content: &[u8]) -> io::Result<String> {
        let id = hex::encode(crypto::random_bytes::<16>());
        write_atomic(&self.store().join(&id), &crypto::seal(&self.key, content, b""))?;
        Ok(id)
    }

    /// Changes the list and saves it. If saving fails the list goes back to what it was.
    fn change<T>(&mut self, work: impl FnOnce(&mut Vec<Entry>) -> Result<T, String>) -> Result<T, String> {
        let before = self.entries.clone();
        let result = work(&mut self.entries).and_then(|value| {
            self.save_index().map_err(|_| "could not save (drive full or removed?)".to_string())?;
            Ok(value)
        });
        if result.is_err() {
            self.entries = before;
        }
        result
    }

    pub fn list(&self, trashed: bool) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self.entries.iter().filter(|entry| entry.trashed == trashed).cloned().collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.modified));
        entries
    }

    fn free_name(entries: &[Entry], category: &str, month: &str, name: &str) -> String {
        files::unique_name(name, |candidate| {
            entries.iter().any(|entry| entry.category == category && entry.month == month && entry.name == candidate)
        })
    }

    pub fn add(&mut self, name: &str, category: &str, month: &str, content: &[u8]) -> Result<Entry, String> {
        let id = self.write_blob(content).map_err(|_| "could not save (drive full or removed?)")?;
        let blob = self.store().join(&id);
        let result = self.change(|entries| {
            let entry = Entry {
                id,
                name: Self::free_name(entries, category, month, name),
                category: category.into(),
                month: month.into(),
                size: content.len() as i64,
                modified: now_milliseconds(),
                trashed: false,
            };
            entries.push(entry.clone());
            Ok(entry)
        });
        if result.is_err() {
            let _ = fs::remove_file(blob);
        }
        result
    }

    pub fn read(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        self.entries.iter().find(|entry| entry.id == id).ok_or("file not found")?;
        let sealed = fs::read(self.store().join(id)).map_err(|_| "the file could not be read from the drive")?;
        crypto::open(&self.key, &sealed, b"").ok_or_else(|| "the file on the drive is damaged".into())
    }

    /// Stores edited content next to the old, points the list at it, then removes the old,
    /// so an interrupted save never loses both.
    pub fn replace(&mut self, id: &str, content: &[u8]) -> Result<(), String> {
        let new_id = self.write_blob(content).map_err(|_| "could not save (drive full or removed?)")?;
        let store = self.store();
        let result = self.change(|entries| {
            let entry = entries.iter_mut().find(|entry| entry.id == id).ok_or("file not found")?;
            entry.id = new_id.clone();
            entry.size = content.len() as i64;
            entry.modified = now_milliseconds();
            Ok(())
        });
        let _ = fs::remove_file(store.join(if result.is_ok() { id } else { &new_id }));
        result
    }

    pub fn set_trashed(&mut self, id: &str, trashed: bool) -> Result<(), String> {
        self.change(|entries| {
            entries.iter_mut().find(|entry| entry.id == id).ok_or("file not found")?.trashed = trashed;
            Ok(())
        })
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        self.change(|entries| {
            let position = entries.iter().position(|entry| entry.id == id && entry.trashed).ok_or("file not found")?;
            entries.remove(position);
            Ok(())
        })?;
        let _ = fs::remove_file(self.store().join(id));
        Ok(())
    }

    /// Keeps the extension, so a file can't be renamed into a blocked type.
    pub fn rename(&mut self, id: &str, wanted_base: &str) -> Result<(), String> {
        let base = files::clean_name(wanted_base);
        self.change(|entries| {
            let position = entries.iter().position(|entry| entry.id == id).ok_or("file not found")?;
            let entry = entries[position].clone();
            let name = format!("{base}{}", files::split_name(&entry.name).1);
            if base.is_empty() || !files::is_safe_name(&name) {
                return Err("That name isn’t allowed.".into());
            }
            // Out of the way first, so the file's own old name doesn't count as taken.
            entries[position].name.clear();
            entries[position].name = Self::free_name(entries, &entry.category, &entry.month, &name);
            Ok(())
        })
    }

    /// Builds from before 1.0 kept plain files. They are encrypted into the locker once.
    /// A folder is removed only when everything in it made it across.
    fn import_unencrypted(&mut self) -> io::Result<()> {
        for category in CATEGORIES {
            for (base, trashed) in [(self.root.clone(), false), (self.root.join("Trash"), true)] {
                let folder = base.join(category.folder);
                let Ok(months) = fs::read_dir(&folder) else { continue };
                for month in months.flatten().filter(|month| month.path().is_dir()) {
                    for file in fs::read_dir(month.path())?.flatten().filter(|file| file.path().is_file()) {
                        let content = Zeroizing::new(fs::read(file.path())?);
                        let modified = file.metadata().and_then(|data| data.modified()).map_or_else(
                            |_| now_milliseconds(),
                            |time| chrono::DateTime::<chrono::Utc>::from(time).timestamp_millis(),
                        );
                        let id = self.write_blob(&content)?;
                        self.entries.push(Entry {
                            id,
                            name: file.file_name().to_string_lossy().into_owned(),
                            category: category.folder.into(),
                            month: month.file_name().to_string_lossy().into_owned(),
                            size: content.len() as i64,
                            modified,
                            trashed,
                        });
                        self.save_index()?;
                        files::shred(&file.path())?;
                    }
                    let _ = fs::remove_dir(month.path());
                }
                let _ = fs::remove_dir(&folder);
            }
        }
        Ok(())
    }
}
