// What the window can do with a file: add, open, export, rename, edit metadata.
// Plus the settings stored with the locker.
package main

import (
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"time"
)

const settingsFileName = "settings.json"

type appSettings struct {
	AutoClean           bool   `json:"autoClean"`
	WarningDismissed    bool   `json:"warningDismissed"`
	UpdateCheckDisabled bool   `json:"updateCheckDisabled"`
	SkippedVersion      string `json:"skippedVersion"`
	View                string `json:"view,omitempty"`
}

func settingsPath() string {
	return filepath.Join(rootDirectory, settingsFileName)
}

func loadSettings() appSettings {
	settings := appSettings{}
	if bytes, err := os.ReadFile(settingsPath()); err == nil {
		json.Unmarshal(bytes, &settings)
	}
	return settings
}

func saveSettings(settings appSettings) error {
	bytes, err := json.MarshalIndent(settings, "", "  ")
	if err != nil {
		return err
	}
	temporary := settingsPath() + ".tmp"
	if err := os.WriteFile(temporary, bytes, 0o600); err != nil {
		return err
	}
	return os.Rename(temporary, settingsPath())
}

// Cleans the name, checks type and size, then encrypts the file into the locker.
// Returns the stored name, which gets a number if it was already taken.
func addFile(path string) (saved string, cleaned bool, err error) {
	name := cleanFileName(filepath.Base(path))
	item := categoryForName(name)
	if item == nil || !safeComponent(name) {
		return "", false, errors.New("file type not allowed")
	}
	file, err := os.Open(path)
	if err != nil {
		return "", false, errors.New("could not read the file")
	}
	defer file.Close()
	if info, err := file.Stat(); err != nil || !info.Mode().IsRegular() {
		return "", false, errors.New("not a file")
	}
	content, err := io.ReadAll(io.LimitReader(file, maxFileSizeMB*1024*1024+1))
	if err != nil {
		return "", false, errors.New("could not read the file")
	}
	if int64(len(content)) > maxFileSizeMB*1024*1024 {
		return "", false, fmt.Errorf("larger than %d MB", maxFileSizeMB)
	}

	// Metadata is cleaned on a throwaway temp copy before anything is encrypted or stored.
	if loadSettings().AutoClean && metadataFormat(name) != "" {
		if temporary, err := os.CreateTemp("", "dpl-*"+filepath.Ext(name)); err == nil {
			path := temporary.Name()
			temporary.Write(content)
			temporary.Close()
			if writeMetadata(path, nil, true) == nil {
				if scrubbed, err := os.ReadFile(path); err == nil {
					content = scrubbed
					cleaned = true
				}
			}
			shredFile(path)
		}
	}

	entry, err := vaultAdd(name, item.Folder, time.Now().Format("2006-01"), content)
	if err != nil {
		return "", false, errors.New("could not save (drive full or removed?)")
	}
	return entry.Name, cleaned, nil
}

// A variable so tests can see what would open without starting other programs.
var openInSystem = launchFile

// Decrypts the file to a temporary copy and opens it in its default app. The temp copy
// is shredded a few minutes later. Edits are NOT saved back into the locker; the user
// re-adds an edited file.
func openEntry(entry fileEntry, trashed bool) error {
	content, err := readEntryContent(entry.Category, entry.Month, entry.Name, trashed)
	if err != nil {
		return errors.New("the file could not be read from the drive")
	}
	temporary, err := os.CreateTemp("", "dpl-open-*"+filepath.Ext(entry.Name))
	if err != nil {
		return errors.New("could not open a temporary copy")
	}
	path := temporary.Name()
	temporary.Write(content)
	temporary.Close()
	if err := openInSystem(path); err != nil {
		shredFile(path)
		return err
	}
	// The app needs the file to exist while it loads; shred it after a grace period.
	go func() {
		time.Sleep(5 * time.Minute)
		shredFile(path)
	}()
	return nil
}

// Writes a decrypted copy to a place the user picked.
func exportEntry(entry fileEntry, trashed bool, destination string) error {
	content, err := readEntryContent(entry.Category, entry.Month, entry.Name, trashed)
	if err != nil {
		return errors.New("the file could not be read from the drive")
	}
	return os.WriteFile(destination, content, 0o600)
}

func trashEntry(entry fileEntry) error {
	return setTrashed(entry.Category, entry.Month, entry.Name, false, true)
}

func restoreEntry(entry fileEntry) error {
	return setTrashed(entry.Category, entry.Month, entry.Name, true, false)
}

func deleteEntry(entry fileEntry) error {
	return purgeEntry(entry.Category, entry.Month, entry.Name)
}

// Renames an entry. The extension is kept so a file can't be renamed into a blocked
// type or out of its category.
func renameFile(entry fileEntry, wanted string) (string, error) {
	extension := filepath.Ext(entry.Name)
	base := strings.TrimSuffix(cleanFileName(wanted), filepath.Ext(wanted))
	if !strings.EqualFold(filepath.Ext(wanted), extension) {
		base = cleanFileName(wanted)
	}
	newName := strings.TrimSpace(base) + extension
	if !safeComponent(newName) || strings.TrimSpace(base) == "" {
		return "", errors.New("That name isn’t allowed.")
	}
	if newName == entry.Name {
		return entry.Name, nil
	}
	return renameEntry(entry.Category, entry.Month, entry.Name, newName)
}

func entryMetadata(entry fileEntry) (*metadataResult, error) {
	var result *metadataResult
	err := withDecryptedTemp(entry.Category, entry.Month, entry.Name, false, false, func(path string) error {
		parsed, parseErr := readMetadata(path)
		result = parsed
		return parseErr
	})
	return result, err
}

// Decrypts to a temp file, edits it, and re-encrypts the result back into the vault.
func saveEntryMetadata(entry fileEntry, fields map[string]string, clean bool) error {
	return withDecryptedTemp(entry.Category, entry.Month, entry.Name, false, true, func(path string) error {
		return writeMetadata(path, fields, clean)
	})
}

// The MIT license and the bundled libraries' licenses, which their terms require to
// ship with the binary.
//
//go:embed LICENSE
var licenseText string

//go:embed THIRD_PARTY_NOTICES.txt
var noticesText string
