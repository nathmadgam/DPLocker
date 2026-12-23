//! Small file helpers: safe replacing, overwriting before deleting, and file names.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Writes to a temporary file, flushes it to the drive, then swaps it in, so pulling the
/// USB drive mid-save can't leave a half-written file.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let temporary = with_suffix(path, ".tmp");
    let mut file = create_private(&temporary, false)?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Creates a file only the current user can read (Windows inherits this from the folder).
pub fn create_private(path: &Path, must_be_new: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true);
    if must_be_new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Overwrites a file with random bytes, then deletes it. Flash drives may keep old copies
/// of the data anyway, so this is a precaution and not a guarantee. On Windows it fails,
/// changing nothing, while another program has the file open.
pub fn shred(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    match options.open(path) {
        Ok(mut file) => {
            let mut left = file.metadata()?.len();
            let mut block = [0u8; 8192];
            while left > 0 {
                getrandom::fill(&mut block).map_err(|_| io::Error::other("no random numbers"))?;
                let count = left.min(block.len() as u64) as usize;
                file.write_all(&block[..count])?;
                left -= count as u64;
            }
            file.sync_all()?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        // Some programs mark the copy read-only; deleting it still matters most.
        Err(error) if cfg!(windows) => return Err(error),
        Err(_) => {}
    }
    fs::remove_file(path)
}

/// Splits "Report.final.docx" into "Report.final" and ".docx".
pub fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) => name.split_at(dot),
        None => (name, ""),
    }
}

/// Rejects anything that could escape a folder (separators, "..").
pub fn is_safe_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) && !name.chars().any(char::is_control)
}

pub fn clean_name(name: &str) -> String {
    let last = name.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("");
    last.chars()
        .map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// "Report.pdf", then "Report (2).pdf" and so on until `taken` says no.
pub fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (base, extension) = split_name(name);
    (2..).map(|number| format!("{base} ({number}){extension}")).find(|candidate| !taken(candidate)).unwrap()
}

/// A path in the folder that isn't used yet, so an export never overwrites a file.
pub fn free_path(folder: &Path, name: &str) -> PathBuf {
    folder.join(unique_name(name, |candidate| folder.join(candidate).exists()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name(r"C:\Users\me\a:b?.pdf"), "a_b_.pdf");
        assert_eq!(clean_name("../../x.txt"), "x.txt");
        assert!(!is_safe_name("..") && !is_safe_name("a/b") && is_safe_name("Résumé 2.docx"));
        assert_eq!(unique_name("a.b.pdf", |n| n == "a.b.pdf" || n == "a.b (2).pdf"), "a.b (3).pdf");
    }
}
