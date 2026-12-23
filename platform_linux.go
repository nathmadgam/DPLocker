package main

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
)

const (
	mountInfoPath = "/proc/self/mountinfo"
	sysBlockPath  = "/sys/dev/block"
	labelsPath    = "/dev/disk/by-label"
)

type mountPoint struct {
	device     string // "8:17", as the kernel numbers it
	path       string
	fileSystem string
	source     string
	readOnly   bool
}

// Linux has no hidden attribute, and renaming the folder to start with a dot would stop
// Windows copies from finding it. The contents are encrypted either way.
func hideFolder(path string) {}

// mountinfo writes spaces and a few other characters in paths as octal codes.
func unescapeMountPath(value string) string {
	return strings.NewReplacer(`\040`, " ", `\011`, "\t", `\012`, "\n", `\134`, `\`).Replace(value)
}

func parseMounts(text string) []mountPoint {
	mounts := []mountPoint{}
	for _, line := range strings.Split(text, "\n") {
		left, right, found := strings.Cut(line, " - ")
		before, after := strings.Fields(left), strings.Fields(right)
		if !found || len(before) < 6 || len(after) < 2 {
			continue
		}
		readOnly := false
		for _, option := range strings.Split(before[5], ",") {
			readOnly = readOnly || option == "ro"
		}
		mounts = append(mounts, mountPoint{
			device: before[2], path: unescapeMountPath(before[4]),
			fileSystem: after[0], source: unescapeMountPath(after[1]), readOnly: readOnly,
		})
	}
	return mounts
}

func readMounts() []mountPoint {
	text, err := os.ReadFile(mountInfoPath)
	if err != nil {
		return nil
	}
	return parseMounts(string(text))
}

// The kernel marks USB sticks and SD cards as removable on the whole disk, so a
// partition has to look at its parent. USB SSDs report fixed, as they do on Windows.
func isRemovableDevice(sysRoot, device string) bool {
	directory, err := filepath.EvalSymlinks(filepath.Join(sysRoot, device))
	if err != nil {
		return false
	}
	if _, err := os.Stat(filepath.Join(directory, "partition")); err == nil {
		directory = filepath.Dir(directory)
	}
	flag, err := os.ReadFile(filepath.Join(directory, "removable"))
	return err == nil && strings.TrimSpace(string(flag)) == "1"
}

// The mount a path sits on is the one with the longest matching folder. Later entries
// win ties because they are mounted on top.
func mountFor(mounts []mountPoint, path string) (mountPoint, bool) {
	best, found := mountPoint{}, false
	for _, mount := range mounts {
		inside := mount.path == "/" || path == mount.path || strings.HasPrefix(path, mount.path+"/")
		if inside && (!found || len(mount.path) >= len(best.path)) {
			best, found = mount, true
		}
	}
	return best, found
}

func isUSBDrive(path string) bool {
	if resolved, err := filepath.EvalSymlinks(path); err == nil {
		path = resolved
	}
	mount, found := mountFor(readMounts(), path)
	return found && isRemovableDevice(sysBlockPath, mount.device)
}

func usbDrives() []driveInfo {
	drives := []driveInfo{}
	seen := map[string]bool{}
	for _, mount := range readMounts() {
		disc := mount.fileSystem == "iso9660" || mount.fileSystem == "udf"
		if seen[mount.device] || mount.readOnly || disc || !isRemovableDevice(sysBlockPath, mount.device) {
			continue
		}
		seen[mount.device] = true
		total, free := diskSpace(mount.path)
		drives = append(drives, driveInfo{Path: mount.path, Label: volumeLabel(mount), Total: total, Free: free})
	}
	return drives
}

func volumeLabel(mount mountPoint) string {
	links, _ := os.ReadDir(labelsPath)
	for _, link := range links {
		target, err := filepath.EvalSymlinks(filepath.Join(labelsPath, link.Name()))
		if err == nil && target == mount.source {
			return strings.ReplaceAll(link.Name(), `\x20`, " ")
		}
	}
	return filepath.Base(mount.path)
}

func diskSpace(path string) (total, free uint64) {
	var stat syscall.Statfs_t
	if syscall.Statfs(path, &stat) != nil {
		return 0, 0
	}
	return stat.Blocks * uint64(stat.Bsize), stat.Bavail * uint64(stat.Bsize)
}

func driveName(path string) string {
	return path
}

func localCacheDirectory() string {
	return filepath.Join(os.TempDir(), "DPLocker")
}

// Opens a file or web address in the desktop's default app.
func launchFile(path string) error {
	command := exec.Command("xdg-open", path)
	if err := command.Start(); err != nil {
		return errors.New("could not find a program to open this file (xdg-open is missing)")
	}
	go command.Wait()
	return nil
}
