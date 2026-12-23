# Writes THIRD_PARTY_NOTICES.txt from the licenses of everything linked into DPLocker.
# Usage (Windows, MSYS2 UCRT64): python tools/collect_notices.py <ucrt64 folder>
import os
import pathlib
import subprocess
import sys

root = pathlib.Path(sys.argv[1])
licenses = root / "share/licenses"
qt = root / "qt6-static/share/licenses/qt6"

# Libraries the Windows build links in statically: heading, source code, license files.
LIBRARIES = [
    ("Qt 6 (Core, Gui, Widgets, OpenGL)", "https://download.qt.io/official_releases/qt/",
     [qt / "LGPL-3.0-only.txt", licenses / "gcc/COPYING3"]),
    ("GLib", "https://gitlab.gnome.org/GNOME/glib", [licenses / "glib2/COPYING"]),
    ("GNU gettext (libintl)", "https://www.gnu.org/software/gettext/", []),
    ("GNU libiconv", "https://www.gnu.org/software/libiconv/", []),
    ("OpenSSL", "https://github.com/openssl/openssl", [licenses / "openssl"]),
    ("FreeType", "https://freetype.org", [licenses / "freetype"]),
    ("HarfBuzz", "https://github.com/harfbuzz/harfbuzz", [licenses / "harfbuzz"]),
    ("Graphite2", "https://github.com/silnrsi/graphite", []),
    ("libpng", "http://www.libpng.org", [licenses / "libpng"]),
    ("zlib", "https://zlib.net", [licenses / "zlib"]),
    ("bzip2", "https://sourceware.org/bzip2/", [licenses / "bzip2"]),
    ("Brotli", "https://github.com/google/brotli", [licenses / "brotli"]),
    ("PCRE2", "https://github.com/PCRE2Project/pcre2", [licenses / "pcre2"]),
    ("BLAKE2 (libb2)", "https://github.com/BLAKE2/libb2", [licenses / "libb2"]),
    ("mingw-w64 runtime and winpthreads", "https://www.mingw-w64.org",
     [licenses / "crt/COPYING.MinGW-w64-runtime.txt", licenses / "winpthreads/COPYING"]),
    ("GCC runtime (libgcc, libstdc++)", "https://gcc.gnu.org", [licenses / "gcc/COPYING.RUNTIME"]),
]
NOTES = {
    "GNU gettext (libintl)": "Licensed under the GNU LGPL 2.1 or later, reproduced under GLib.",
    "GNU libiconv": "Licensed under the GNU LGPL 2.1 or later, reproduced under GLib.",
    "Graphite2": "Licensed under the GNU LGPL 2.1 or later, reproduced under GLib.",
    "GCC runtime (libgcc, libstdc++)": "GNU GPL 3 (reproduced under Qt) with the runtime library exception below.",
}
QT_NOTE = """DPLocker's windows are drawn with Qt, used under the GNU Lesser General Public License
version 3. Qt is unmodified. The Windows program contains Qt; the Linux program uses the
copy installed on the system. DPLocker's own source code and build script are public at
https://github.com/nathmadgam/DPLocker, so you can rebuild it with your own version of Qt
or of the other LGPL libraries listed here."""


def read(path):
    files = sorted(p for p in path.rglob("*") if p.is_file()) if path.is_dir() else [path]
    return "\n\n".join(p.read_text(encoding="utf-8", errors="replace").strip() for p in files)


def go_modules():
    modules = {}
    for tags, system in (("windowsqtstatic", "windows"), ("", "linux")):
        output = subprocess.run(["go", "list", "-deps", "-e", "-tags", tags, "-f", "{{with .Module}}{{.Path}}|{{.Version}}|{{.Dir}}{{end}}", "."],
                                capture_output=True, text=True, check=True, env={**os.environ, "GOOS": system}).stdout
        for line in output.splitlines():
            path, version, folder = line.split("|")
            if version:
                modules[path] = (version, pathlib.Path(folder))
    for path, (version, folder) in sorted(modules.items()):
        found = [p for p in sorted(folder.iterdir()) if p.name.upper().startswith(("LICENSE", "LICENCE", "NOTICE", "COPYING"))]
        if not found:
            sys.exit(f"no license file in {folder}")
        yield f"{path} {version}", "\n\n".join(read(p) for p in found)


line = "=" * 80
parts = ["DPLocker includes the following open-source software. Each component is\ndistributed under its own license, reproduced in full below.\n"]
for name, source, files in LIBRARIES:
    intro = [f"Source: {source}"]
    if name.startswith("Qt"):
        intro.append(QT_NOTE)
    if name in NOTES:
        intro.append(NOTES[name])
    parts.append(f"{line}\n{name}\n{line}\n\n" + "\n\n".join(intro + [read(p) for p in files]) + "\n")
for name, text in go_modules():
    parts.append(f"{line}\n{name}\n{line}\n\n{text}\n")
target = pathlib.Path(__file__).resolve().parent.parent / "THIRD_PARTY_NOTICES.txt"
target.write_text("\n".join(parts).replace("\r\n", "\n"), encoding="utf-8", newline="\n")
print(f"{target.name}: {target.stat().st_size // 1024} KB")
