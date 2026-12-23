// The dialogs shown before the locker opens: picking a drive, first-time setup, unlocking.
package main

import (
	"strings"

	qt "github.com/mappu/miqt/qt6"
)

func askToPlugIn() bool {
	box := qt.NewQMessageBox6(qt.QMessageBox__Information, appName, "Plug in your USB drive", qt.QMessageBox__Retry|qt.QMessageBox__Cancel, nil)
	box.SetInformativeText("DPLocker keeps your files only on a USB drive, never on this computer. Plug in your USB flash drive, then choose Retry.")
	answer := box.Exec()
	box.DeleteLater()
	return answer == int(qt.QMessageBox__Retry)
}

// Lets the user choose between several USB drives.
func pickDrive() bool {
	dialog := newDialog(nil, "Choose USB Drive")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	layout.AddWidget(wrappedLabel("DPLocker keeps your files only on a USB drive, never on this computer. Choose the drive to open.").QWidget)
	list := qt.NewQTreeWidget2()
	setName(list.QObject, "driveList")
	list.SetHeaderLabels([]string{"Drive", "Locker", "Free space"})
	list.SetRootIsDecorated(false)
	list.SetAllColumnsShowFocus(true)
	layout.AddWidget(list.QWidget)
	failure := errorLabel("driveError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Open | qt.QDialogButtonBox__Cancel)
	refresh := buttons.AddButton2("&Refresh", qt.QDialogButtonBox__ActionRole)
	open := buttons.Button(qt.QDialogButtonBox__Open)
	layout.AddWidget(buttons.QWidget)

	drives := []driveInfo{}
	fill := func() {
		drives = listDrives()
		list.Clear()
		for _, drive := range drives {
			locker := "None yet"
			if drive.HasLocker {
				locker = "Has a locker"
			}
			name := driveName(drive.Path)
			if drive.Label != "" {
				name = drive.Label + " (" + name + ")"
			}
			item := qt.NewQTreeWidgetItem4(list, []string{name, locker, formatSize(drive.Free) + " of " + formatSize(drive.Total)})
			item.SetIcon(0, themeIcon(qt.QStyle__SP_DriveHDIcon, "drive-removable-media"))
		}
		if len(drives) > 0 {
			list.SetCurrentItem(list.TopLevelItem(0))
		}
		open.SetEnabled(len(drives) > 0)
		for column := 0; column < 3; column++ {
			list.ResizeColumnToContents(column)
		}
	}
	accept := func() {
		row := list.IndexOfTopLevelItem(list.CurrentItem())
		if row < 0 || row >= len(drives) {
			return
		}
		if err := useStorage(drives[row].Path); err != nil {
			setError(failure, err.Error())
			return
		}
		dialog.Accept()
	}
	fill()
	refresh.OnClicked(fill)
	buttons.OnAccepted(accept)
	buttons.OnRejected(dialog.Reject)
	list.OnItemActivated(func(*qt.QTreeWidgetItem, int) { accept() })
	dialog.Resize(480, 300)
	result := dialog.Exec()
	dialog.DeleteLater()
	return result == int(qt.QDialog__Accepted)
}

// Shows setup or unlock, whichever this drive needs. False means the user backed out.
func unlockLocker() bool {
	if isConfigured() {
		return showUnlockDialog()
	}
	return showSetupDialog()
}

func showUnlockDialog() bool {
	dialog := newDialog(nil, "Unlock DPLocker")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	layout.SetSpacing(12)
	header := qt.NewQHBoxLayout2()
	header.SetSpacing(12)
	picture := qt.NewQLabel2()
	picture.SetPixmap(qt.QGuiApplication_WindowIcon().Pixmap2(48, 48))
	header.AddWidget(picture.QWidget)
	header.AddWidget2(wrappedLabel("Enter your password and the code from your authenticator app to open the locker on "+storageTitle()+".").QWidget, 1)
	layout.AddLayout(header.QLayout)

	form := qt.NewQFormLayout2()
	password, code := passwordField("password"), codeField("code")
	form.AddRow3("&Password:", password.QWidget)
	form.AddRow3("&Authenticator code:", code.QWidget)
	layout.AddLayout(form.QLayout)
	failure := errorLabel("unlockError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Cancel)
	unlock := buttons.AddButton2("&Unlock", qt.QDialogButtonBox__AcceptRole)
	layout.AddWidget(buttons.QWidget)
	unlock.SetDefault(true)

	buttons.OnAccepted(func() {
		dialog.SetEnabled(false)
		typedPassword, typedCode := password.Text(), code.Text()
		inBackground(func() error { return login(typedPassword, typedCode) }, func(err error) {
			dialog.SetEnabled(true)
			if err == nil {
				dialog.Accept()
				return
			}
			setError(failure, err.Error())
			code.Clear()
			code.SetFocus()
		})
	})
	buttons.OnRejected(dialog.Reject)
	dialog.SetMinimumWidth(400)
	password.SetFocus()
	result := dialog.Exec()
	password.Clear()
	dialog.DeleteLater()
	return result == int(qt.QDialog__Accepted)
}

func groupSecret(secret string) string {
	groups := []string{}
	for len(secret) > 4 {
		groups = append(groups, secret[:4])
		secret = secret[4:]
	}
	return strings.Join(append(groups, secret), " ")
}

// The QR code on a white card (scanners need the light edge even in dark mode), with the
// key to type by hand underneath.
type linkPanel struct {
	picture *qt.QLabel
	key     *qt.QLineEdit
	widget  *qt.QWidget
}

func newLinkPanel() *linkPanel {
	panel := &linkPanel{picture: qt.NewQLabel2(), key: qt.NewQLineEdit2(), widget: qt.NewQWidget2()}
	layout := qt.NewQVBoxLayout(panel.widget)
	layout.SetContentsMargins(0, 0, 0, 0)
	panel.picture.SetFixedSize2(196, 196)
	panel.picture.SetScaledContents(true)
	panel.picture.SetAccessibleName("QR code for your authenticator app")
	layout.AddWidget3(panel.picture.QWidget, 0, qt.AlignHCenter)
	label := qt.NewQLabel3("Can’t scan? Type this &key instead:")
	label.SetBuddy(panel.key.QWidget)
	layout.AddWidget(label.QWidget)
	setName(panel.key.QObject, "linkKey")
	panel.key.SetReadOnly(true)
	panel.key.SetMinimumWidth(300)
	layout.AddWidget(panel.key.QWidget)
	return panel
}

func (panel *linkPanel) begin(account string) {
	secret, qr := beginLink(account)
	panel.picture.SetPixmap(pixmapFromPNG(qr))
	panel.key.SetText(groupSecret(secret))
	panel.key.SetCursorPosition(0)
}

func accountField() *qt.QLineEdit {
	field := qt.NewQLineEdit3("USB Drive")
	setName(field.QObject, "account")
	field.SetMaxLength(40)
	return field
}

func showSetupDialog() bool {
	dialog := newDialog(nil, "Set Up DPLocker")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	layout.SetSpacing(12)
	layout.AddWidget(wrappedLabel("Set a password and link an authenticator app. You need both every time you open the locker on " + storageTitle() + ".").QWidget)

	columns := qt.NewQHBoxLayout2()
	linkGroup := qt.NewQGroupBox3("1. Scan with your authenticator app")
	linkLayout := qt.NewQVBoxLayout(linkGroup.QWidget)
	link := newLinkPanel()
	linkLayout.AddWidget(link.widget)
	columns.AddWidget(linkGroup.QWidget)

	passwordGroup := qt.NewQGroupBox3("2. Choose a password and confirm the code")
	right := qt.NewQVBoxLayout(passwordGroup.QWidget)
	form := qt.NewQFormLayout2()
	account, password, repeat, code := accountField(), passwordField("password"), passwordField("repeat"), codeField("code")
	password.SetPlaceholderText("6 characters or more")
	form.AddRow3("&Name in authenticator:", account.QWidget)
	form.AddRow3("&Password:", password.QWidget)
	form.AddRow3("&Repeat password:", repeat.QWidget)
	form.AddRow3("Authenticator &code:", code.QWidget)
	right.AddLayout(form.QLayout)
	right.AddStretch()
	warning := qt.NewQHBoxLayout2()
	sign := qt.NewQLabel2()
	sign.SetPixmap(alertPixmap(qt.QStyle__SP_MessageBoxWarning, 24))
	warning.AddWidget3(sign.QWidget, 0, qt.AlignTop)
	warning.AddWidget2(wrappedLabel("There is no password recovery. If you lose your password or your authenticator, the files can’t be opened again by anyone. Write the password down somewhere safe and keep a second copy of important files.").QWidget, 1)
	right.AddLayout(warning.QLayout)
	columns.AddWidget2(passwordGroup.QWidget, 1)
	layout.AddLayout(columns.QLayout)

	failure := errorLabel("setupError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Cancel)
	create := buttons.AddButton2("Create &Locker", qt.QDialogButtonBox__AcceptRole)
	layout.AddWidget(buttons.QWidget)
	create.SetDefault(true)

	link.begin(account.Text())
	account.OnEditingFinished(func() {
		if account.IsModified() {
			account.SetModified(false)
			link.begin(account.Text())
		}
	})
	buttons.OnAccepted(func() {
		if password.Text() != repeat.Text() {
			setError(failure, "The two passwords don’t match. Type them again.")
			repeat.SetFocus()
			return
		}
		dialog.SetEnabled(false)
		typedPassword, typedCode, typedAccount := password.Text(), code.Text(), account.Text()
		inBackground(func() error { return finishSetup(typedPassword, typedCode, typedAccount) }, func(err error) {
			dialog.SetEnabled(true)
			if err == nil {
				dialog.Accept()
				return
			}
			setError(failure, err.Error())
			code.SelectAll()
			code.SetFocus()
		})
	})
	buttons.OnRejected(dialog.Reject)
	password.SetFocus()
	result := dialog.Exec()
	dialog.DeleteLater()
	return result == int(qt.QDialog__Accepted)
}
