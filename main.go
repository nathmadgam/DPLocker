// DPLocker: a portable, offline file locker for USB drives, with a native Qt window
// on Windows and Linux.
package main

import (
	"os"
	"path/filepath"

	qt "github.com/mappu/miqt/qt6"
)

const appVersion = "1.1.0"

func main() {
	executable, err := os.Executable()
	if err != nil {
		os.Exit(1)
	}
	exeDirectory = filepath.Dir(executable)
	finishPendingUpdate()
	os.RemoveAll(filepath.Join(localCacheDirectory(), "WebView"))

	qt.NewQApplication(os.Args)
	setUpApplication()
	if !chooseStorage() || !unlockLocker() {
		return
	}
	newMainWindow().show()
	qt.QApplication_Exec()
	lockVault()
}

// Locked files only ever live on a removable drive. Portable: the drive the program is on.
// Installed: a plugged-in USB drive, picked by the user if there are several.
func chooseStorage() bool {
	portable = isRemovableDrive(exeDirectory)
	if portable {
		if err := useStorage(exeDirectory); err != nil {
			showError(nil, "DPLocker couldn’t create its folder on this drive.", sentence(err.Error()))
			return false
		}
		return true
	}
	drives := listDrives()
	for len(drives) == 0 {
		if !askToPlugIn() {
			return false
		}
		drives = listDrives()
	}
	choice := preferredDrive(drives)
	if choice == "" {
		return pickDrive()
	}
	if err := useStorage(choice); err != nil {
		showError(nil, "DPLocker couldn’t open "+driveName(choice)+".", sentence(err.Error()))
		return false
	}
	return true
}
