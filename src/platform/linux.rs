use crate::storage::Drive;
use chrono::{DateTime, Local};
use std::collections::HashSet;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SYS_BLOCK: &str = "/sys/dev/block";

#[derive(Debug, PartialEq, Clone)]
pub struct Mount {
    /// "8:17", as the kernel numbers it.
    device: String,
    path: PathBuf,
    file_system: String,
    source: PathBuf,
    read_only: bool,
}

/// Linux has no hidden attribute, and a name starting with a dot would stop Windows
/// copies from finding the folder. The contents are encrypted either way.
pub fn hide_folder(_path: &Path) {}

/// mountinfo writes spaces and a few other characters in paths as octal codes.
fn unescape(text: &str) -> String {
    text.replace(r"\040", " ").replace(r"\011", "\t").replace(r"\012", "\n").replace(r"\134", "\\")
}

fn parse_mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let (before, after): (Vec<&str>, Vec<&str>) = (left.split_whitespace().collect(), right.split_whitespace().collect());
            Some(Mount {
                device: before.get(2)?.to_string(),
                path: unescape(before.get(4)?).into(),
                read_only: before.get(5)?.split(',').any(|option| option == "ro"),
                file_system: after.first()?.to_string(),
                source: unescape(after.get(1)?).into(),
            })
        })
        .collect()
}

fn mounts() -> Vec<Mount> {
    fs::read_to_string("/proc/self/mountinfo").map(|text| parse_mounts(&text)).unwrap_or_default()
}

/// The kernel marks USB sticks and SD cards as removable on the whole disk, so a
/// partition has to look at its parent. USB SSDs report fixed, as they do on Windows.
fn is_removable_device(sys: &Path, device: &str) -> bool {
    let Ok(mut folder) = fs::canonicalize(sys.join(device)) else { return false };
    if folder.join("partition").exists() {
        folder.pop();
    }
    fs::read_to_string(folder.join("removable")).is_ok_and(|flag| flag.trim() == "1")
}

/// The mount a path sits on is the longest matching one. Later ones win ties because
/// they are mounted on top.
fn mount_for<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    mounts.iter().filter(|mount| path.starts_with(&mount.path)).max_by_key(|mount| mount.path.components().count())
}

pub fn is_usb_drive(path: &Path) -> bool {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    mount_for(&mounts(), &path).is_some_and(|mount| is_removable_device(Path::new(SYS_BLOCK), &mount.device))
}

pub fn usb_drives() -> Vec<Drive> {
    let mut seen = HashSet::new();
    mounts()
        .into_iter()
        .filter(|mount| {
            let disc = matches!(mount.file_system.as_str(), "iso9660" | "udf");
            !mount.read_only && !disc && is_removable_device(Path::new(SYS_BLOCK), &mount.device) && seen.insert(mount.device.clone())
        })
        .map(|mount| {
            let (total, free) = disk_space(&mount.path);
            Drive { label: volume_label(&mount), total, free, has_locker: false, path: mount.path }
        })
        .collect()
}

fn volume_label(mount: &Mount) -> String {
    for link in fs::read_dir("/dev/disk/by-label").into_iter().flatten().flatten() {
        if fs::canonicalize(link.path()).is_ok_and(|target| target == mount.source) {
            return link.file_name().to_string_lossy().replace(r"\x20", " ");
        }
    }
    mount.path.file_name().unwrap_or(mount.path.as_os_str()).to_string_lossy().into_owned()
}

/// Total and free bytes, or zeros when the drive isn't ready.
#[allow(clippy::unnecessary_cast)]
pub fn disk_space(path: &Path) -> (u64, u64) {
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return (0, 0) };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return (0, 0);
    }
    let block = stat.f_frsize as u64;
    (stat.f_blocks as u64 * block, stat.f_bavail as u64 * block)
}

pub fn drive_name(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Opens a file or web address in the desktop's default program.
pub fn launch(target: &str) -> Result<(), String> {
    let mut child = Command::new("xdg-open")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "could not find a program to open this file (xdg-open is missing)")?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn format_time(milliseconds: i64) -> String {
    DateTime::from_timestamp_millis(milliseconds)
        .map(|time| time.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n\
        90 22 8:17 / /media/ana/My\\040Stick rw,nosuid shared:50 - vfat /dev/sdb1 rw\n\
        91 22 11:0 / /media/ana/Disc ro,nosuid - iso9660 /dev/sr0 ro\n\
        broken line\n";

    #[test]
    fn reads_the_mount_table() {
        let mounts = parse_mounts(SAMPLE);
        assert_eq!(mounts.len(), 3);
        assert_eq!(mounts[1].path, Path::new("/media/ana/My Stick"));
        assert!(mounts[2].read_only && !mounts[1].read_only);
        assert_eq!(mount_for(&mounts, Path::new("/media/ana/My Stick/DPLocker")).unwrap().device, "8:17");
        assert_eq!(mount_for(&mounts, Path::new("/media/ana/My Stick 2")).unwrap().device, "8:2");
    }

    #[test]
    fn asks_the_whole_disk_whether_it_is_removable() {
        let sys = std::env::temp_dir().join(format!("dplocker-sys-{}", std::process::id()));
        for (disk, flag, number) in [("sdb", "1\n", "8:17"), ("sda", "0\n", "8:2")] {
            let partition = sys.join("devices").join(disk).join(format!("{disk}1"));
            fs::create_dir_all(&partition).unwrap();
            fs::write(partition.join("partition"), "1").unwrap();
            fs::write(partition.parent().unwrap().join("removable"), flag).unwrap();
            std::os::unix::fs::symlink(&partition, sys.join(number)).unwrap();
        }
        assert!(is_removable_device(&sys, "8:17"));
        assert!(!is_removable_device(&sys, "8:2"));
        assert!(!is_removable_device(&sys, "9:9"));
        fs::remove_dir_all(&sys).unwrap();
    }
}
