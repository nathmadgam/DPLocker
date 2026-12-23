//! The decrypted copies made when a file is opened in another program. Each one is
//! overwritten and deleted five minutes later, and at the latest when the locker closes.
//! Copies left by a crash are removed the next time DPLocker runs on the same computer.

use crate::files::{create_private, shred, split_name};
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

const PREFIX: &str = "dpl-open-";
const KEEP: Duration = Duration::from_secs(5 * 60);

struct Copy {
    path: PathBuf,
    name: String,
    made: Instant,
}

static COPIES: Mutex<Vec<Copy>> = Mutex::new(Vec::new());

pub fn create(name: &str, content: &[u8]) -> io::Result<PathBuf> {
    // The random name keeps the real one out of "recent files" lists on this computer.
    let random = hex::encode(crate::crypto::random_bytes::<8>());
    let path = std::env::temp_dir().join(format!("{PREFIX}{random}{}", split_name(name).1));
    let mut file = create_private(&path, true)?;
    // Listed before it is filled, so a failed write is cleaned up too.
    COPIES.lock().unwrap().push(Copy { path: path.clone(), name: name.into(), made: Instant::now() });
    file.write_all(content)?;
    Ok(path)
}

fn remove(due: impl Fn(&Copy) -> bool) {
    COPIES.lock().unwrap().retain(|copy| !due(copy) || shred(&copy.path).is_err());
}

/// Removes copies older than five minutes. One still open in a program is tried again later.
pub fn remove_old() {
    remove(|copy| copy.made.elapsed() > KEEP);
}

/// Removes every copy and returns the names of files another program still has open.
pub fn remove_all() -> Vec<String> {
    remove(|_| true);
    COPIES.lock().unwrap().iter().map(|copy| copy.name.clone()).collect()
}

pub fn remove_one(path: &std::path::Path) {
    remove(|copy| copy.path == path);
}

/// Clears what an earlier run, or 1.x, left in this computer's temporary folder.
pub fn remove_leftovers() {
    let old = |modified: SystemTime| modified.elapsed().is_ok_and(|age| age > KEEP);
    for item in fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let ours = item.file_name().to_string_lossy().starts_with(PREFIX);
        // Doesn't follow links, so nobody can point this at another file.
        if ours && item.path().symlink_metadata().is_ok_and(|data| data.is_file() && data.modified().is_ok_and(old)) {
            let _ = shred(&item.path());
        }
    }
}
