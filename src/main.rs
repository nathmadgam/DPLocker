//! DPLocker: a portable, offline file locker for USB drives, with a native window on
//! Windows and Linux.
#![cfg_attr(windows, windows_subsystem = "windows")]

use dplocker::{ui, updater};

fn main() {
    let Ok(program) = std::env::current_exe() else { return };
    updater::finish_pending();
    let folder = program.parent().unwrap_or(&program).to_path_buf();
    let _ = wxdragon::main(move |app| {
        app.set_app_name("DPLocker");
        wxdragon::app::set_appearance(wxdragon::appearance::Appearance::System);
        ui::window::start(folder);
    });
}
