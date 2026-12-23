//go:build dptest

package main

import (
	"os"
	"path/filepath"
)

// DPLOCKER_FAKE_DRIVES lists folders that stand in for USB drives.
func init() {
	fakeDrives = []string{}
	for _, path := range filepath.SplitList(os.Getenv("DPLOCKER_FAKE_DRIVES")) {
		if path != "" {
			fakeDrives = append(fakeDrives, path)
		}
	}
}
