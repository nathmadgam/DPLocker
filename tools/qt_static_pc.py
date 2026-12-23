# MSYS2's qt6-static package ships no pkg-config files, which the Go Qt bindings need.
# This writes Qt6Core.pc and Qt6Widgets.pc from the link metadata (.prl) Qt does ship.
# Usage: python qt_static_pc.py <qt6-static folder> <output folder>
import pathlib
import re
import sys

prefix = pathlib.Path(sys.argv[1]).resolve()
output = pathlib.Path(sys.argv[2])
sources = [
    prefix / "share/qt6/plugins/platforms/qwindows.prl",
    prefix / "share/qt6/plugins/styles/qmodernwindowsstyle.prl",
    prefix / "lib/Qt6Widgets.prl",
]
paths = {
    "$$[QT_INSTALL_PREFIX]": prefix.as_posix(),
    "$$[QT_INSTALL_LIBS]": (prefix / "lib").as_posix(),
    "$$[QT_INSTALL_PLUGINS]": (prefix / "share/qt6/plugins").as_posix(),
}
libraries = []
version = ""
for source in sources:
    text = source.read_text()
    version = re.search(r"^QMAKE_PRL_VERSION = (.*)$", text, re.M).group(1)
    line = re.search(r"^QMAKE_PRL_LIBS = (.*)$", text, re.M).group(1)
    for token, folder in paths.items():
        line = line.replace(token, folder)
    for item in line.split():
        if item not in libraries:
            libraries.append(item)
objects = [item for item in libraries if item.endswith(".obj")]
archives = [item for item in libraries if not item.endswith(".obj")]
include = (prefix / "include/qt6").as_posix()
modules = ["QtCore", "QtGui", "QtWidgets"]
cflags = " ".join([f"-I{include}"] + [f"-I{include}/{name}" for name in modules])
defines = "-DQT_CORE_LIB -DQT_GUI_LIB -DQT_WIDGETS_LIB -DQT_NO_DEBUG"
libs = " ".join(objects + ["-Wl,--start-group"] + archives + ["-Wl,--end-group", "-static", "-lstdc++"])
output.mkdir(parents=True, exist_ok=True)
for name in ["Qt6Core", "Qt6Widgets"]:
    link = f"Libs: {libs}\n" if name == "Qt6Widgets" else ""
    (output / f"{name}.pc").write_text(
        f"Name: {name}\nDescription: static {name}\nVersion: {version}\nCflags: {cflags} {defines}\n{link}", newline="\n")
print(f"Qt {version} static pkg-config files written to {output}")
