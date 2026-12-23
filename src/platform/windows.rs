use crate::storage::Drive;
use chrono::{DateTime, Datelike, Local, Timelike};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_SYSTEM,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const DRIVE_REMOVABLE: u32 = 2;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Hidden + system keeps the folder out of Explorer even when "show hidden items" is on.
pub fn hide_folder(path: &Path) {
    unsafe { SetFileAttributesW(wide(path).as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) };
}

/// "E:" for "E:\Folder\file".
pub fn drive_name(path: &Path) -> String {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => prefix.as_os_str().to_string_lossy().trim_start_matches(r"\\?\").to_string(),
        _ => String::new(),
    }
}

fn drive_root(path: &Path) -> Vec<u16> {
    wide(drive_name(path) + r"\")
}

/// Windows reports USB flash drives and SD cards as removable. Some USB SSDs and
/// enclosures report as fixed and are refused.
pub fn is_usb_drive(path: &Path) -> bool {
    unsafe { GetDriveTypeW(drive_root(path).as_ptr()) == DRIVE_REMOVABLE }
}

/// Total and free bytes, or zeros when the drive isn't ready.
pub fn disk_space(path: &Path) -> (u64, u64) {
    let (mut free, mut total) = (0, 0);
    let answered = unsafe { GetDiskFreeSpaceExW(drive_root(path).as_ptr(), &mut free, &mut total, null_mut()) };
    if answered == 0 {
        (0, 0)
    } else {
        (total, free)
    }
}

pub fn usb_drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|index| mask & (1 << index) != 0)
        .map(|index| PathBuf::from(format!(r"{}:\", (b'A' + index) as char)))
        .filter(|path| is_usb_drive(path))
        .filter_map(|path| {
            // An empty card reader slot is removable but has no size.
            let (total, free) = disk_space(&path);
            (total > 0).then(|| Drive { label: volume_label(&path), total, free, has_locker: false, path })
        })
        .collect()
}

fn volume_label(path: &Path) -> String {
    let mut name = [0u16; 261];
    let answered = unsafe {
        GetVolumeInformationW(drive_root(path).as_ptr(), name.as_mut_ptr(), name.len() as u32, null_mut(), null_mut(), null_mut(), null_mut(), 0)
    };
    if answered == 0 {
        String::new()
    } else {
        until_zero(&name)
    }
}

fn until_zero(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|&unit| unit == 0).next().unwrap_or_default())
}

/// Opens a file or web address in its default program.
pub fn launch(target: &str) -> Result<(), String> {
    let result = unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(target).as_ptr(), null(), null(), SW_SHOWNORMAL) };
    match result as usize {
        33.. => Ok(()),
        31 => Err("no program is set up to open this type of file".into()),
        _ => Err("Windows couldn’t open it".into()),
    }
}

/// Short date and time the way Windows is set to show them.
pub fn format_time(milliseconds: i64) -> String {
    let Some(utc) = DateTime::from_timestamp_millis(milliseconds) else { return String::new() };
    let local = utc.with_timezone(&Local);
    let time = SYSTEMTIME {
        wYear: local.year().clamp(1601, 30827) as u16,
        wMonth: local.month() as u16,
        wDayOfWeek: 0,
        wDay: local.day() as u16,
        wHour: local.hour() as u16,
        wMinute: local.minute() as u16,
        wSecond: local.second() as u16,
        wMilliseconds: 0,
    };
    let (mut day, mut clock) = ([0u16; 80], [0u16; 80]);
    unsafe {
        GetDateFormatEx(null(), DATE_SHORTDATE, &time, null(), day.as_mut_ptr(), day.len() as i32, null());
        GetTimeFormatEx(null(), TIME_NOSECONDS, &time, null(), clock.as_mut_ptr(), clock.len() as i32);
    }
    format!("{} {}", until_zero(&day), until_zero(&clock))
}
