# Writes THIRD_PARTY_NOTICES.txt from the licenses of everything linked into DPLocker.
# Usage: python tools/collect_notices.py <MSYS2 ucrt64 folder> <wxWidgets source folder>
# The wxWidgets source is unpacked by the build into <target folder>/release/wxWidgets.
import json
import pathlib
import subprocess
import sys

licenses = pathlib.Path(sys.argv[1]) / "share/licenses"
wx = pathlib.Path(sys.argv[2])

# What isn't a Rust package: heading, source code, license files.
LIBRARIES = [
    ("wxWidgets", "https://github.com/wxWidgets/wxWidgets", [wx / "docs/licence.txt", wx / "docs/lgpl.txt"]),
    ("libpng (in wxWidgets)", "http://www.libpng.org", [wx / "src/png/LICENSE"]),
    ("zlib (in wxWidgets)", "https://zlib.net", [wx / "src/zlib/LICENSE"]),
    ("Expat (in wxWidgets)", "https://github.com/libexpat/libexpat", [wx / "src/expat/COPYING"]),
    ("libjpeg (in wxWidgets)", "https://ijg.org", [wx / "src/jpeg/README"]),
    ("libtiff (in wxWidgets)", "https://gitlab.com/libtiff/libtiff", [wx / "src/tiff/LICENSE.md"]),
    ("PCRE2 (in wxWidgets)", "https://github.com/PCRE2Project/pcre2", [wx / "3rdparty/pcre/LICENCE.md"]),
    ("NanoSVG (in wxWidgets)", "https://github.com/memononen/nanosvg", [wx / "3rdparty/nanosvg/LICENSE.txt"]),
    ("mingw-w64 runtime and winpthreads", "https://www.mingw-w64.org",
     [licenses / "crt/COPYING.MinGW-w64-runtime.txt", licenses / "winpthreads/COPYING"]),
    ("GCC runtime (libgcc, libstdc++)", "https://gcc.gnu.org", [licenses / "gcc/COPYING3", licenses / "gcc/COPYING.RUNTIME"]),
    ("Rust standard library", "https://github.com/rust-lang/rust", []),
]
NOTES = {"Rust standard library": "License: MIT OR Apache-2.0, both reproduced below. Copyright (c) The Rust Project Contributors."}
TARGETS = ["x86_64-pc-windows-gnu", "x86_64-unknown-linux-gnu"]


def read(path):
    files = sorted(p for p in path.rglob("*") if p.is_file()) if path.is_dir() else [path]
    if not files:
        sys.exit(f"nothing in {path}")
    return "\n\n".join(p.read_text(encoding="utf-8", errors="replace").strip() for p in files)


def cargo(*arguments):
    return subprocess.run(["cargo", *arguments, "--locked"], capture_output=True, text=True, encoding="utf-8", check=True).stdout


def crates():
    details = {(p["name"], p["version"]): p for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"]}
    used = set()
    for target in TARGETS:
        for row in cargo("tree", "-e", "normal", "--prefix", "none", "--target", target).splitlines():
            words = row.split()
            # Macros only run while building; nothing of them ends up in the program.
            if len(words) > 1 and words[0] != "dplocker" and "(proc-macro)" not in row:
                used.add((words[0], words[1].lstrip("v")))
    for key in sorted(used):
        package = details[key]
        folder = pathlib.Path(package["manifest_path"]).parent
        found = [p for p in sorted(folder.iterdir()) if p.is_file() and p.name.upper().startswith(("LICENSE", "LICENCE", "NOTICE", "COPYING", "COPYRIGHT", "UNLICENSE"))]
        text = f"License: {package['license'] or 'see below'}\nSource: {package['repository'] or 'https://crates.io/crates/' + key[0]}"
        if not found:
            text += "\nBy: " + (", ".join(a.split(" <")[0] for a in package["authors"]) or "the " + key[0] + " authors")
        yield f"{key[0]} {key[1]}", text, [read(p) for p in found]


rule = "=" * 80
seen = {}


def section(name, intro, texts):
    body = []
    for text in texts:
        # Many Rust packages share the same license text, so it is printed once.
        words = " ".join(text.split())
        if words in seen:
            body.append(f"(Same license text as under {seen[words]}.)")
        else:
            seen[words] = name
            body.append(text)
    return f"{rule}\n{name}\n{rule}\n\n" + "\n\n".join([intro, *body]) + "\n"


parts = ["DPLocker includes the following open-source software. Each component is\ndistributed under its own license, reproduced below.\n"]
parts += [section(name, "\n".join([f"Source: {source}", *filter(None, [NOTES.get(name)])]), [read(p) for p in files]) for name, source, files in LIBRARIES]
parts += [section(*crate) for crate in crates()]
target = pathlib.Path(__file__).resolve().parent.parent / "THIRD_PARTY_NOTICES.txt"
target.write_text("\n".join(parts).replace("\r\n", "\n"), encoding="utf-8", newline="\n")
print(f"{target.name}: {target.stat().st_size // 1024} KB, {len(parts) - 1} components")
