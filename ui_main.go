// The main window: menus, toolbar, folder list, file list and status bar.
package main

import (
	"fmt"
	"path/filepath"
	"strings"
	"sync/atomic"
	"time"

	qt "github.com/mappu/miqt/qt6"
	"github.com/mappu/miqt/qt6/mainthread"
)

const (
	entryRole   = int(qt.UserRole)
	sortRole    = int(qt.UserRole) + 1
	recentCount = 10

	viewAll    = "All Files"
	viewRecent = "Recent"
	viewTrash  = "Trash"

	pageDetails = 0
	pageIcons   = 1
	pageEmpty   = 2
)

const (
	columnName = iota
	columnType
	columnLocation
	columnAdded
	columnSize
)

type mainWindow struct {
	window   *qt.QMainWindow
	model    *qt.QStandardItemModel
	proxy    *qt.QSortFilterProxyModel
	details  *qt.QTreeView
	icons    *qt.QListView
	pages    *qt.QStackedWidget
	empty    *qt.QLabel
	folders  *qt.QListWidget
	search   *qt.QLineEdit
	reminder *qt.QFrame
	counts   *qt.QLabel
	space    *qt.QLabel

	files, trash []fileEntry
	shown        []fileEntry
	folder       string
	iconView     bool
	busy         bool

	add, open, export, rename, remove, restore, purge, properties *qt.QAction
	cleanMetadata, selectAll, lock, detailsView, iconsView        *qt.QAction
}

// File dialogs start in Documents, then in the last folder used. Without this they would
// start next to DPLocker, which for a portable copy is the USB drive itself.
var lastFolder string

func startFolder() string {
	if lastFolder == "" {
		lastFolder = qt.QStandardPaths_WritableLocation(qt.QStandardPaths__DocumentsLocation)
	}
	return lastFolder
}

// Replaced in tests, where nobody can click a system file dialog.
var (
	pickFilesToAdd = func(parent *qt.QWidget) []string {
		paths := qt.QFileDialog_GetOpenFileNames4(parent, "Add Files", startFolder(), fileFilter())
		if len(paths) > 0 {
			lastFolder = filepath.Dir(paths[0])
		}
		return paths
	}
	pickExportFile = func(parent *qt.QWidget, name string) string {
		path := qt.QFileDialog_GetSaveFileName3(parent, "Export File", filepath.Join(startFolder(), name))
		if path != "" {
			lastFolder = filepath.Dir(path)
		}
		return path
	}
	pickExportFolder = func(parent *qt.QWidget) string {
		folder := qt.QFileDialog_GetExistingDirectory3(parent, "Export Files To", startFolder())
		if folder != "" {
			lastFolder = folder
		}
		return folder
	}
)

func trashIcon() *qt.QIcon {
	return themeIcon(qt.QStyle__SP_TrashIcon, "user-trash")
}

// Icons for the folder list. Selected rows normally switch system icons to white, which
// disappears on the light selection color of Windows 11, so both states look the same.
func folderIcon(name string) *qt.QIcon {
	var source *qt.QIcon
	switch name {
	case viewAll:
		source = themeIcon(qt.QStyle__SP_DirIcon, "folder")
	case viewRecent:
		source = themeIcon(qt.QStyle__SP_FileDialogDetailedView, "document-open-recent")
	case viewTrash:
		source = trashIcon()
	default:
		return documentIcon(name)
	}
	pixmap := source.Pixmap2(20, 20)
	icon := qt.NewQIcon2(pixmap)
	icon.AddPixmap2(pixmap, qt.QIcon__Selected)
	return icon
}

func newMainWindow() *mainWindow {
	main := &mainWindow{window: qt.NewQMainWindow2(), folder: viewAll}
	setName(main.window.QObject, "mainWindow")
	main.window.SetWindowTitle(storageTitle())
	main.window.Resize(980, 620)
	main.buildFileList()
	main.buildActions()
	main.buildCentral()
	main.buildStatusBar()
	main.window.SetAcceptDrops(true)
	main.window.OnDragEnterEvent(func(_ func(*qt.QDragEnterEvent), event *qt.QDragEnterEvent) {
		if event.MimeData().HasUrls() && !main.busy {
			event.AcceptProposedAction()
		}
	})
	main.window.OnDropEvent(func(_ func(*qt.QDropEvent), event *qt.QDropEvent) {
		paths := []string{}
		for _, url := range event.MimeData().Urls() {
			if path := url.ToLocalFile(); path != "" {
				paths = append(paths, path)
			}
		}
		event.AcceptProposedAction()
		// Let the program the files came from finish its side of the drag first.
		mainthread.Start(func() { main.addFiles(paths) })
	})
	main.window.OnChangeEvent(func(super func(*qt.QEvent), event *qt.QEvent) {
		super(event)
		// The system switched between light and dark.
		if event.Type() == qt.QEvent__PaletteChange {
			for row := 0; row < main.folders.Count(); row++ {
				item := main.folders.Item(row)
				item.SetIcon(folderIcon(item.Data(entryRole).ToString()))
			}
		}
	})
	main.window.OnCloseEvent(func(super func(*qt.QCloseEvent), event *qt.QCloseEvent) {
		if main.busy {
			event.Ignore()
			return
		}
		super(event)
		qt.QCoreApplication_Quit()
	})
	return main
}

func (main *mainWindow) show() {
	settings := loadSettings()
	main.setIconView(settings.View == "icons")
	main.applySettings()
	main.refresh()
	main.window.Show()
	main.window.Raise()
	main.window.ActivateWindow()
	main.currentView().SetFocus()
	if !settings.UpdateCheckDisabled {
		time.AfterFunc(1500*time.Millisecond, func() {
			mainthread.Start(func() { main.checkUpdates(false) })
		})
	}
}

func (main *mainWindow) quit() {
	main.busy = false
	main.window.Close()
}

func (main *mainWindow) buildFileList() {
	main.model = qt.NewQStandardItemModel3(main.window.QObject)
	main.model.SetHorizontalHeaderLabels([]string{"Name", "Type", "Location", "Date added", "Size"})
	main.proxy = qt.NewQSortFilterProxyModel2(main.window.QObject)
	main.proxy.SetSourceModel(main.model.QAbstractItemModel)
	main.proxy.SetSortRole(sortRole)
	main.proxy.SetSortCaseSensitivity(qt.CaseInsensitive)
	main.proxy.SetFilterCaseSensitivity(qt.CaseInsensitive)
	main.proxy.SetFilterKeyColumn(columnName)

	main.details = qt.NewQTreeView2()
	setName(main.details.QObject, "details")
	main.details.SetAccessibleName("Files")
	main.details.SetModel(main.proxy.QAbstractItemModel)
	main.details.SetRootIsDecorated(false)
	main.details.SetUniformRowHeights(true)
	main.details.SetAllColumnsShowFocus(true)
	main.details.SetIconSize(qt.NewQSize2(20, 20))
	main.details.SetSortingEnabled(true)
	main.details.SortByColumn(columnAdded, qt.DescendingOrder)
	header := main.details.Header()
	header.SetStretchLastSection(false)
	header.SetSectionResizeMode2(columnName, qt.QHeaderView__Stretch)
	for column, width := range map[int]int{columnType: 120, columnLocation: 170, columnAdded: 140, columnSize: 80} {
		header.ResizeSection(column, width)
	}

	main.icons = qt.NewQListView2()
	setName(main.icons.QObject, "icons")
	main.icons.SetAccessibleName("Files")
	main.icons.SetModel(main.proxy.QAbstractItemModel)
	main.icons.SetViewMode(qt.QListView__IconMode)
	main.icons.SetIconSize(qt.NewQSize2(64, 64))
	main.icons.SetGridSize(qt.NewQSize2(132, 116))
	main.icons.SetWordWrap(true)
	main.icons.SetMovement(qt.QListView__Static)
	main.icons.SetResizeMode(qt.QListView__Adjust)
	main.icons.SetSelectionModel(main.details.SelectionModel())

	main.empty = wrappedLabel("")
	setName(main.empty.QObject, "empty")
	main.empty.SetAlignment(qt.AlignCenter)
	main.empty.SetMargin(32)

	main.pages = qt.NewQStackedWidget2()
	for _, view := range []*qt.QAbstractItemView{main.details.QAbstractItemView, main.icons.QAbstractItemView} {
		view.SetSelectionMode(qt.QAbstractItemView__ExtendedSelection)
		view.SetEditTriggers(qt.QAbstractItemView__NoEditTriggers)
		view.SetContextMenuPolicy(qt.CustomContextMenu)
		view.OnActivated(func(*qt.QModelIndex) { main.openSelected() })
		view.OnCustomContextMenuRequested(func(position *qt.QPoint) {
			main.contextMenu(view.Viewport().MapToGlobalWithQPoint(position))
		})
	}
	main.pages.AddWidget(main.details.QWidget)
	main.pages.AddWidget(main.icons.QWidget)
	main.pages.AddWidget(main.empty.QWidget)
	main.details.SelectionModel().OnSelectionChanged(func(_, _ *qt.QItemSelection) { main.updateActions() })
}

func (main *mainWindow) currentView() *qt.QAbstractItemView {
	if main.iconView {
		return main.icons.QAbstractItemView
	}
	return main.details.QAbstractItemView
}

func (main *mainWindow) action(name, text, shortcut, tip string, icon *qt.QIcon, run func()) *qt.QAction {
	action := qt.NewQAction5(text, main.window.QObject)
	setName(action.QObject, name)
	if shortcut != "" {
		action.SetShortcut(qt.NewQKeySequence2(shortcut))
	}
	if icon != nil {
		action.SetIcon(icon)
	}
	action.SetStatusTip(tip)
	action.OnTriggered(func() {
		if !main.busy {
			run()
		}
	})
	return action
}

func (main *mainWindow) buildActions() {
	main.add = main.action("add", "&Add Files…", "Ctrl+O", "Encrypt files and add them to the locker",
		themeIcon(qt.QStyle__SP_FileDialogNewFolder, "list-add", "document-new"), func() { main.addFiles(pickFilesToAdd(main.window.QWidget)) })
	main.add.SetIconText("Add")
	main.open = main.action("open", "&Open", "", "Open a temporary copy in its usual program",
		themeIcon(qt.QStyle__SP_DialogOpenButton, "document-open"), main.openSelected)
	main.export = main.action("export", "&Export…", "Ctrl+E", "Save a decrypted copy outside the locker",
		themeIcon(qt.QStyle__SP_DialogSaveButton, "document-save-as", "document-save"), main.exportSelected)
	main.export.SetIconText("Export")
	main.rename = main.action("rename", "Rena&me…", "F2", "Give the selected file a new name", nil, main.renameSelected)
	main.remove = main.action("remove", "Move to &Trash", "Del", "Move the selected files to Trash",
		themeIcon(qt.QStyle__SP_TrashIcon, "edit-delete", "user-trash"), main.trashSelected)
	main.remove.SetIconText("Trash")
	main.restore = main.action("restore", "&Restore", "Ctrl+R", "Move the selected files out of Trash",
		themeIcon(qt.QStyle__SP_ArrowBack, "edit-undo"), main.restoreSelected)
	main.purge = main.action("purge", "&Delete Permanently…", "Shift+Del", "Delete the selected files from the drive for good",
		themeIcon(qt.QStyle__SP_DialogDiscardButton, "edit-delete"), main.purgeSelected)
	main.purge.SetIconText("Delete")
	main.properties = main.action("properties", "&Properties", "Alt+Return", "See details and edit metadata",
		themeIcon(qt.QStyle__SP_FileDialogInfoView, "document-properties"), func() { main.showSelectedProperties(false) })
	main.cleanMetadata = main.action("cleanMetadataAction", "Remove &Metadata…", "", "Remove author, company and edit history from the selected files",
		nil, main.cleanSelected)
	main.selectAll = main.action("selectAll", "Select &All", "Ctrl+A", "Select every file in the list", nil, func() { main.currentView().SelectAll() })
	main.lock = main.action("lock", "&Lock", "Ctrl+L", "Close the locker and ask for the password again",
		themeIcon(qt.QStyle__SP_VistaShield, "system-lock-screen", "dialog-password"), main.lockNow)
	quit := main.action("quit", "E&xit", "Ctrl+Q", "Lock the files and close DPLocker", nil, main.quit)
	find := main.action("find", "&Find", "Ctrl+F", "Search file names", nil, func() {
		main.search.SetFocus()
		main.search.SelectAll()
	})

	main.detailsView = main.action("detailsView", "&Details", "Ctrl+1", "Show files as a list with columns", nil, func() { main.changeView(false) })
	main.iconsView = main.action("iconsView", "Large &Icons", "Ctrl+2", "Show files as icons", nil, func() { main.changeView(true) })
	views := qt.NewQActionGroup(main.window.QObject)
	for _, action := range []*qt.QAction{main.detailsView, main.iconsView} {
		action.SetCheckable(true)
		views.AddAction(action)
	}

	file := main.window.MenuBar().AddMenuWithTitle("&File")
	file.QWidget.AddActions([]*qt.QAction{main.add, main.open, main.export})
	file.AddSeparator()
	file.QWidget.AddAction(main.properties)
	file.AddSeparator()
	file.QWidget.AddActions([]*qt.QAction{main.lock, quit})
	edit := main.window.MenuBar().AddMenuWithTitle("&Edit")
	edit.QWidget.AddActions([]*qt.QAction{main.rename, main.remove, main.restore, main.purge})
	edit.AddSeparator()
	edit.QWidget.AddActions([]*qt.QAction{main.selectAll, find})
	view := main.window.MenuBar().AddMenuWithTitle("&View")
	view.QWidget.AddActions([]*qt.QAction{main.detailsView, main.iconsView})
	view.AddSeparator()
	sortMenu := view.AddMenuWithTitle("&Sort By")
	for column, title := range []string{"&Name", "&Type", "&Location", "&Date Added", "&Size"} {
		sortMenu.QWidget.AddAction(main.action(fmt.Sprintf("sort%d", column), title, "", "", nil, func() {
			order := qt.AscendingOrder
			header := main.details.Header()
			if header.SortIndicatorSection() == column && header.SortIndicatorOrder() == qt.AscendingOrder {
				order = qt.DescendingOrder
			}
			main.details.SortByColumn(column, order)
		}))
	}
	view.AddSeparator()

	bar := main.window.AddToolBarWithTitle("Toolbar")
	setName(bar.QObject, "toolbar")
	bar.SetMovable(false)
	bar.SetIconSize(qt.NewQSize2(20, 20))
	bar.SetToolButtonStyle(qt.ToolButtonTextBesideIcon)
	bar.QWidget.AddActions([]*qt.QAction{main.add, main.open, main.export})
	bar.AddSeparator()
	bar.QWidget.AddActions([]*qt.QAction{main.properties, main.remove, main.restore, main.purge})
	bar.AddSeparator()
	bar.QWidget.AddAction(main.lock)
	spacer := qt.NewQWidget2()
	spacer.SetSizePolicy2(qt.QSizePolicy__Expanding, qt.QSizePolicy__Preferred)
	bar.AddWidget(spacer)
	main.search = qt.NewQLineEdit2()
	setName(main.search.QObject, "search")
	main.search.SetPlaceholderText("Search files")
	main.search.SetAccessibleName("Search files")
	main.search.SetClearButtonEnabled(true)
	main.search.SetMaximumWidth(220)
	main.search.OnTextChanged(func(string) { main.fillList() })
	bar.AddWidget(main.search.QWidget)
	toggleBar := bar.ToggleViewAction()
	toggleBar.SetText("&Toolbar")
	view.QWidget.AddAction(toggleBar)
	view.QWidget.AddAction(main.action("refresh", "&Refresh", "F5", "Read the file list and drive space again", nil, main.refresh))

	tools := main.window.MenuBar().AddMenuWithTitle("&Tools")
	tools.QWidget.AddActions([]*qt.QAction{
		main.cleanMetadata,
		main.action("storage", "&Drive Space…", "", "See how much space each type of file uses", nil, main.showStorage),
	})
	tools.AddSeparator()
	tools.QWidget.AddActions([]*qt.QAction{
		main.action("changePassword", "Change &Password…", "", "Set a new password for this locker", nil, main.showChangePassword),
		main.action("relink", "Link New &Authenticator…", "", "Switch to a new phone or authenticator app", nil, main.showRelink),
	})
	tools.AddSeparator()
	tools.QWidget.AddAction(main.action("settings", "&Settings…", "Ctrl+,", "Metadata, updates and reminders", nil, main.showSettings))

	help := main.window.MenuBar().AddMenuWithTitle("&Help")
	help.QWidget.AddActions([]*qt.QAction{
		main.action("updates", "Check for &Updates…", "", "Look for a newer version on GitHub", nil, func() { main.checkUpdates(true) }),
		main.action("website", "DATAL Projects &Website", "", "Open datalprojects.com in your browser", nil, func() { openInSystem(websiteURL) }),
	})
	help.AddSeparator()
	help.QWidget.AddActions([]*qt.QAction{
		main.action("licenses", "&Licenses…", "", "DPLocker’s license and those of the software it uses", nil, func() { showLicenses(main.window.QWidget) }),
		main.action("about", "&About DPLocker", "", "", nil, main.showAbout),
	})
}

func (main *mainWindow) buildCentral() {
	main.folders = qt.NewQListWidget2()
	setName(main.folders.QObject, "folders")
	main.folders.SetAccessibleName("Folders")
	main.folders.SetIconSize(qt.NewQSize2(20, 20))
	names := []string{viewAll, viewRecent}
	for _, item := range categories {
		names = append(names, item.Folder)
	}
	for _, name := range append(names, viewTrash) {
		item := qt.NewQListWidgetItem3(folderIcon(name), name)
		item.SetData(entryRole, qt.NewQVariant11(name))
		main.folders.AddItemWithItem(item)
	}
	main.folders.SetCurrentRow(0)
	main.folders.OnCurrentRowChanged(func(row int) {
		if row >= 0 {
			main.folder = main.folders.Item(row).Data(entryRole).ToString()
			main.fillList()
		}
	})

	main.reminder = qt.NewQFrame2()
	setName(main.reminder.QObject, "reminderBar")
	main.reminder.SetFrameShape(qt.QFrame__StyledPanel)
	row := qt.NewQHBoxLayout(main.reminder.QWidget)
	row.SetContentsMargins(10, 6, 6, 6)
	sign := qt.NewQLabel2()
	sign.SetPixmap(alertPixmap(qt.QStyle__SP_MessageBoxWarning, 20))
	row.AddWidget(sign.QWidget)
	row.AddWidget2(wrappedLabel("Keep a second copy of important files, and eject the drive before you unplug it. A forgotten password or lost authenticator can’t be recovered.").QWidget, 1)
	hide := qt.NewQPushButton3("&Hide")
	setName(hide.QObject, "hideReminder")
	hide.OnClicked(func() {
		settings := loadSettings()
		settings.WarningDismissed = true
		saveSettings(settings)
		main.applySettings()
	})
	row.AddWidget(hide.QWidget)

	right := qt.NewQWidget2()
	column := qt.NewQVBoxLayout(right)
	column.SetContentsMargins(0, 0, 0, 0)
	column.SetSpacing(4)
	column.AddWidget(main.reminder.QWidget)
	column.AddWidget2(main.pages.QWidget, 1)
	splitter := qt.NewQSplitter3(qt.Horizontal)
	splitter.AddWidget(main.folders.QWidget)
	splitter.AddWidget(right)
	splitter.SetChildrenCollapsible(false)
	splitter.SetStretchFactor(1, 1)
	splitter.SetSizes([]int{190, 790})
	splitter.SetContentsMargins(4, 4, 4, 4)
	main.window.SetCentralWidget(splitter.QWidget)
	qt.QWidget_SetTabOrder(main.search.QWidget, main.folders.QWidget)
	qt.QWidget_SetTabOrder(main.folders.QWidget, main.details.QWidget)
	qt.QWidget_SetTabOrder(main.details.QWidget, main.icons.QWidget)
}

func (main *mainWindow) buildStatusBar() {
	main.counts, main.space = qt.NewQLabel2(), qt.NewQLabel2()
	setName(main.counts.QObject, "counts")
	setName(main.space.QObject, "space")
	main.window.StatusBar().AddPermanentWidget(main.counts.QWidget)
	main.window.StatusBar().AddPermanentWidget(main.space.QWidget)
}

func (main *mainWindow) applySettings() {
	main.reminder.SetVisible(!loadSettings().WarningDismissed)
}

func (main *mainWindow) changeView(iconView bool) {
	main.setIconView(iconView)
	settings := loadSettings()
	settings.View = "details"
	if iconView {
		settings.View = "icons"
	}
	saveSettings(settings)
}

func (main *mainWindow) setIconView(iconView bool) {
	main.details.SelectionModel().ClearSelection()
	main.iconView = iconView
	main.detailsView.SetChecked(!iconView)
	main.iconsView.SetChecked(iconView)
	main.showPage()
}

func (main *mainWindow) refresh() {
	main.files, main.trash = vaultList(false), vaultList(true)
	for row := 0; row < main.folders.Count(); row++ {
		item := main.folders.Item(row)
		name := item.Data(entryRole).ToString()
		count := len(main.inFolder(name))
		if count > 0 && name != viewRecent {
			item.SetText(fmt.Sprintf("%s (%d)", name, count))
		} else {
			item.SetText(name)
		}
	}
	total, free := diskSpace(storageBase)
	if total > 0 {
		main.space.SetText(fmt.Sprintf("%s  %s free of %s", driveName(storageBase), formatSize(free), formatSize(total)))
	}
	main.fillList()
}

func (main *mainWindow) inFolder(folder string) []fileEntry {
	switch folder {
	case viewAll:
		return main.files
	case viewRecent:
		return main.files[:min(recentCount, len(main.files))]
	case viewTrash:
		return main.trash
	}
	matching := []fileEntry{}
	for _, entry := range main.files {
		if entry.Category == folder {
			matching = append(matching, entry)
		}
	}
	return matching
}

func (main *mainWindow) fillList() {
	// Emptying the list reports a changed selection, which still refers to the old files.
	main.model.SetRowCount(0)
	main.shown = main.inFolder(main.folder)
	for index, entry := range main.shown {
		cell := func(text string, sortValue *qt.QVariant) *qt.QStandardItem {
			item := qt.NewQStandardItem2(text)
			item.SetData(sortValue, sortRole)
			return item
		}
		name := cell(entry.Name, qt.NewQVariant11(entry.Name))
		name.SetIcon(documentIcon(entry.Category))
		name.SetToolTip(entry.Name)
		name.SetData(qt.NewQVariant4(index), entryRole)
		location := entry.Category + " / " + entry.Month
		size := cell(formatSize(uint64(entry.Size)), qt.NewQVariant6(entry.Size))
		size.SetTextAlignment(qt.AlignRight | qt.AlignVCenter)
		kind := lookFor(entry.Category).label
		main.model.AppendRow([]*qt.QStandardItem{
			name, cell(kind, qt.NewQVariant11(kind)), cell(location, qt.NewQVariant11(location)),
			cell(formatDate(entry.Modified), qt.NewQVariant6(entry.Modified)), size,
		})
	}
	main.proxy.SetFilterFixedString(strings.TrimSpace(main.search.Text()))
	main.showPage()
	main.updateActions()
}

func (main *mainWindow) showPage() {
	if main.proxy.RowCount(qt.NewQModelIndex()) > 0 {
		if main.iconView {
			main.pages.SetCurrentIndex(pageIcons)
		} else {
			main.pages.SetCurrentIndex(pageDetails)
		}
		return
	}
	switch {
	case strings.TrimSpace(main.search.Text()) != "":
		main.empty.SetText("No files match your search.")
	case main.folder == viewTrash:
		main.empty.SetText("Trash is empty. Files you delete wait here until you restore them or delete them permanently.")
	default:
		main.empty.SetText(fmt.Sprintf("No files here yet. Drag files into this window, or choose File > Add Files.\n\nPDF, Word, Excel, PowerPoint, OpenDocument and text files, up to %d MB each.", maxFileSizeMB))
	}
	main.pages.SetCurrentIndex(pageEmpty)
}

func (main *mainWindow) selected() []fileEntry {
	entries := []fileEntry{}
	for _, index := range main.details.SelectionModel().SelectedIndexes() {
		if index.Column() != columnName {
			continue
		}
		if row := index.DataWithRole(entryRole).ToInt(); row >= 0 && row < len(main.shown) {
			entries = append(entries, main.shown[row])
		}
	}
	return entries
}

func (main *mainWindow) inTrash() bool {
	return main.folder == viewTrash
}

func (main *mainWindow) updateActions() {
	entries := main.selected()
	some, one, trashed := len(entries) > 0, len(entries) == 1, main.inTrash()
	main.open.SetEnabled(some)
	main.export.SetEnabled(some)
	main.properties.SetEnabled(one)
	main.rename.SetEnabled(one && !trashed)
	main.cleanMetadata.SetEnabled(some && !trashed)
	main.remove.SetEnabled(some && !trashed)
	main.remove.SetVisible(!trashed)
	for _, action := range []*qt.QAction{main.restore, main.purge} {
		action.SetEnabled(some)
		action.SetVisible(trashed)
	}
	var size int64
	text := ""
	if some {
		for _, entry := range entries {
			size += entry.Size
		}
		text = countFiles(len(entries)) + " selected, " + formatSize(uint64(size))
	} else {
		visible := main.proxy.RowCount(qt.NewQModelIndex())
		for row := 0; row < visible; row++ {
			index := main.proxy.Index(row, columnName, qt.NewQModelIndex())
			size += main.shown[index.DataWithRole(entryRole).ToInt()].Size
		}
		text = countFiles(visible) + ", " + formatSize(uint64(size))
	}
	main.counts.SetText(text)
}

func (main *mainWindow) contextMenu(position *qt.QPoint) {
	menu := qt.NewQMenu(main.window.QWidget)
	setName(menu.QObject, "contextMenu")
	switch {
	case len(main.selected()) == 0:
		menu.QWidget.AddActions([]*qt.QAction{main.add, main.selectAll})
		menu.AddSeparator()
		menu.QWidget.AddActions([]*qt.QAction{main.detailsView, main.iconsView})
	case main.inTrash():
		menu.QWidget.AddActions([]*qt.QAction{main.open, main.export})
		menu.AddSeparator()
		menu.QWidget.AddActions([]*qt.QAction{main.restore, main.purge})
		menu.AddSeparator()
		menu.QWidget.AddAction(main.properties)
	default:
		menu.QWidget.AddActions([]*qt.QAction{main.open, main.export})
		menu.AddSeparator()
		menu.QWidget.AddActions([]*qt.QAction{main.rename, main.cleanMetadata, main.remove})
		menu.AddSeparator()
		menu.QWidget.AddAction(main.properties)
	}
	menu.ExecWithPos(position)
	menu.DeleteLater()
}

// Works through a list off the interface thread, with a progress dialog that appears
// only if it takes a while. Problems are collected and shown once at the end.
func (main *mainWindow) forEach(label string, count int, work func(index int) error, name func(index int) string, done func(finished int)) {
	if count == 0 || main.busy {
		return
	}
	main.busy = true
	progress := qt.NewQProgressDialog5(label, "Cancel", 0, count, main.window.QWidget)
	progress.SetWindowTitle(appName)
	progress.SetWindowModality(qt.WindowModal)
	progress.SetMinimumDuration(400)
	progress.SetValue(0)
	var cancelled atomic.Bool
	progress.OnCanceled(func() { cancelled.Store(true) })
	go func() {
		problems := []string{}
		finished := 0
		for index := 0; index < count && !cancelled.Load(); index++ {
			if err := work(index); err != nil {
				problems = append(problems, name(index)+": "+err.Error())
			} else {
				finished++
			}
			// The last step is left to the end, because reaching the maximum closes the dialog.
			if index+1 < count {
				mainthread.Start(func() {
					if main.busy {
						progress.SetValue(index + 1)
					}
				})
			}
		}
		mainthread.Start(func() {
			main.busy = false
			progress.Reset()
			progress.DeleteLater()
			main.refresh()
			done(finished)
			if len(problems) > 0 {
				shown := problems[:min(8, len(problems))]
				if hidden := len(problems) - len(shown); hidden > 0 {
					shown = append(shown, fmt.Sprintf("and %d more", hidden))
				}
				title := "One file had a problem."
				if len(problems) > 1 {
					title = fmt.Sprintf("%d files had problems.", len(problems))
				}
				showError(main.window.QWidget, title, strings.Join(shown, "\n"))
			}
		})
	}()
}

func (main *mainWindow) status(text string) {
	main.window.StatusBar().ShowMessage2(text, 5000)
}

func (main *mainWindow) addFiles(paths []string) {
	cleanedCount := 0
	main.forEach("Encrypting files…", len(paths), func(index int) error {
		_, cleaned, err := addFile(paths[index])
		if cleaned {
			cleanedCount++
		}
		return err
	}, func(index int) string { return filepath.Base(paths[index]) }, func(finished int) {
		if finished == 0 {
			return
		}
		text := "Added " + countFiles(finished) + "."
		if cleanedCount > 0 {
			text += " Metadata removed from " + countFiles(cleanedCount) + "."
		}
		main.status(text)
	})
}

func (main *mainWindow) overSelected(label, finishedText string, work func(entry fileEntry) error) {
	entries := main.selected()
	main.forEach(label, len(entries), func(index int) error { return work(entries[index]) },
		func(index int) string { return entries[index].Name },
		func(finished int) {
			if finished > 0 {
				main.status(fmt.Sprintf(finishedText, countFiles(finished)))
			}
		})
}

func (main *mainWindow) openSelected() {
	entries, trashed := main.selected(), main.inTrash()
	if len(entries) > 5 && !confirm(main.window.QWidget, "Open "+countFiles(len(entries))+"?", "Each one opens in its own window.", "Open") {
		return
	}
	main.overSelected("Opening files…", "Opened %s. Edits aren’t saved back to the locker.", func(entry fileEntry) error {
		return openEntry(entry, trashed)
	})
}

func (main *mainWindow) exportSelected() {
	entries, trashed := main.selected(), main.inTrash()
	if len(entries) == 1 {
		if destination := pickExportFile(main.window.QWidget, entries[0].Name); destination != "" {
			main.overSelected("Exporting…", "Exported %s. The copy isn’t encrypted.", func(entry fileEntry) error {
				return exportEntry(entry, trashed, destination)
			})
		}
		return
	}
	folder := pickExportFolder(main.window.QWidget)
	if folder == "" {
		return
	}
	main.overSelected("Exporting…", "Exported %s. The copies aren’t encrypted.", func(entry fileEntry) error {
		return exportEntry(entry, trashed, uniquePath(folder, entry.Name))
	})
}

func (main *mainWindow) renameSelected() {
	if entries := main.selected(); len(entries) == 1 && main.showRename(entries[0]) {
		main.refresh()
	}
}

func (main *mainWindow) trashSelected() {
	main.overSelected("Moving to Trash…", "Moved %s to Trash.", trashEntry)
}

func (main *mainWindow) restoreSelected() {
	main.overSelected("Restoring…", "Restored %s.", restoreEntry)
}

func (main *mainWindow) purgeSelected() {
	entries := main.selected()
	if len(entries) == 0 {
		return
	}
	what := "“" + entries[0].Name + "”"
	if len(entries) > 1 {
		what = countFiles(len(entries))
	}
	if confirm(main.window.QWidget, "Permanently delete "+what+"?", "This can’t be undone.", "Delete") {
		main.overSelected("Deleting…", "Deleted %s.", deleteEntry)
	}
}

func (main *mainWindow) cleanSelected() {
	if entries := main.selected(); len(entries) > 0 && confirmClean(main.window.QWidget, entries) {
		main.overSelected("Removing metadata…", "Removed metadata from %s.", func(entry fileEntry) error {
			return saveEntryMetadata(entry, nil, true)
		})
	}
}

func (main *mainWindow) showSelectedProperties(metadataFirst bool) {
	if entries := main.selected(); len(entries) == 1 && main.showProperties(entries[0], main.inTrash(), metadataFirst) {
		main.refresh()
	}
}

// Forgets the key and the file names, then asks for the password again.
func (main *mainWindow) lockNow() {
	main.window.Hide()
	main.search.Clear()
	main.model.SetRowCount(0)
	main.files, main.trash, main.shown = nil, nil, nil
	lockVault()
	if !unlockLocker() {
		qt.QCoreApplication_Quit()
		return
	}
	main.show()
}
