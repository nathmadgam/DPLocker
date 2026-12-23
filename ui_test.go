//go:build dptest

// Drives the real windows against throwaway lockers in temporary folders.
// Run with: go test -tags dptest (Windows static builds add windowsqtstatic).
// Set DPLOCKER_SHOTS to a folder and DPLOCKER_SHOT_COMMAND to a program that takes a
// window id and a file name to save screenshots along the way.
package main

import (
	"bytes"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"
	"unsafe"

	qt "github.com/mappu/miqt/qt6"
	"github.com/mappu/miqt/qt6/mainthread"
)

const (
	oldPassword = "throwaway-1.0.0"
	oldSecret   = "BCK6E22UKTKTDZTJMKFURX4IBU7PAGUE"
	newPassword = "made-up-password"
)

func init() { runtime.LockOSThread() }

func TestMain(m *testing.M) {
	qt.NewQApplication([]string{"dplocker-test"})
	setUpApplication()
	code := 1
	go func() {
		code = m.Run()
		mainthread.Start(func() { qt.QCoreApplication_Exit() })
	}()
	qt.QApplication_Exec()
	os.Exit(code)
}

func onUI(work func()) { mainthread.Wait(work) }

func waitFor(t *testing.T, what string, ready func() bool) {
	t.Helper()
	for deadline := time.Now().Add(20 * time.Second); time.Now().Before(deadline); time.Sleep(15 * time.Millisecond) {
		done := false
		onUI(func() { done = ready() })
		if done {
			return
		}
	}
	title := "no dialog"
	onUI(func() {
		if modal := qt.QApplication_ActiveModalWidget(); modal != nil {
			title = modal.WindowTitle() + ": " + visibleText(modal.QObject)
		}
	})
	t.Fatalf("timed out waiting for %s (showing %s)", what, title)
}

func visibleText(object *qt.QObject) string {
	text := ""
	if object.Inherits("QLabel") {
		if label := qt.UnsafeNewQLabel(object.UnsafePointer()); label.IsVisible() {
			text += label.Text() + " | "
		}
	}
	for _, child := range object.Children() {
		text += visibleText(child)
	}
	return text
}

func find(object *qt.QObject, name string) unsafe.Pointer {
	for _, child := range object.Children() {
		if child.ObjectName() == name {
			return child.UnsafePointer()
		}
		if found := find(child, name); found != nil {
			return found
		}
	}
	return nil
}

// The dialog in front, once its title starts with the given text.
type shownDialog struct {
	t      *testing.T
	widget *qt.QWidget
}

func dialog(t *testing.T, title string) shownDialog {
	t.Helper()
	result := shownDialog{t: t}
	waitFor(t, "dialog "+title, func() bool {
		modal := qt.QApplication_ActiveModalWidget()
		if modal == nil || !strings.HasPrefix(modal.WindowTitle(), title) || !modal.IsEnabled() {
			return false
		}
		result.widget = modal
		return true
	})
	return result
}

func (d shownDialog) typeIn(name, text string) {
	d.t.Helper()
	found := false
	onUI(func() {
		if field := find(d.widget.QObject, name); field != nil {
			line := qt.UnsafeNewQLineEdit(field)
			line.SetText(text)
			found = true
		}
	})
	if !found {
		d.t.Fatalf("no field %s", name)
	}
}

func (d shownDialog) read(name string) (text string) {
	onUI(func() {
		if field := find(d.widget.QObject, name); field != nil {
			text = qt.UnsafeNewQLineEdit(field).Text()
		}
	})
	return text
}

func button(object *qt.QObject, text string) *qt.QAbstractButton {
	for _, child := range object.Children() {
		if child.Inherits("QAbstractButton") {
			candidate := qt.UnsafeNewQAbstractButton(child.UnsafePointer())
			if strings.ReplaceAll(candidate.Text(), "&", "") == text {
				return candidate
			}
		}
		if found := button(child, text); found != nil {
			return found
		}
	}
	return nil
}

// Clicks without waiting, because the click may open another dialog.
func (d shownDialog) click(text string) {
	d.t.Helper()
	var target *qt.QAbstractButton
	onUI(func() { target = button(d.widget.QObject, text) })
	if target == nil {
		d.t.Fatalf("no button %q", text)
	}
	mainthread.Start(func() { target.Click() })
}

func (d shownDialog) expectError(name, part string) {
	d.t.Helper()
	waitFor(d.t, "message "+part, func() bool {
		label := qt.UnsafeNewQLabel(find(d.widget.QObject, name))
		return label.IsVisible() && d.widget.IsEnabled() && strings.Contains(label.Text(), part)
	})
}

func (d shownDialog) expectText(part string) {
	d.t.Helper()
	waitFor(d.t, "text "+part, func() bool { return strings.Contains(visibleText(d.widget.QObject), part) })
}

func noDialog(t *testing.T) {
	t.Helper()
	waitFor(t, "dialogs to close", func() bool { return qt.QApplication_ActiveModalWidget() == nil })
}

func shot(t *testing.T, name string, widget *qt.QWidget) {
	folder, command := os.Getenv("DPLOCKER_SHOTS"), os.Getenv("DPLOCKER_SHOT_COMMAND")
	if folder == "" || command == "" {
		return
	}
	time.Sleep(350 * time.Millisecond)
	id := ""
	onUI(func() { id = fmt.Sprint(uint64(widget.WinId())) })
	arguments := append(strings.Fields(command), id, filepath.Join(folder, name+".png"))
	if output, err := exec.Command(arguments[0], arguments[1:]...).CombinedOutput(); err != nil {
		t.Logf("screenshot %s: %v %s", name, err, output)
	}
}

func codeNow(secret string) string { return totpCode(secret, time.Now().Unix()/totpPeriodSeconds) }

// Codes can't be reused, and waiting 30 seconds for each step would be slow.
func allowReuse() {
	authMutex.Lock()
	lastUsedStep, failedAttempts, lockedUntil = 0, 0, time.Time{}
	authMutex.Unlock()
}

func useDrive(t *testing.T, name string) string {
	t.Helper()
	drive := filepath.Join(t.TempDir(), name)
	if err := os.MkdirAll(drive, 0o755); err != nil {
		t.Fatal(err)
	}
	allowReuse()
	lockVault()
	fakeDrives = []string{drive}
	return drive
}

func prepare(t *testing.T, drive string) {
	t.Helper()
	if err := useStorage(drive); err != nil {
		t.Fatal(err)
	}
	settings := loadSettings()
	settings.UpdateCheckDisabled = true
	if err := saveSettings(settings); err != nil {
		t.Fatal(err)
	}
}

// Opens a copy of the locker DPLocker 1.0.0 made and returns the main window.
func openOldLocker(t *testing.T) *mainWindow {
	t.Helper()
	drive := useDrive(t, "USB Drive")
	if err := os.CopyFS(filepath.Join(drive, "DPLocker Data"), os.DirFS("testdata/locker-1.0.0")); err != nil {
		t.Fatal(err)
	}
	prepare(t, drive)
	if err := login(oldPassword, codeNow(oldSecret)); err != nil {
		t.Fatal(err)
	}
	return openWindow(t)
}

func openWindow(t *testing.T) *mainWindow {
	t.Helper()
	var main *mainWindow
	onUI(func() {
		main = newMainWindow()
		main.show()
	})
	t.Cleanup(func() {
		if t.Failed() {
			return // A dialog may still be open on top of it.
		}
		onUI(func() { main.window.Hide(); main.window.DeleteLater() })
	})
	return main
}

func (main *mainWindow) trigger(action *qt.QAction) {
	mainthread.Start(func() { action.Trigger() })
}

func menuAction(t *testing.T, main *mainWindow, name string) *qt.QAction {
	t.Helper()
	var action *qt.QAction
	onUI(func() {
		for _, candidate := range main.window.QObject.Children() {
			if candidate.ObjectName() == name && candidate.Inherits("QAction") {
				action = qt.UnsafeNewQAction(candidate.UnsafePointer())
			}
		}
	})
	if action == nil {
		t.Fatalf("no action %s", name)
	}
	return action
}

func listed(main *mainWindow) []string {
	names := []string{}
	onUI(func() {
		for row := 0; row < main.proxy.RowCount(qt.NewQModelIndex()); row++ {
			names = append(names, main.proxy.Index(row, 0, qt.NewQModelIndex()).Data().ToString())
		}
	})
	return names
}

func pickFolder(t *testing.T, main *mainWindow, name string) {
	t.Helper()
	onUI(func() {
		for row := 0; row < main.folders.Count(); row++ {
			if main.folders.Item(row).Data(entryRole).ToString() == name {
				main.folders.SetCurrentRow(row)
			}
		}
	})
}

func pick(t *testing.T, main *mainWindow, names ...string) {
	t.Helper()
	count := 0
	onUI(func() {
		selection := main.details.SelectionModel()
		selection.ClearSelection()
		for row := 0; row < main.proxy.RowCount(qt.NewQModelIndex()); row++ {
			index := main.proxy.Index(row, 0, qt.NewQModelIndex())
			for _, name := range names {
				if index.Data().ToString() == name {
					selection.Select(index, qt.QItemSelectionModel__Select|qt.QItemSelectionModel__Rows)
					count++
				}
			}
		}
	})
	if count != len(names) {
		t.Fatalf("found %d of %v in %v", count, names, listed(main))
	}
}

func idle(t *testing.T, main *mainWindow) {
	t.Helper()
	waitFor(t, "work to finish", func() bool { return !main.busy })
}

func expectListed(t *testing.T, main *mainWindow, name string, want bool) {
	t.Helper()
	found := false
	for _, listedName := range listed(main) {
		found = found || listedName == name
	}
	if found != want {
		t.Fatalf("%s listed: %v, want %v (%v)", name, found, want, listed(main))
	}
}

func sample(name string) string { return filepath.Join("testdata", "files", name) }

func TestFirstRunCreatesLocker(t *testing.T) {
	drive := useDrive(t, "USB Drive")
	prepare(t, drive)
	unlocked := make(chan bool, 1)
	mainthread.Start(func() { unlocked <- unlockLocker() })
	setup := dialog(t, "Set Up DPLocker")
	shot(t, "setup", setup.widget)
	secret := strings.ReplaceAll(setup.read("linkKey"), " ", "")
	setup.typeIn("password", newPassword)
	setup.typeIn("repeat", "different")
	setup.typeIn("code", codeNow(secret))
	setup.click("Create Locker")
	setup.expectError("setupError", "don’t match")
	setup.typeIn("repeat", newPassword)
	setup.typeIn("code", "000000")
	setup.click("Create Locker")
	setup.expectError("setupError", "code doesn’t match")
	if isConfigured() {
		t.Fatal("a wrong code created a locker")
	}
	setup.typeIn("code", codeNow(secret))
	setup.click("Create Locker")
	if !<-unlocked {
		t.Fatal("setup didn’t open the locker")
	}
	main := openWindow(t)
	onUI(func() {
		if main.pages.CurrentIndex() != pageEmpty {
			t.Error("an empty locker should say how to add files")
		}
	})
	mainthread.Start(func() { main.addFiles([]string{sample("Client Contract.docx")}) })
	waitFor(t, "added file", func() bool { return !main.busy && len(main.files) == 1 })
	plain, _ := os.ReadFile(sample("Client Contract.docx"))
	filepath.WalkDir(drive, func(path string, entry os.DirEntry, err error) error {
		if err == nil && !entry.IsDir() {
			content, _ := os.ReadFile(path)
			if bytes.Contains(content, plain[:64]) || bytes.Contains(content, []byte("Client Contract")) {
				t.Errorf("%s holds readable content", path)
			}
		}
		return nil
	})
	allowReuse()
	lockVault()
	if err := login(newPassword, codeNow(secret)); err != nil {
		t.Fatalf("the new locker didn’t open again: %v", err)
	}
}

func TestUnlock(t *testing.T) {
	drive := useDrive(t, "USB Drive")
	if err := os.CopyFS(filepath.Join(drive, "DPLocker Data"), os.DirFS("testdata/locker-1.0.0")); err != nil {
		t.Fatal(err)
	}
	prepare(t, drive)
	unlocked := make(chan bool, 1)
	mainthread.Start(func() { unlocked <- unlockLocker() })
	unlock := dialog(t, "Unlock DPLocker")
	shot(t, "unlock", unlock.widget)
	try := func(password, code, message string) {
		t.Helper()
		onUI(func() { setError(qt.UnsafeNewQLabel(find(unlock.widget.QObject, "unlockError")), "") })
		unlock.typeIn("password", password)
		unlock.typeIn("code", code)
		unlock.click("Unlock")
		unlock.expectError("unlockError", message)
	}
	try("wrong password", codeNow(oldSecret), "Wrong password or code")
	shot(t, "unlock-wrong", unlock.widget)
	try(oldPassword, "000000", "Wrong password or code")
	if vaultData != nil || masterKey != nil {
		t.Fatal("files are readable without unlocking")
	}
	// A code that already worked is refused.
	code := codeNow(oldSecret)
	if err := login(oldPassword, code); err != nil {
		t.Fatal(err)
	}
	lockVault()
	try(oldPassword, code, "already used")
	for attempt := 0; attempt < maxFailedAttempts; attempt++ {
		registerFailure()
	}
	try(oldPassword, codeNow(oldSecret), "Too many attempts")
	allowReuse()
	unlock.typeIn("password", oldPassword)
	unlock.typeIn("code", codeNow(oldSecret))
	mainthread.Start(func() {
		// Enter must unlock, not press Cancel.
		enter := qt.NewQKeyEvent(qt.QEvent__KeyPress, int(qt.Key_Return), qt.NoModifier)
		qt.QCoreApplication_SendEvent(qt.UnsafeNewQObject(find(unlock.widget.QObject, "code")), enter.QEvent)
	})
	if !<-unlocked {
		t.Fatal("the right password didn’t open the 1.0.0 locker")
	}
}

func TestUnlockCancelled(t *testing.T) {
	drive := useDrive(t, "USB Drive")
	if err := os.CopyFS(filepath.Join(drive, "DPLocker Data"), os.DirFS("testdata/locker-1.0.0")); err != nil {
		t.Fatal(err)
	}
	prepare(t, drive)
	unlocked := make(chan bool, 1)
	mainthread.Start(func() { unlocked <- unlockLocker() })
	dialog(t, "Unlock DPLocker").click("Cancel")
	if <-unlocked {
		t.Fatal("Cancel opened the locker")
	}
}

func TestOldLockerContents(t *testing.T) {
	main := openOldLocker(t)
	if names := listed(main); len(names) != 5 {
		t.Fatalf("expected the 5 files from 1.0.0, got %v", names)
	}
	for _, name := range []string{"Client Contract.docx", "Budget 2026.xlsx", "Invoice 0042.pdf", "Meeting Notes.txt"} {
		pick(t, main, name)
		destination := filepath.Join(t.TempDir(), name)
		pickExportFile = func(_ *qt.QWidget, suggested string) string {
			if suggested != name {
				t.Errorf("suggested %s for %s", suggested, name)
			}
			return destination
		}
		main.trigger(main.export)
		waitFor(t, "export of "+name, func() bool { _, err := os.Stat(destination); return err == nil && !main.busy })
		got, _ := os.ReadFile(destination)
		want, _ := os.ReadFile(sample(name))
		if !bytes.Equal(got, want) {
			t.Errorf("%s from the 1.0.0 locker differs from the original", name)
		}
	}
	pickFolder(t, main, viewTrash)
	expectListed(t, main, "Supplier List.csv", true)
}

func TestExportSeveral(t *testing.T) {
	main := openOldLocker(t)
	folder := t.TempDir()
	os.WriteFile(filepath.Join(folder, "Meeting Notes.txt"), []byte("already here"), 0o600)
	pickExportFolder = func(*qt.QWidget) string { return folder }
	onUI(func() { main.currentView().SelectAll() })
	main.trigger(main.export)
	waitFor(t, "exports", func() bool { files, _ := os.ReadDir(folder); return len(files) == 6 && !main.busy })
	if kept, _ := os.ReadFile(filepath.Join(folder, "Meeting Notes.txt")); string(kept) != "already here" {
		t.Error("export replaced a file that was already there")
	}
}

func TestAddAndReject(t *testing.T) {
	main := openOldLocker(t)
	bad := t.TempDir()
	os.WriteFile(filepath.Join(bad, "blocked.exe"), []byte("not a program"), 0o600)
	os.WriteFile(filepath.Join(bad, "too big.txt"), make([]byte, maxFileSizeMB*1024*1024+1), 0o600)
	os.Mkdir(filepath.Join(bad, "Folder.pdf"), 0o700)
	pickFilesToAdd = func(*qt.QWidget) []string {
		return []string{sample("Quarterly Review.pptx"), filepath.Join(bad, "blocked.exe"), sample("Workshop Notes.odt"),
			filepath.Join(bad, "too big.txt"), filepath.Join(bad, "Folder.pdf"), sample("Project Proposal.pdf")}
	}
	main.trigger(main.add)
	problems := dialog(t, "DPLocker")
	problems.expectText("3 files had problems")
	problems.expectText("blocked.exe")
	problems.expectText("too big.txt")
	shot(t, "rejected", problems.widget)
	problems.click("OK")
	noDialog(t)
	if names := listed(main); len(names) != 8 {
		t.Fatalf("expected 8 files, got %v", names)
	}
	pickFolder(t, main, "Presentations")
	expectListed(t, main, "Quarterly Review.pptx", true)
	if names := listed(main); len(names) != 1 {
		t.Errorf("the folder shows other files: %v", names)
	}
}

func TestDropFiles(t *testing.T) {
	main := openOldLocker(t)
	mainthread.Start(func() {
		file, _ := filepath.Abs(sample("Project Proposal.pdf"))
		data := qt.NewQMimeData()
		data.SetUrls([]qt.QUrl{*qt.QUrl_FromLocalFile(file)})
		target := main.details.Viewport().QObject
		enter := qt.NewQDragEnterEvent(qt.NewQPoint2(20, 20), qt.CopyAction, data, qt.LeftButton, qt.NoModifier)
		qt.QCoreApplication_SendEvent(target, enter.QEvent)
		drop := qt.NewQDropEvent(qt.NewQPointF3(20, 20), qt.CopyAction, data, qt.LeftButton, qt.NoModifier)
		qt.QCoreApplication_SendEvent(target, drop.QEvent)
	})
	waitFor(t, "dropped file", func() bool { return !main.busy && len(main.files) == 6 })
	expectListed(t, main, "Project Proposal.pdf", true)
}

func TestContextMenu(t *testing.T) {
	main := openOldLocker(t)
	entries := func() string {
		t.Helper()
		text := ""
		mainthread.Start(func() { main.contextMenu(main.window.MapToGlobalWithQPoint(qt.NewQPoint2(400, 300))) })
		waitFor(t, "right-click menu", func() bool { return qt.QApplication_ActivePopupWidget() != nil })
		onUI(func() {
			menu := qt.QApplication_ActivePopupWidget()
			for _, action := range menu.Actions() {
				text += action.Text() + ";"
			}
			menu.Close()
		})
		return strings.ReplaceAll(text, "&", "")
	}
	if text := entries(); !strings.Contains(text, "Add Files") {
		t.Errorf("empty area offers %s", text)
	}
	pick(t, main, "Invoice 0042.pdf")
	if text := entries(); !strings.Contains(text, "Export") || !strings.Contains(text, "Move to Trash") {
		t.Errorf("a file offers %s", text)
	}
	pickFolder(t, main, viewTrash)
	pick(t, main, "Supplier List.csv")
	if text := entries(); !strings.Contains(text, "Restore") || strings.Contains(text, "Move to Trash") {
		t.Errorf("Trash offers %s", text)
	}
}

func TestOpen(t *testing.T) {
	main := openOldLocker(t)
	opened := make(chan string, 1)
	openInSystem = func(path string) error { opened <- path; return nil }
	defer func() { openInSystem = launchFile }()
	pick(t, main, "Meeting Notes.txt")
	main.trigger(main.open)
	path := <-opened
	defer os.Remove(path)
	got, _ := os.ReadFile(path)
	want, _ := os.ReadFile(sample("Meeting Notes.txt"))
	if !bytes.Equal(got, want) || filepath.Ext(path) != ".txt" {
		t.Errorf("opened %s with other content", path)
	}
	idle(t, main)
}

func TestRenameTrashRestoreDelete(t *testing.T) {
	main := openOldLocker(t)
	pick(t, main, "Meeting Notes (2).txt")
	main.trigger(main.rename)
	rename := dialog(t, "Rename")
	rename.typeIn("newName", "Weekly Notes")
	rename.click("OK")
	noDialog(t)
	expectListed(t, main, "Weekly Notes.txt", true)

	pick(t, main, "Weekly Notes.txt", "Budget 2026.xlsx")
	main.trigger(main.remove)
	waitFor(t, "move to Trash", func() bool { return !main.busy && len(main.trash) == 3 })
	expectListed(t, main, "Weekly Notes.txt", false)
	pickFolder(t, main, viewTrash)
	shot(t, "trash", main.window.QWidget)
	onUI(func() {
		if !main.restore.IsVisible() || main.remove.IsVisible() || main.rename.IsEnabled() {
			t.Error("Trash should offer Restore and Delete, not Move to Trash or Rename")
		}
	})
	pick(t, main, "Budget 2026.xlsx")
	main.trigger(main.restore)
	waitFor(t, "restore", func() bool { return !main.busy && len(main.trash) == 2 })

	pick(t, main, "Weekly Notes.txt")
	main.trigger(main.purge)
	dialog(t, "DPLocker").click("Cancel")
	noDialog(t)
	expectListed(t, main, "Weekly Notes.txt", true)
	main.trigger(main.purge)
	dialog(t, "DPLocker").click("Delete")
	waitFor(t, "delete", func() bool { return !main.busy && len(main.trash) == 1 })
	blobs, _ := os.ReadDir(filepath.Join(rootDirectory, "store"))
	if len(blobs) != 5 {
		t.Errorf("%d encrypted files left, want 5", len(blobs))
	}
}

func TestMetadata(t *testing.T) {
	main := openOldLocker(t)
	pick(t, main, "Client Contract.docx")
	mainthread.Start(func() { main.showSelectedProperties(true) })
	properties := dialog(t, "Client Contract.docx Properties")
	waitFor(t, "metadata", func() bool { return find(properties.widget.QObject, "field-author") != nil })
	shot(t, "metadata", properties.widget)
	properties.typeIn("field-author", "Test Author")
	properties.typeIn("fileName", "Signed Contract")
	properties.click("OK")
	noDialog(t)
	expectListed(t, main, "Signed Contract.docx", true)
	entryNamed := func(name string) fileEntry {
		for _, entry := range vaultList(false) {
			if entry.Name == name {
				return entry
			}
		}
		t.Fatalf("no %s", name)
		return fileEntry{}
	}
	if result, err := entryMetadata(entryNamed("Signed Contract.docx")); err != nil || result.Fields["author"] != "Test Author" {
		t.Fatalf("author not saved: %+v %v", result, err)
	}
	pick(t, main, "Signed Contract.docx", "Budget 2026.xlsx")
	main.trigger(main.cleanMetadata)
	dialog(t, "DPLocker").click("Remove Metadata")
	noDialog(t)
	idle(t, main)
	for _, name := range []string{"Signed Contract.docx", "Budget 2026.xlsx"} {
		if result, err := entryMetadata(entryNamed(name)); err != nil || result.Fields["author"] != "" {
			t.Errorf("%s still has an author: %+v %v", name, result, err)
		}
	}
	// A type without metadata explains itself instead of showing an empty form.
	pick(t, main, "Meeting Notes.txt")
	mainthread.Start(func() { main.showSelectedProperties(true) })
	plain := dialog(t, "Meeting Notes.txt Properties")
	waitFor(t, "note", func() bool {
		text := qt.UnsafeNewQLabel(find(plain.widget.QObject, "metadataStatus")).Text()
		return text != "" && !strings.HasPrefix(text, "Reading")
	})
	plain.click("Cancel")
	noDialog(t)
}

func TestSettings(t *testing.T) {
	main := openOldLocker(t)
	main.trigger(menuAction(t, main, "settings"))
	settings := dialog(t, "Settings")
	shot(t, "settings", settings.widget)
	onUI(func() {
		qt.UnsafeNewQCheckBox(find(settings.widget.QObject, "autoClean")).SetChecked(true)
		qt.UnsafeNewQCheckBox(find(settings.widget.QObject, "reminder")).SetChecked(false)
	})
	settings.click("OK")
	noDialog(t)
	if saved := loadSettings(); !saved.AutoClean || !saved.WarningDismissed || !saved.UpdateCheckDisabled {
		t.Fatalf("settings not saved: %+v", saved)
	}
	onUI(func() {
		if main.reminder.IsVisible() {
			t.Error("the reminder is still showing")
		}
	})
	mainthread.Start(func() { main.addFiles([]string{sample("Onboarding Checklist.docx")}) })
	waitFor(t, "added file", func() bool { return !main.busy && len(main.files) == 6 })
	for _, entry := range vaultList(false) {
		if entry.Name == "Onboarding Checklist.docx" {
			if result, err := entryMetadata(entry); err != nil || result.Fields["author"] != "" {
				t.Errorf("metadata wasn’t removed on adding: %+v %v", result, err)
			}
		}
	}
}

func TestChangePassword(t *testing.T) {
	main := openOldLocker(t)
	allowReuse()
	main.trigger(menuAction(t, main, "changePassword"))
	change := dialog(t, "Change Password")
	shot(t, "change-password", change.widget)
	change.typeIn("current", "wrong")
	change.typeIn("next", newPassword)
	change.typeIn("repeat", newPassword)
	change.typeIn("code", codeNow(oldSecret))
	change.click("Change Password")
	change.expectError("formError", "Wrong password or code")
	change.typeIn("current", oldPassword)
	change.typeIn("repeat", "other")
	change.click("Change Password")
	change.expectError("formError", "don’t match")
	change.typeIn("repeat", newPassword)
	change.click("Change Password")
	dialog(t, "DPLocker").click("OK")
	noDialog(t)
	lockVault()
	allowReuse()
	if login(oldPassword, codeNow(oldSecret)) == nil {
		t.Error("the old password still works")
	}
	allowReuse()
	if err := login(newPassword, codeNow(oldSecret)); err != nil {
		t.Errorf("the new password doesn’t work: %v", err)
	}
}

func TestLinkNewAuthenticator(t *testing.T) {
	main := openOldLocker(t)
	main.trigger(menuAction(t, main, "relink"))
	link := dialog(t, "Link New Authenticator")
	shot(t, "relink", link.widget)
	secret := strings.ReplaceAll(link.read("linkKey"), " ", "")
	if secret == oldSecret || len(secret) != 32 {
		t.Fatalf("unexpected key %s", secret)
	}
	link.typeIn("password", oldPassword)
	link.typeIn("code", codeNow(oldSecret))
	link.click("Switch Authenticator")
	link.expectError("formError", "doesn’t match")
	link.typeIn("code", codeNow(secret))
	link.click("Switch Authenticator")
	dialog(t, "DPLocker").click("OK")
	noDialog(t)
	lockVault()
	allowReuse()
	if login(oldPassword, codeNow(oldSecret)) == nil {
		t.Error("the old authenticator still works")
	}
	allowReuse()
	if err := login(oldPassword, codeNow(secret)); err != nil {
		t.Errorf("the new authenticator doesn’t work: %v", err)
	}
}

func TestLock(t *testing.T) {
	main := openOldLocker(t)
	main.trigger(main.lock)
	unlock := dialog(t, "Unlock DPLocker")
	onUI(func() {
		if main.window.IsVisible() || main.model.RowCount(qt.NewQModelIndex()) != 0 || len(main.files) != 0 {
			t.Error("file names are still around while locked")
		}
	})
	if vaultData != nil || masterKey != nil {
		t.Error("the locker is still open")
	}
	allowReuse()
	unlock.typeIn("password", oldPassword)
	unlock.typeIn("code", codeNow(oldSecret))
	unlock.click("Unlock")
	waitFor(t, "main window", func() bool { return main.window.IsVisible() && len(main.files) == 5 })
}

func TestSearchSortAndViews(t *testing.T) {
	main := openOldLocker(t)
	onUI(func() { main.search.SetText("NOTES") })
	if names := listed(main); len(names) != 2 {
		t.Errorf("search found %v", names)
	}
	onUI(func() { main.search.SetText("nothing like this") })
	onUI(func() {
		if main.pages.CurrentIndex() != pageEmpty || !strings.Contains(main.empty.Text(), "No files match") {
			t.Error("an empty search should say so")
		}
		main.search.SetText("")
		main.details.SortByColumn(columnSize, qt.DescendingOrder)
	})
	if names := listed(main); names[0] != "Client Contract.docx" {
		t.Errorf("largest first gives %v", names)
	}
	onUI(func() { main.details.SortByColumn(columnName, qt.AscendingOrder) })
	if names := listed(main); names[0] != "Budget 2026.xlsx" {
		t.Errorf("by name gives %v", names)
	}
	main.trigger(main.iconsView)
	waitFor(t, "icon view", func() bool { return main.pages.CurrentIndex() == pageIcons })
	shot(t, "icons", main.window.QWidget)
	if loadSettings().View != "icons" {
		t.Error("the view isn’t remembered")
	}
	pick(t, main, "Budget 2026.xlsx", "Meeting Notes.txt")
	onUI(func() {
		if !strings.HasPrefix(main.counts.Text(), "2 files selected") {
			t.Errorf("status bar says %s", main.counts.Text())
		}
	})
}

func TestShortcutsAreUnique(t *testing.T) {
	main := openOldLocker(t)
	seen := map[string]string{}
	onUI(func() {
		for _, child := range main.window.QObject.Children() {
			if !child.Inherits("QAction") {
				continue
			}
			action := qt.UnsafeNewQAction(child.UnsafePointer())
			keys := action.Shortcut().ToString()
			if keys == "" {
				continue
			}
			if other := seen[keys]; other != "" {
				t.Errorf("%s is used by %s and %s", keys, other, action.Text())
			}
			seen[keys] = action.Text()
		}
	})
	if len(seen) < 14 {
		t.Errorf("only %d shortcuts: %v", len(seen), seen)
	}
}

func TestUpdateNotice(t *testing.T) {
	main := openOldLocker(t)
	original := fetchLatestRelease
	defer func() { fetchLatestRelease = original }()
	fetchLatestRelease = func() (*releaseInfo, error) {
		return &releaseInfo{TagName: "v9.0.0", Body: "Made-up notes", Assets: []releaseAsset{{Name: expectedAssetName("9.0.0")}}}, nil
	}
	onUI(func() { main.checkUpdates(false) })
	update := dialog(t, "Update Available")
	shot(t, "update", update.widget)
	update.click("Skip This Version")
	noDialog(t)
	if loadSettings().SkippedVersion != "9.0.0" {
		t.Error("the version wasn’t skipped")
	}
	onUI(func() { main.checkUpdates(false) })
	time.Sleep(200 * time.Millisecond)
	noDialog(t)
	main.trigger(menuAction(t, main, "updates"))
	dialog(t, "Update Available").click("Not Now")
	noDialog(t)
	fetchLatestRelease = func() (*releaseInfo, error) { return &releaseInfo{TagName: "v" + appVersion}, nil }
	main.trigger(menuAction(t, main, "updates"))
	latest := dialog(t, "DPLocker")
	latest.expectText("up to date")
	latest.click("OK")
	noDialog(t)
}

func TestInformationDialogs(t *testing.T) {
	main := openOldLocker(t)
	for _, item := range [][2]string{{"about", "About DPLocker"}, {"storage", "Drive Space"}, {"licenses", "Licenses"}} {
		main.trigger(menuAction(t, main, item[0]))
		shown := dialog(t, item[1])
		shot(t, item[0], shown.widget)
		shown.click("Close")
		noDialog(t)
	}
}

func TestPickDrive(t *testing.T) {
	first := useDrive(t, "First Drive")
	second := filepath.Join(t.TempDir(), "Second Drive")
	os.MkdirAll(second, 0o755)
	fakeDrives = []string{first, second}
	exeDirectory = t.TempDir()
	chosen := make(chan bool, 1)
	mainthread.Start(func() { chosen <- chooseStorage() })
	picker := dialog(t, "Choose USB Drive")
	shot(t, "drives", picker.widget)
	onUI(func() {
		list := qt.UnsafeNewQTreeWidget(find(picker.widget.QObject, "driveList"))
		list.SetCurrentItem(list.TopLevelItem(1))
	})
	picker.click("Open")
	if !<-chosen || storageBase != second {
		t.Errorf("opened %s", storageBase)
	}
	fakeDrives = []string{}
	mainthread.Start(func() { chosen <- chooseStorage() })
	missing := dialog(t, "DPLocker")
	missing.expectText("Plug in your USB drive")
	missing.click("Cancel")
	if <-chosen {
		t.Error("continued without a USB drive")
	}
}

// Screenshots for the README, with a fuller made-up locker.
func TestTour(t *testing.T) {
	if os.Getenv("DPLOCKER_SHOTS") == "" {
		t.Skip("only for screenshots")
	}
	main := openOldLocker(t)
	files, _ := filepath.Glob(filepath.Join("testdata", "files", "[OPQW]*"))
	mainthread.Start(func() { main.addFiles(files) })
	waitFor(t, "files", func() bool { return !main.busy && len(main.files) == 5+len(files) })
	pick(t, main, "Client Contract.docx")
	shot(t, "main", main.window.QWidget)
	pick(t, main)
	pickFolder(t, main, "Presentations")
	pickFolder(t, main, viewRecent)
	shot(t, "recent", main.window.QWidget)
}
