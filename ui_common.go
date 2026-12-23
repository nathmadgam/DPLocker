// Shared pieces of the interface: icons, messages, formatting and small form helpers.
package main

import (
	"bytes"
	_ "embed"
	"fmt"
	"image/jpeg"
	"image/png"
	"path/filepath"
	"strings"
	"time"

	qt "github.com/mappu/miqt/qt6"
	"github.com/mappu/miqt/qt6/mainthread"
)

const (
	appName    = "DPLocker"
	websiteURL = "https://datalprojects.com"
)

//go:embed assets/icon.png
var iconPNG []byte

//go:embed assets/photo.jpg
var photoJPEG []byte

func setUpApplication() {
	qt.QCoreApplication_SetApplicationName(appName)
	qt.QCoreApplication_SetApplicationVersion(appVersion)
	qt.QGuiApplication_SetApplicationDisplayName(appName)
	qt.QGuiApplication_SetDesktopFileName("dplocker")
	// Locking hides the main window, which must not end the program.
	qt.QGuiApplication_SetQuitOnLastWindowClosed(false)
	qt.QGuiApplication_SetWindowIcon(qt.NewQIcon2(pixmapFromPNG(iconPNG)))
}

func pixmapFromPNG(data []byte) *qt.QPixmap {
	pixmap := qt.NewQPixmap()
	pixmap.LoadFromDataWithData(data)
	return pixmap
}

// The Windows build links only Qt's PNG reader, so the photo is converted by Go first.
func photoPixmap() *qt.QPixmap {
	photo, err := jpeg.Decode(bytes.NewReader(photoJPEG))
	if err != nil {
		return qt.NewQPixmap()
	}
	var buffer bytes.Buffer
	png.Encode(&buffer, photo)
	return pixmapFromPNG(buffer.Bytes())
}

// Uses the system's own icon when it has one, so the toolbar matches other programs.
func themeIcon(fallback qt.QStyle__StandardPixmap, names ...string) *qt.QIcon {
	for _, name := range names {
		if icon := qt.QIcon_FromTheme(name); !icon.IsNull() {
			return icon
		}
	}
	if icon := qt.QApplication_Style().StandardIcon(fallback, nil, nil); !icon.IsNull() {
		return icon
	}
	return qt.QGuiApplication_WindowIcon()
}

func alertPixmap(icon qt.QStyle__StandardPixmap, size int) *qt.QPixmap {
	return qt.QApplication_Style().StandardIcon(icon, nil, nil).Pixmap2(size, size)
}

type typeLook struct {
	label, badge string
	color        *qt.QColor
}

func lookFor(categoryName string) typeLook {
	switch categoryName {
	case "PDFs":
		return typeLook{"PDF document", "PDF", qt.NewQColor3(200, 48, 44)}
	case "Word Documents":
		return typeLook{"Document", "W", qt.NewQColor3(43, 98, 204)}
	case "Spreadsheets":
		return typeLook{"Spreadsheet", "X", qt.NewQColor3(28, 122, 66)}
	case "Presentations":
		return typeLook{"Presentation", "P", qt.NewQColor3(200, 86, 28)}
	}
	return typeLook{"Text file", "TXT", qt.NewQColor3(96, 104, 118)}
}

var documentIcons = map[string]*qt.QIcon{}

// A page with a colored label, drawn at each size so it stays sharp.
func documentIcon(categoryName string) *qt.QIcon {
	if icon, ok := documentIcons[categoryName]; ok {
		return icon
	}
	look := lookFor(categoryName)
	icon := qt.NewQIcon()
	for _, size := range []int{16, 20, 24, 32, 48, 64, 96, 128} {
		pixmap := qt.NewQPixmap2(size, size)
		pixmap.FillWithFillColor(qt.NewQColor11(0, 0, 0, 0))
		painter := qt.NewQPainter2(pixmap.QPaintDevice)
		painter.SetRenderHint(qt.QPainter__Antialiasing)
		unit := float64(size) / 32
		page := qt.NewQPainterPath()
		page.MoveTo2(6*unit, 1.5*unit)
		page.LineTo2(20*unit, 1.5*unit)
		page.LineTo2(26.5*unit, 8*unit)
		page.LineTo2(26.5*unit, 30.5*unit)
		page.LineTo2(6*unit, 30.5*unit)
		page.CloseSubpath()
		painter.FillPath(page, qt.NewQBrush3(qt.NewQColor3(252, 252, 253)))
		painter.SetPenWithPen(qt.NewQPen4(qt.NewQBrush3(qt.NewQColor3(138, 146, 160)), max(1, unit)))
		painter.DrawPath(page)
		painter.SetPenWithStyle(qt.NoPen)
		painter.SetBrush(qt.NewQBrush3(look.color))
		painter.DrawRoundedRect(qt.NewQRectF4(2*unit, 14*unit, 28*unit, 12*unit), 1.5*unit, 1.5*unit)
		if size >= 24 {
			font := qt.NewQFont5(qt.QApplication_Font())
			font.SetPixelSize(int(9.5 * unit))
			font.SetBold(true)
			painter.SetFont(font)
			painter.SetPen(qt.NewQColor3(255, 255, 255))
			painter.DrawText5(qt.NewQRectF4(2*unit, 14*unit, 28*unit, 12*unit), int(qt.AlignCenter), look.badge)
		}
		painter.End()
		icon.AddPixmap(pixmap)
	}
	documentIcons[categoryName] = icon
	return icon
}

func formatSize(size uint64) string {
	units := []string{"bytes", "KB", "MB", "GB", "TB"}
	value, index := float64(size), 0
	for value >= 1024 && index < len(units)-1 {
		value /= 1024
		index++
	}
	if index == 0 || value >= 10 {
		return fmt.Sprintf("%.0f %s", value, units[index])
	}
	return fmt.Sprintf("%.1f %s", value, units[index])
}

func formatDate(milliseconds int64) string {
	return qt.QLocale_System().ToString18(qt.QDateTime_FromMSecsSinceEpoch(milliseconds), qt.QLocale__ShortFormat)
}

// PDF dates look like D:20261110172935+08'00'; Office and OpenDocument use ISO 8601.
func formatMetadataDate(value string) string {
	if digits := strings.TrimPrefix(value, "D:"); digits != value && len(digits) >= 12 {
		if parsed, err := time.ParseInLocation("200601021504", digits[:12], time.Local); err == nil {
			return formatDate(parsed.UnixMilli())
		}
	}
	for _, layout := range []string{time.RFC3339, "2006-01-02T15:04:05.999999999", "2006-01-02"} {
		if parsed, err := time.ParseInLocation(layout, value, time.Local); err == nil {
			return formatDate(parsed.UnixMilli())
		}
	}
	return value
}

func countFiles(count int) string {
	if count == 1 {
		return "1 file"
	}
	return fmt.Sprintf("%d files", count)
}

// Backend errors are short lowercase phrases; on screen they are sentences.
func sentence(text string) string {
	if text == "" {
		return ""
	}
	text = strings.ToUpper(text[:1]) + text[1:]
	if !strings.ContainsAny(text[len(text)-1:], ".!?") {
		text += "."
	}
	return text
}

func showError(parent *qt.QWidget, message, detail string) {
	box := qt.NewQMessageBox6(qt.QMessageBox__Critical, appName, message, qt.QMessageBox__Ok, parent)
	box.SetTextFormat(qt.PlainText)
	box.SetInformativeText(detail)
	box.Exec()
	box.DeleteLater()
}

func showInformation(parent *qt.QWidget, message, detail string) {
	box := qt.NewQMessageBox6(qt.QMessageBox__Information, appName, message, qt.QMessageBox__Ok, parent)
	box.SetTextFormat(qt.PlainText)
	box.SetInformativeText(detail)
	box.Exec()
	box.DeleteLater()
}

// Asks before something that can't be undone. Cancel is the default button.
func confirm(parent *qt.QWidget, message, detail, action string) bool {
	box := qt.NewQMessageBox6(qt.QMessageBox__Warning, appName, message, qt.QMessageBox__NoButton, parent)
	box.SetTextFormat(qt.PlainText)
	box.SetInformativeText(detail)
	accept := box.AddButton2(action, qt.QMessageBox__AcceptRole)
	cancel := box.AddButtonWithButton(qt.QMessageBox__Cancel)
	box.SetDefaultButton(cancel)
	box.SetEscapeButton(cancel.QAbstractButton)
	box.Exec()
	accepted := box.ClickedButton() != nil && box.ClickedButton().UnsafePointer() == accept.QAbstractButton.UnsafePointer()
	box.DeleteLater()
	return accepted
}

// Runs slow work (key derivation, downloads, big files) off the interface thread and
// comes back to it with the result.
func inBackground(work func() error, done func(error)) {
	go func() {
		err := work()
		mainthread.Start(func() { done(err) })
	}()
}

func newDialog(parent *qt.QWidget, title string) *qt.QDialog {
	dialog := qt.NewQDialog(parent)
	dialog.SetWindowTitle(title)
	dialog.SetWindowFlag2(qt.WindowContextHelpButtonHint, false)
	return dialog
}

func passwordField(name string) *qt.QLineEdit {
	field := qt.NewQLineEdit2()
	setName(field.QObject, name)
	field.SetEchoMode(qt.QLineEdit__Password)
	return field
}

func codeField(name string) *qt.QLineEdit {
	field := qt.NewQLineEdit2()
	setName(field.QObject, name)
	field.SetMaxLength(7)
	field.SetPlaceholderText("6 digits")
	field.SetInputMethodHints(qt.ImhDigitsOnly)
	return field
}

func wrappedLabel(text string) *qt.QLabel {
	label := qt.NewQLabel3(text)
	label.SetWordWrap(true)
	return label
}

// Red text that reads well on both light and dark windows.
func errorLabel(name string) *qt.QLabel {
	label := wrappedLabel("")
	setName(label.QObject, name)
	color := "#c42b1c"
	if isDark() {
		color = "#ff99a4"
	}
	label.SetStyleSheet("color: " + color)
	label.SetVisible(false)
	return label
}

func setError(label *qt.QLabel, text string) {
	label.SetText(sentence(text))
	label.SetVisible(text != "")
}

func isDark() bool {
	return qt.QGuiApplication_Palette().ColorWithCr(qt.QPalette__Window).Lightness() < 128
}

func baseName(name string) string {
	return strings.TrimSuffix(name, filepath.Ext(name))
}

// Office lists the file types the locker takes, for the Open dialog.
func fileFilter() string {
	patterns := []string{}
	groups := []string{}
	for _, item := range categories {
		own := []string{}
		for _, extension := range item.Extensions {
			own = append(own, "*."+extension)
		}
		patterns = append(patterns, own...)
		groups = append(groups, item.Folder+" ("+strings.Join(own, " ")+")")
	}
	return "All accepted files (" + strings.Join(patterns, " ") + ");;" + strings.Join(groups, ";;")
}

// QObject.SetObjectName takes a string view that Go can't keep alive safely.
func setName(object *qt.QObject, name string) {
	object.SetProperty("objectName", qt.NewQVariant11(name))
}

// "USB Drive (E:)", or just "E:" when the drive has no label. Linux has long mount paths
// instead of letters, so there the label is enough.
func storageTitle() string {
	name := driveName(storageBase)
	for _, drive := range removableDrives() {
		if driveName(drive.Path) == name && drive.Label != "" && drive.Label != name {
			if strings.HasPrefix(name, "/") {
				return drive.Label
			}
			return drive.Label + " (" + name + ")"
		}
	}
	return name
}
