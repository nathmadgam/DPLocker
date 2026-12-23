package main

import (
	"os"
	"path/filepath"
	"testing"
)

func TestParseMounts(t *testing.T) {
	mounts := parseMounts(`22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
90 22 8:17 / /media/sample/My\040Stick rw,nosuid,nodev shared:50 - vfat /dev/sdb1 rw,uid=1000
91 22 11:0 / /media/sample/disc ro,nosuid shared:51 - iso9660 /dev/sr0 ro
broken line`)
	if len(mounts) != 3 {
		t.Fatalf("parsed %d mounts: %+v", len(mounts), mounts)
	}
	stick := mounts[1]
	if stick.path != "/media/sample/My Stick" || stick.device != "8:17" || stick.fileSystem != "vfat" || stick.source != "/dev/sdb1" || stick.readOnly {
		t.Errorf("stick: %+v", stick)
	}
	if !mounts[2].readOnly {
		t.Error("the disc should be read-only")
	}
	for path, want := range map[string]string{
		"/media/sample/My Stick/DPLocker": "8:17",
		"/media/sample/My Stick 2":        "8:2",
		"/home/sample":                    "8:2",
	} {
		if mount, found := mountFor(mounts, path); !found || mount.device != want {
			t.Errorf("%s is on %s, want %s", path, mount.device, want)
		}
	}
}

func TestIsRemovableDevice(t *testing.T) {
	root := t.TempDir()
	for name, removable := range map[string]string{"sda": "0", "sdb": "1"} {
		partition := filepath.Join(root, "disks", name, name+"1")
		os.MkdirAll(partition, 0o755)
		os.WriteFile(filepath.Join(partition, "partition"), []byte("1\n"), 0o644)
		os.WriteFile(filepath.Join(root, "disks", name, "removable"), []byte(removable+"\n"), 0o644)
	}
	os.Mkdir(filepath.Join(root, "block"), 0o755)
	os.Symlink("../disks/sda/sda1", filepath.Join(root, "block", "8:1"))
	os.Symlink("../disks/sdb/sdb1", filepath.Join(root, "block", "8:17"))
	os.Symlink("../disks/sdb", filepath.Join(root, "block", "8:16"))
	for device, want := range map[string]bool{"8:1": false, "8:17": true, "8:16": true, "9:9": false} {
		if got := isRemovableDevice(filepath.Join(root, "block"), device); got != want {
			t.Errorf("%s removable: %v, want %v", device, got, want)
		}
	}
}
