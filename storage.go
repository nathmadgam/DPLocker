// Where a locker lives and which files it accepts.
package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

const (
	maxFileSizeMB    = 25
	trashFolder      = "Trash"
	dataFolder       = "DPLocker Data"
	legacyDataFolder = "Backup Data"
)

type category struct {
	Folder     string
	Extensions []string
}

// Allow-list on purpose: blocking known-bad extensions misses new ones.
var categories = []category{
	{"PDFs", []string{"pdf"}},
	{"Word Documents", []string{"doc", "docx", "odt", "rtf"}},
	{"Spreadsheets", []string{"xls", "xlsx", "ods", "csv"}},
	{"Presentations", []string{"ppt", "pptx", "odp"}},
	{"Text Files", []string{"txt", "md"}},
}

type fileEntry struct {
	Name     string
	Category string
	Month    string
	Size     int64
	Modified int64
}

type driveInfo struct {
	Path      string
	Label     string
	Total     uint64
	Free      uint64
	HasLocker bool
}

var (
	exeDirectory  string
	storageBase   string
	portable      bool
	storageMutex  sync.Mutex
	rootDirectory string
)

func categoryForName(name string) *category {
	extension := strings.ToLower(strings.TrimPrefix(filepath.Ext(name), "."))
	for index := range categories {
		for _, allowed := range categories[index].Extensions {
			if allowed == extension {
				return &categories[index]
			}
		}
	}
	return nil
}

// Rejects anything that could escape the backup folders (separators, "..").
func safeComponent(value string) bool {
	return value != "" && value != "." && value != ".." &&
		!strings.ContainsAny(value, `/\:*?"<>|`)
}

func cleanFileName(name string) string {
	name = filepath.Base(strings.ReplaceAll(name, `\`, "/"))
	replacer := strings.NewReplacer(":", "_", "*", "_", "?", "_", `"`, "_", "<", "_", ">", "_", "|", "_")
	return strings.TrimSpace(replacer.Replace(name))
}

func uniquePath(directory, name string) string {
	extension := filepath.Ext(name)
	base := strings.TrimSuffix(name, extension)
	candidate := filepath.Join(directory, name)
	for counter := 2; ; counter++ {
		if _, err := os.Stat(candidate); os.IsNotExist(err) {
			return candidate
		}
		candidate = filepath.Join(directory, fmt.Sprintf("%s (%d)%s", base, counter, extension))
	}
}

// Points DPLocker at the locker on base (a drive root or the portable exe's folder).
func useStorage(base string) error {
	storageMutex.Lock()
	defer storageMutex.Unlock()
	directory := filepath.Join(base, dataFolder)
	// Earlier builds used "Backup Data"; rename it so existing files and login carry over.
	if _, err := os.Stat(directory); os.IsNotExist(err) {
		os.Rename(filepath.Join(base, legacyDataFolder), directory)
	}
	if err := os.MkdirAll(directory, 0o755); err != nil {
		return err
	}
	hideFolder(directory)
	storageBase = base
	rootDirectory = directory
	adoptOldFolders()
	// 1.0.0 kept a web view cache here and could leave it behind after an update.
	os.RemoveAll(filepath.Join(directory, "WebView"))
	return nil
}

// One drive, or exactly one drive that already holds a locker, needs no question.
func preferredDrive(drives []driveInfo) string {
	if len(drives) == 1 {
		return drives[0].Path
	}
	withLocker := []string{}
	for _, drive := range drives {
		if hasLocker(drive.Path) {
			withLocker = append(withLocker, drive.Path)
		}
	}
	if len(withLocker) == 1 {
		return withLocker[0]
	}
	return ""
}

func hasLocker(base string) bool {
	for _, folder := range []string{dataFolder, legacyDataFolder} {
		if info, err := os.Stat(filepath.Join(base, folder)); err == nil && info.IsDir() {
			return true
		}
	}
	return false
}

// Earlier versions saved category folders straight next to the exe; move them
// into the hidden folder so existing backups keep showing up.
func adoptOldFolders() {
	folders := []string{trashFolder}
	for _, item := range categories {
		folders = append(folders, item.Folder)
	}
	for _, folder := range folders {
		oldPath := filepath.Join(storageBase, folder)
		newPath := filepath.Join(rootDirectory, folder)
		if info, err := os.Stat(oldPath); err != nil || !info.IsDir() {
			continue
		}
		if _, err := os.Stat(newPath); os.IsNotExist(err) {
			os.Rename(oldPath, newPath)
		}
	}
}

// Lists USB drives, marking the ones that already hold a locker.
func listDrives() []driveInfo {
	drives := removableDrives()
	for index := range drives {
		drives[index].HasLocker = hasLocker(drives[index].Path)
	}
	return drives
}
