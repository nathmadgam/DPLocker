DPLocker for Linux
by DATAL Projects, https://datalprojects.com

1. Install GTK 3 if your system doesn't have it (Ubuntu/Debian: sudo apt install libgtk-3-0).
2. Plug in your USB flash drive and let your desktop mount it.
3. Run ./DPLocker. It finds the USB drive, or asks which one if there are several.
4. Set a password and link an authenticator app the first time.

Your files are encrypted in a "DPLocker Data" folder on the USB drive. The same drive
opens on Windows with the Windows version of DPLocker.
Without your password they cannot be read, even by copying the drive.

Don't lose your files:
- Keep a second copy of anything important somewhere else.
- Eject the USB drive before unplugging it.
- There is no password recovery. Keep your password and authenticator safe.

Needs a 64-bit PC with GTK 3 and glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40). DPLocker is open source under the MIT License;
see LICENSE.txt. Third-party software is listed in THIRD_PARTY_NOTICES.txt.
