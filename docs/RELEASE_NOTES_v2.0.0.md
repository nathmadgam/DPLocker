## DPLocker 2.0.0

Rewritten in Rust, with stronger protection for your locker.

### Before you update

The first time you unlock a locker with this version, DPLocker moves its key to the stronger protection. Your files, password and authenticator stay the same. After that, the locker opens only in DPLocker 2 or newer. Update DPLocker on every computer you use the drive with.

### What changed

Your authenticator key is encrypted now. Before, it sat in readable form on the drive.

Guessing your password is far slower. DPLocker uses Argon2id with 128 MB of memory for each guess, and no longer stores a separate password hash that was quicker to attack.

New passwords need at least 10 characters. A shorter one you already have still works, and DPLocker suggests changing it.

The lockout after wrong attempts survives a restart, and gets longer each time.

Temporary copies of files you open are removed when you lock or close DPLocker, not only after five minutes.

The windows use the system's own controls on Windows, and GTK 3 on Linux. The Windows program is a single file again, much smaller than before.

### Downloads

DPLocker-2.0.0-setup.exe is the Windows installer. DPLocker-2.0.0-portable.zip is the no-install version for Windows. DPLocker-2.0.0-linux-x86_64.tar.gz is for Linux and needs GTK 3 and a system from 2024 or newer. SHA256SUMS.txt lets you verify your download.

### Please note

There is no password recovery. If you lose your password or your authenticator, the files are gone. Keep a second copy of anything important.

Windows SmartScreen warns on first run until the app is code-signed. Click More info, then Run anyway.
