// The dialogs opened from the main window's menus.
package main

import (
	"fmt"
	"sort"
	"strings"

	qt "github.com/mappu/miqt/qt6"
)

var fieldLabels = map[string]string{
	"title": "Title", "subject": "Subject", "author": "Author", "keywords": "Keywords", "comments": "Comments",
	"lastModifiedBy": "Last modified by", "category": "Category", "company": "Company", "manager": "Manager",
}

var infoLabels = [][2]string{
	{"application", "Created with"}, {"producer", "PDF producer"}, {"created", "Created"},
	{"modified", "Last saved"}, {"revision", "Revision"}, {"template", "Template"},
	{"editingMinutes", "Editing time (min)"}, {"customProperties", "Custom properties"}, {"xmpMetadata", "XMP metadata"},
}

func selectableLabel(text string) *qt.QLabel {
	label := qt.NewQLabel2()
	label.SetTextFormat(qt.PlainText)
	label.SetText(text)
	label.SetWordWrap(true)
	label.SetTextInteractionFlags(qt.TextSelectableByMouse)
	return label
}

// File name, details and editable metadata. Returns true if anything was changed.
func (main *mainWindow) showProperties(entry fileEntry, trashed bool, metadataFirst bool) bool {
	dialog := newDialog(main.window.QWidget, entry.Name+" Properties")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	tabs := qt.NewQTabWidget2()
	layout.AddWidget(tabs.QWidget)

	general := qt.NewQWidget2()
	form := qt.NewQFormLayout(general)
	extension := entry.Name[len(baseName(entry.Name)):]
	name := qt.NewQLineEdit3(baseName(entry.Name))
	setName(name.QObject, "fileName")
	name.SetEnabled(!trashed)
	nameRow := qt.NewQHBoxLayout2()
	picture := qt.NewQLabel2()
	picture.SetPixmap(documentIcon(entry.Category).Pixmap2(32, 32))
	nameRow.AddWidget(picture.QWidget)
	nameRow.AddWidget2(name.QWidget, 1)
	nameRow.AddWidget(qt.NewQLabel3(extension).QWidget)
	form.AddRow4("&Name:", nameRow.QLayout)
	form.AddRow3("Type:", selectableLabel(lookFor(entry.Category).label+" ("+strings.ToLower(extension)+")").QWidget)
	form.AddRow3("Location:", selectableLabel(entry.Category+" / "+entry.Month).QWidget)
	form.AddRow3("Size:", selectableLabel(formatSize(uint64(entry.Size))+" ("+qt.QLocale_System().ToString(entry.Size)+" bytes)").QWidget)
	form.AddRow3("Added:", selectableLabel(formatDate(entry.Modified)).QWidget)
	tabs.AddTab(general, "General")

	failure := errorLabel("propertiesError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Ok | qt.QDialogButtonBox__Cancel)
	layout.AddWidget(buttons.QWidget)

	changed := false
	open := true
	fields := map[string]func() string{}
	original := map[string]string{}
	if !trashed {
		page := qt.NewQWidget2()
		pageLayout := qt.NewQVBoxLayout(page)
		status := wrappedLabel("Reading metadata…")
		setName(status.QObject, "metadataStatus")
		pageLayout.AddWidget(status.QWidget)
		tabs.AddTab(page, "Metadata")
		if metadataFirst {
			tabs.SetCurrentWidget(page)
		}
		var result *metadataResult
		inBackground(func() (err error) {
			result, err = entryMetadata(entry)
			return err
		}, func(err error) {
			if !open {
				return
			}
			if err != nil {
				status.SetText(sentence(err.Error()))
				pageLayout.AddStretch()
				return
			}
			notes := strings.Join(result.Notes, " ")
			if !result.Supported {
				status.SetText(notes)
				pageLayout.AddStretch()
				return
			}
			status.SetText(result.Format + ". Other people can see this when you share the file.")
			fieldForm := qt.NewQFormLayout2()
			sort.Slice(result.Editable, func(i, j int) bool {
				return fieldOrder(result.Editable[i]) < fieldOrder(result.Editable[j])
			})
			for _, key := range result.Editable {
				original[key] = result.Fields[key]
				if key == "comments" {
					box := qt.NewQPlainTextEdit3(result.Fields[key])
					setName(box.QObject, "field-"+key)
					box.SetTabChangesFocus(true)
					box.SetMaximumHeight(56)
					fields[key] = box.ToPlainText
					fieldForm.AddRow3(fieldLabels[key]+":", box.QWidget)
					continue
				}
				line := qt.NewQLineEdit3(result.Fields[key])
				setName(line.QObject, "field-"+key)
				line.SetCursorPosition(0)
				fields[key] = line.Text
				fieldForm.AddRow3(fieldLabels[key]+":", line.QWidget)
			}
			for _, label := range infoLabels {
				value := result.Info[label[0]]
				if value == "" {
					continue
				}
				if label[0] == "created" || label[0] == "modified" {
					value = formatMetadataDate(value)
				}
				fieldForm.AddRow3(label[1]+":", selectableLabel(value).QWidget)
			}
			pageLayout.AddLayout(fieldForm.QLayout)
			if notes != "" {
				pageLayout.AddWidget(wrappedLabel(notes).QWidget)
			}
			pageLayout.AddStretch()
			row := qt.NewQHBoxLayout2()
			clean := qt.NewQPushButton3("&Remove All Metadata…")
			setName(clean.QObject, "cleanMetadata")
			clean.SetAutoDefault(false)
			row.AddWidget(clean.QWidget)
			row.AddStretch()
			pageLayout.AddLayout(row.QLayout)
			clean.OnClicked(func() {
				if !confirmClean(dialog.QWidget, []fileEntry{entry}) {
					return
				}
				dialog.SetEnabled(false)
				inBackground(func() error { return saveEntryMetadata(entry, nil, true) }, func(err error) {
					dialog.SetEnabled(true)
					if err != nil {
						setError(failure, err.Error())
						return
					}
					changed = true
					main.window.StatusBar().ShowMessage2("Metadata removed from "+entry.Name, 5000)
					dialog.Accept()
				})
			})
			dialog.AdjustSize()
		})
	}

	buttons.OnRejected(dialog.Reject)
	buttons.OnAccepted(func() {
		edited := map[string]string{}
		metadataChanged := false
		for key, read := range fields {
			edited[key] = read()
			metadataChanged = metadataChanged || edited[key] != original[key]
		}
		wanted := name.Text()
		dialog.SetEnabled(false)
		inBackground(func() error {
			if metadataChanged {
				if err := saveEntryMetadata(entry, edited, false); err != nil {
					return err
				}
				changed = true
			}
			if !trashed && wanted != baseName(entry.Name) {
				if _, err := renameFile(entry, wanted+extension); err != nil {
					return err
				}
				changed = true
			}
			return nil
		}, func(err error) {
			dialog.SetEnabled(true)
			if err != nil {
				setError(failure, err.Error())
				return
			}
			dialog.Accept()
		})
	})
	dialog.SetMinimumWidth(460)
	dialog.Exec()
	open = false
	dialog.DeleteLater()
	return changed
}

func fieldOrder(key string) int {
	for index, name := range editableFields {
		if name == key {
			return index
		}
	}
	return len(editableFields)
}

func confirmClean(parent *qt.QWidget, entries []fileEntry) bool {
	what := "“" + entries[0].Name + "”"
	if len(entries) > 1 {
		what = countFiles(len(entries))
	}
	return confirm(parent, "Remove all metadata from "+what+"?",
		"This removes the author, title, company, comments, software and edit history. The content stays the same. This can’t be undone.", "Remove Metadata")
}

func (main *mainWindow) showRename(entry fileEntry) bool {
	dialog := newDialog(main.window.QWidget, "Rename")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	extension := entry.Name[len(baseName(entry.Name)):]
	name := qt.NewQLineEdit3(baseName(entry.Name))
	setName(name.QObject, "newName")
	name.SetMinimumWidth(320)
	label := qt.NewQLabel3("&New name:")
	label.SetBuddy(name.QWidget)
	layout.AddWidget(label.QWidget)
	row := qt.NewQHBoxLayout2()
	row.AddWidget2(name.QWidget, 1)
	row.AddWidget(qt.NewQLabel3(extension).QWidget)
	layout.AddLayout(row.QLayout)
	failure := errorLabel("renameError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Ok | qt.QDialogButtonBox__Cancel)
	layout.AddWidget(buttons.QWidget)
	buttons.OnRejected(dialog.Reject)
	buttons.OnAccepted(func() {
		if _, err := renameFile(entry, name.Text()+extension); err != nil {
			setError(failure, err.Error())
			return
		}
		dialog.Accept()
	})
	name.SelectAll()
	name.SetFocus()
	result := dialog.Exec()
	dialog.DeleteLater()
	return result == int(qt.QDialog__Accepted)
}

// A form whose OK button runs slow work and shows its error in place.
func (main *mainWindow) runForm(dialog *qt.QDialog, layout *qt.QVBoxLayout, action string, check func() string, work func() func() error) bool {
	failure := errorLabel("formError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Cancel)
	accept := buttons.AddButton2(action, qt.QDialogButtonBox__AcceptRole)
	layout.AddWidget(buttons.QWidget)
	// Only works once the button is inside its dialog.
	accept.SetDefault(true)
	buttons.OnRejected(dialog.Reject)
	buttons.OnAccepted(func() {
		if problem := check(); problem != "" {
			setError(failure, problem)
			return
		}
		dialog.SetEnabled(false)
		inBackground(work(), func(err error) {
			dialog.SetEnabled(true)
			if err != nil {
				setError(failure, err.Error())
				return
			}
			dialog.Accept()
		})
	})
	result := dialog.Exec()
	dialog.DeleteLater()
	return result == int(qt.QDialog__Accepted)
}

func (main *mainWindow) showChangePassword() {
	dialog := newDialog(main.window.QWidget, "Change Password")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	form := qt.NewQFormLayout2()
	current, next, repeat, code := passwordField("current"), passwordField("next"), passwordField("repeat"), codeField("code")
	next.SetPlaceholderText("6 characters or more")
	form.AddRow3("&Current password:", current.QWidget)
	form.AddRow3("&New password:", next.QWidget)
	form.AddRow3("&Repeat new password:", repeat.QWidget)
	form.AddRow3("&Authenticator code:", code.QWidget)
	layout.AddLayout(form.QLayout)
	dialog.SetMinimumWidth(380)
	done := main.runForm(dialog, layout, "Change &Password", func() string {
		if next.Text() != repeat.Text() {
			return "The new passwords don’t match. Type them again."
		}
		return ""
	}, func() func() error {
		currentText, codeText, nextText := current.Text(), code.Text(), next.Text()
		return func() error { return changePassword(currentText, codeText, nextText) }
	})
	if done {
		showInformation(main.window.QWidget, "Your password was changed.", "Use the new one the next time you open DPLocker.")
	}
}

func (main *mainWindow) showRelink() {
	dialog := newDialog(main.window.QWidget, "Link New Authenticator")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	layout.AddWidget(wrappedLabel("Use this if you got a new phone or reinstalled your authenticator app. Scan the code, then enter your password and the code the new entry shows.").QWidget)
	link := newLinkPanel()
	layout.AddWidget(link.widget)
	form := qt.NewQFormLayout2()
	account, password, code := accountField(), passwordField("password"), codeField("code")
	form.AddRow3("&Name in authenticator:", account.QWidget)
	form.AddRow3("&Password:", password.QWidget)
	form.AddRow3("New &code:", code.QWidget)
	layout.AddLayout(form.QLayout)
	link.begin(account.Text())
	account.OnEditingFinished(func() {
		if account.IsModified() {
			account.SetModified(false)
			link.begin(account.Text())
		}
	})
	dialog.SetMinimumWidth(400)
	password.SetFocus()
	done := main.runForm(dialog, layout, "&Switch Authenticator", func() string { return "" }, func() func() error {
		passwordText, codeText, accountText := password.Text(), code.Text(), account.Text()
		return func() error { return finishRelink(passwordText, codeText, accountText) }
	})
	if done {
		showInformation(main.window.QWidget, "The new authenticator is linked.", "You can remove the old entry from your authenticator app.")
	}
}

func (main *mainWindow) showSettings() {
	dialog := newDialog(main.window.QWidget, "Settings")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	option := func(name, title, help string, checked bool) *qt.QCheckBox {
		box := qt.NewQCheckBox3(title)
		setName(box.QObject, name)
		box.SetChecked(checked)
		layout.AddWidget(box.QWidget)
		label := wrappedLabel(help)
		label.SetIndent(24)
		label.SetForegroundRole(qt.QPalette__PlaceholderText)
		layout.AddWidget(label.QWidget)
		layout.AddSpacing(6)
		return box
	}
	settings := loadSettings()
	clean := option("autoClean", "Remove &metadata from files when they are added",
		"Removes author, company, comments, software and edit history from new PDF, Word, Excel, PowerPoint and OpenDocument files.", settings.AutoClean)
	updates := option("autoUpdate", "Check for &updates when DPLocker opens",
		"Looks for a newer release on GitHub. Nothing is installed unless you choose to.", !settings.UpdateCheckDisabled)
	reminder := option("reminder", "Show the &backup reminder",
		"The reminder above the file list to keep a second copy of your files.", !settings.WarningDismissed)
	layout.AddStretch()
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Ok | qt.QDialogButtonBox__Cancel)
	layout.AddWidget(buttons.QWidget)
	buttons.OnRejected(dialog.Reject)
	buttons.OnAccepted(func() {
		settings.AutoClean = clean.IsChecked()
		settings.UpdateCheckDisabled = !updates.IsChecked()
		settings.WarningDismissed = !reminder.IsChecked()
		if err := saveSettings(settings); err != nil {
			showError(dialog.QWidget, "The settings couldn’t be saved.", sentence(err.Error()))
			return
		}
		dialog.Accept()
	})
	dialog.SetMinimumWidth(460)
	dialog.Exec()
	dialog.DeleteLater()
	main.applySettings()
}

func (main *mainWindow) showStorage() {
	dialog := newDialog(main.window.QWidget, "Drive Space")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	total, free := diskSpace(storageBase)
	if total > 0 {
		layout.AddWidget(qt.NewQLabel3(fmt.Sprintf("%s has %s free of %s.", storageTitle(), formatSize(free), formatSize(total))).QWidget)
		bar := qt.NewQProgressBar2()
		bar.SetValue(int(float64(total-free) / float64(total) * 100))
		bar.SetFormat("%p% used")
		layout.AddWidget(bar.QWidget)
	}
	table := qt.NewQTreeWidget2()
	table.SetHeaderLabels([]string{"Type", "Files", "Size"})
	table.SetRootIsDecorated(false)
	table.SetSelectionMode(qt.QAbstractItemView__NoSelection)
	add := func(name string, icon *qt.QIcon, entries []fileEntry) {
		var size int64
		for _, entry := range entries {
			size += entry.Size
		}
		row := qt.NewQTreeWidgetItem4(table, []string{name, fmt.Sprint(len(entries)), formatSize(uint64(size))})
		row.SetIcon(0, icon)
	}
	for _, item := range categories {
		matching := []fileEntry{}
		for _, entry := range main.files {
			if entry.Category == item.Folder {
				matching = append(matching, entry)
			}
		}
		add(item.Folder, documentIcon(item.Folder), matching)
	}
	add("Trash", trashIcon(), main.trash)
	table.ResizeColumnToContents(0)
	layout.AddWidget(table.QWidget)
	layout.AddWidget(wrappedLabel("Files in Trash still use space on the drive until you delete them permanently.").QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Close)
	buttons.OnRejected(dialog.Reject)
	layout.AddWidget(buttons.QWidget)
	dialog.Resize(400, 340)
	dialog.Exec()
	dialog.DeleteLater()
}

func (main *mainWindow) showAbout() {
	dialog := newDialog(main.window.QWidget, "About DPLocker")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	header := qt.NewQHBoxLayout2()
	header.SetSpacing(16)
	logo := qt.NewQLabel2()
	logo.SetPixmap(qt.QGuiApplication_WindowIcon().Pixmap2(64, 64))
	header.AddWidget3(logo.QWidget, 0, qt.AlignTop)
	text := wrappedLabel("<h3>DPLocker " + appVersion + "</h3><p>An open-source file locker for USB drives. Files are encrypted on the drive behind a password and an authenticator code.</p>" +
		"<p>MIT License, 2026 DATAL Projects. Made in Las Piñas City, Philippines.<br><a href=\"" + websiteURL + "\">datalprojects.com</a></p>")
	text.OnLinkActivated(func(string) { openInSystem(websiteURL) })
	header.AddWidget2(text.QWidget, 1)
	layout.AddLayout(header.QLayout)
	developer := qt.NewQGroupBox3("Developer")
	row := qt.NewQHBoxLayout(developer.QWidget)
	row.SetSpacing(12)
	photo := qt.NewQLabel2()
	photo.SetFixedSize2(56, 56)
	photo.SetScaledContents(true)
	photo.SetPixmap(photoPixmap())
	row.AddWidget(photo.QWidget)
	row.AddWidget2(wrappedLabel("<b>John Nathaniel Joseph G. Madrid</b><br>Chief Technology Officer, DATAL Projects").QWidget, 1)
	layout.AddWidget(developer.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Close)
	licenses := buttons.AddButton2("&Licenses…", qt.QDialogButtonBox__ActionRole)
	licenses.OnClicked(func() { showLicenses(dialog.QWidget) })
	buttons.OnRejected(dialog.Reject)
	layout.AddWidget(buttons.QWidget)
	dialog.SetMinimumWidth(440)
	dialog.Exec()
	dialog.DeleteLater()
}

func showLicenses(parent *qt.QWidget) {
	dialog := newDialog(parent, "Licenses")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	tabs := qt.NewQTabWidget2()
	for _, document := range [][2]string{{"DPLocker", licenseText}, {"Third-party software", noticesText}} {
		view := qt.NewQPlainTextEdit3(document[1])
		view.SetReadOnly(true)
		view.SetFont(qt.QFontDatabase_SystemFont(qt.QFontDatabase__FixedFont))
		tabs.AddTab(view.QWidget, document[0])
	}
	layout.AddWidget(tabs.QWidget)
	buttons := qt.NewQDialogButtonBox4(qt.QDialogButtonBox__Close)
	buttons.OnRejected(dialog.Reject)
	layout.AddWidget(buttons.QWidget)
	dialog.Resize(680, 480)
	dialog.Exec()
	dialog.DeleteLater()
}

func (main *mainWindow) checkUpdates(asked bool) {
	var status updateStatus
	if asked {
		main.window.StatusBar().ShowMessage("Checking GitHub for updates…")
	}
	inBackground(func() (err error) {
		status, err = checkForUpdate()
		return err
	}, func(err error) {
		if asked {
			main.window.StatusBar().ClearMessage()
		}
		// Never interrupt another dialog, or appear over a locked locker.
		if !main.window.IsVisible() || qt.QApplication_ActiveModalWidget() != nil {
			return
		}
		switch {
		case err != nil && asked:
			showError(main.window.QWidget, "DPLocker couldn’t check for updates.", sentence(err.Error()))
		case err == nil && status.Available && (asked || !status.Skipped):
			main.showUpdate(status)
		case err == nil && asked:
			showInformation(main.window.QWidget, "DPLocker is up to date.", "Version "+appVersion+" is the latest version.")
		}
	})
}

func (main *mainWindow) showUpdate(status updateStatus) {
	dialog := newDialog(main.window.QWidget, "Update Available")
	layout := qt.NewQVBoxLayout(dialog.QWidget)
	layout.AddWidget(qt.NewQLabel3("DPLocker " + status.Version + " is available. You have " + appVersion + ".").QWidget)
	notes := qt.NewQPlainTextEdit3(strings.TrimSpace(status.Notes))
	notes.SetReadOnly(true)
	layout.AddWidget(notes.QWidget)
	failure := errorLabel("updateError")
	layout.AddWidget(failure.QWidget)
	buttons := qt.NewQDialogButtonBox2()
	label := "&Update Now"
	if !canInstallUpdates {
		label = "Open &Download Page"
	}
	install := buttons.AddButton2(label, qt.QDialogButtonBox__AcceptRole)
	skip := buttons.AddButton2("&Skip This Version", qt.QDialogButtonBox__ActionRole)
	buttons.AddButton2("&Not Now", qt.QDialogButtonBox__RejectRole)
	layout.AddWidget(buttons.QWidget)
	install.SetDefault(true)
	buttons.OnRejected(dialog.Reject)
	skip.OnClicked(func() {
		settings := loadSettings()
		settings.SkippedVersion = status.Version
		saveSettings(settings)
		dialog.Reject()
	})
	buttons.OnAccepted(func() {
		if !canInstallUpdates {
			openInSystem(status.Page)
			dialog.Accept()
			return
		}
		dialog.SetEnabled(false)
		install.SetText("Downloading…")
		inBackground(installUpdate, func(err error) {
			if err == nil {
				dialog.Accept()
				main.quit()
				return
			}
			dialog.SetEnabled(true)
			install.SetText(label)
			setError(failure, err.Error())
		})
	})
	dialog.Resize(480, 320)
	dialog.Exec()
	dialog.DeleteLater()
}
