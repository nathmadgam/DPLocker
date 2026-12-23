package main

import (
	"path/filepath"
	"strings"
)

// Folders that stand in for USB drives. Only test builds (-tags dptest) can set this,
// so released builds always ask the system.
var fakeDrives []string

func isRemovableDrive(path string) bool {
	if fakeDrives == nil {
		return isUSBDrive(path)
	}
	for _, drive := range fakeDrives {
		if relative, err := filepath.Rel(drive, path); err == nil && relative != ".." && !strings.HasPrefix(relative, ".."+string(filepath.Separator)) {
			return true
		}
	}
	return false
}

func removableDrives() []driveInfo {
	if fakeDrives == nil {
		return usbDrives()
	}
	drives := []driveInfo{}
	for _, path := range fakeDrives {
		total, free := diskSpace(path)
		drives = append(drives, driveInfo{Path: path, Label: filepath.Base(path), Total: total, Free: free})
	}
	return drives
}
