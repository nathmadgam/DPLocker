<div align="center">

<img src="docs/logo.svg" alt="DPLocker" width="96" height="96">

# DPLocker

A file locker for USB drives. Keep documents on a USB stick, encrypted behind a password and an authenticator code.

[![License: MIT](https://img.shields.io/badge/License-MIT-2563eb.svg)](LICENSE)
[![Platform: Windows and Linux](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-2563eb.svg)](#download)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-b7410e.svg)](https://www.rust-lang.org)
[![Offline](https://img.shields.io/badge/Runs-Offline-16a34a.svg)](#privacy)

A product by [DATAL Projects](https://datalprojects.com)

<img src="docs/screenshot-light.png#gh-light-mode-only" alt="DPLocker" width="820">
<img src="docs/screenshot-dark.png#gh-dark-mode-only" alt="DPLocker" width="820">

</div>

## What it is

DPLocker turns a USB stick into a private file locker. Your documents are encrypted on the drive. They open only after you enter a password and a 6-digit code from an authenticator app. It is an ordinary desktop program for Windows and Linux and works offline.

It fits the documents a small business or a person keeps on a USB stick. Invoices, contracts, reports, spreadsheets. It keeps them private if the stick is lost or shared.

<p align="center"><img src="docs/screenshot-linux.png" alt="DPLocker on Linux" width="620"><br>The same locker on Linux</p>

## Features

Encrypted at rest. Every file's contents and its name use AES-256-GCM. The key is locked with your password through Argon2id, which makes every guess cost 128 MB of memory and real time. A copy of the drive shows only random data, plus how many files there are and roughly how large.

Password plus authenticator lock. Works with any TOTP app or browser extension (Google Authenticator, Microsoft Authenticator, the Authenticator extension, and others). Five wrong attempts lock it for 30 seconds, then twice as long each time, also after a restart. Each code works once.

A standard desktop window. Menu bar, toolbar, folder list, a file list you can sort by any column, and a status bar with the free space on your drive. Drag files in, right-click for actions, switch to large icons, search by name, and restore files from Trash. On Windows 11 and most Linux desktops it follows the system's light or dark theme.

Export. Save a decrypted copy of one file or many wherever you choose.

Metadata cleaning. View, edit, or strip the author, title, company, comments, and edit history inside Word, Excel, PowerPoint, OpenDocument, and PDF files. For one file, a selection, or every file you add.

USB only. It refuses to run from a computer's internal drive, so files never land on a PC.

Optional update check. It looks on GitHub for a newer release. On Windows it installs one only when you choose, after checking the download against the release checksum. On Linux it opens the download page.

The same drive works on both systems. A locker made on Windows opens on Linux and the other way round. Lockers from DPLocker 1 open with the same password and authenticator, and move to the stronger protection the first time you unlock them. After that they need DPLocker 2 or newer.

## Download

Get the latest files from the [Releases](../../releases/latest) page.

| File | Use it when |
|------|-------------|
| `DPLocker-<version>-setup.exe` | You want to install DPLocker on a Windows PC. You get a Start-menu shortcut and an uninstaller. Files still live on a USB drive you pick. |
| `DPLocker-<version>-portable.zip` | You want no install on Windows. Unzip and copy `DPLocker.exe` onto any USB stick. |
| `DPLocker-<version>-linux-x86_64.tar.gz` | You use Linux. Unpack it and run `DPLocker`. It needs GTK 3 and a system from 2024 or newer, such as Ubuntu 24.04, Debian 13 or Fedora 40. |

Every release includes `SHA256SUMS.txt` so you verify your download.

Windows warns you on first run. The app is not code-signed yet, so SmartScreen shows "Windows protected your PC." Click More info, then Run anyway. The source is here for anyone who wants to read it or build it.

## How it works

1. Copy `DPLocker.exe` onto your USB stick, or install it and plug a stick in. On Linux, plug the stick in and run `DPLocker`.
2. On first run, set a password and scan the QR code with your authenticator app.
3. Drag files into the window or choose File > Add Files. They sort into folders by type and month, and get encrypted.
4. Every time you open DPLocker, you enter your password and the current code.

Files sit in a `DPLocker Data` folder on the USB drive (hidden on Windows). Opening a file writes a temporary decrypted copy to the computer's temp folder and opens it in its usual program. DPLocker overwrites and deletes that copy after five minutes, or when you lock or close it. If another program still has the file open, DPLocker tells you which one to close first. Edits do not save back on their own, so you re-add an edited file.

### Keyboard shortcuts

| Keys | Action |
|------|--------|
| Ctrl+O | Add files |
| Enter | Open |
| Ctrl+E | Export |
| F2 | Rename |
| Delete | Move to Trash |
| Shift+Delete | Delete permanently (in Trash) |
| Ctrl+R | Restore (in Trash) |
| Alt+Enter | Properties and metadata |
| Ctrl+F | Search |
| Ctrl+A | Select all |
| Ctrl+1, Ctrl+2 | Details, large icons |
| F5 | Refresh |
| Ctrl+L | Lock |
| Ctrl+Q | Exit |

## Privacy

DPLocker never connects to the internet except for the optional update check, which sends nothing about you. Your locker is never stored on the computer you plug into. The source is open so anyone confirms this.

## Security

What protects a lost or stolen drive is your password. The authenticator code is a second check inside DPLocker. It stops someone who saw your password from using the program, but a skilled attacker who copies the drive and also knows your password does not need the code. No offline program changes that. Use a long password. New passwords need at least 10 characters, and a few random words work well.

The password, the authenticator key and the file key are never stored in readable form, and the program holds no secret. Reading this source code or taking the program apart does not help anyone open a locker.

Overwriting a file on a flash drive or SSD does not always erase it, because the drive may write somewhere else. Treat a computer you do not trust as able to keep what you open on it.

Downloaded updates are checked against the release checksum. They are not signed yet.

Found a problem? Open an issue, or write to DATAL Projects through [datalprojects.com](https://datalprojects.com) if it should stay private.

## Important limits

There is no password recovery. If you lose your password or your authenticator, DPLocker can no longer open the files. No one recovers them, including you. Write your password down somewhere safe.

Keep a second copy. A USB stick fails or gets lost. DPLocker is a convenient locker, not a backup.

Some USB SSDs report as fixed disks. DPLocker does not accept those.

Metadata cleaning does not cover names inside Word comments or tracked changes, the old `.doc`, `.xls`, and `.ppt` formats, or password-protected PDFs.

## Build from source

```sh
./build.sh
```

Run it on Linux for the Linux package, or in an [MSYS2](https://www.msys2.org) UCRT64 shell on Windows for the portable zip and the installer. The notes at the top of [build.sh](build.sh) list what each one needs. Outputs land in `dist/`. The first build compiles wxWidgets and takes several minutes.

The tests drive the real windows against throwaway lockers with made-up files:

```sh
cargo test --features dptest
```

## Tech

Rust, with native windows through [wxWidgets](https://www.wxwidgets.org) and [wxDragon](https://github.com/AllenDang/wxDragon): the system's own controls on Windows, GTK 3 on Linux. Encryption comes from the [RustCrypto](https://github.com/RustCrypto) projects, PDF metadata from [lopdf](https://github.com/J-F-Liu/lopdf), and the authenticator QR code from [qrcodegen](https://www.nayuki.io/page/qr-code-generator-library). Third-party licenses sit in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

## License

[MIT](LICENSE), 2026 DATAL Projects. The DPLocker name and logo belong to DATAL Projects.
