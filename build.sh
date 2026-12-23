#!/usr/bin/env sh
# Builds the release files into dist/.
#
# Linux: DPLocker-<version>-linux-x86_64.tar.gz. Needs Go 1.26+, g++, pkg-config and the
#   Qt 6.4+ development files (Ubuntu/Debian: apt install g++ pkg-config qt6-base-dev).
# Windows: DPLocker.exe, the portable zip and the installer. Run it in an MSYS2 UCRT64
#   shell with Go 1.26+ and go-winres (go install github.com/tc-hib/go-winres@latest), after
#   pacman -S zip mingw-w64-ucrt-x86_64-{gcc,pkgconf,python,nsis,qt6-static,freetype,harfbuzz,glib2,openssl,libb2}
#
# The first build compiles the Qt bindings and takes several minutes.
set -eu
cd "$(dirname "$0")"
VERSION="$(sed -n 's/.*appVersion *= *"\(.*\)".*/\1/p' main.go)"
export CGO_ENABLED=1
mkdir -p dist

if [ "$(uname -s)" = Linux ]; then
  NAME="DPLocker-$VERSION-linux-x86_64"
  rm -rf "dist/$NAME" && mkdir -p "dist/$NAME"
  go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o "dist/$NAME/DPLocker" .
  cp LICENSE "dist/$NAME/LICENSE.txt"
  cp THIRD_PARTY_NOTICES.txt "dist/$NAME/"
  cp installer/LINUX-README.txt "dist/$NAME/README.txt"
  tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
  (cd dist && sha256sum "$NAME.tar.gz")
  exit 0
fi

# Qt's static package has no pkg-config files, so they are written here first.
python tools/qt_static_pc.py "$(cygpath -m "${MINGW_PREFIX:-/ucrt64}")/qt6-static" dist/pkgconfig
export PKG_CONFIG_PATH="$(cygpath -m "$PWD/dist/pkgconfig")" CGO_LDFLAGS_ALLOW='.*'
go-winres make --arch amd64 --in winres/winres.json --out rsrc
go build -trimpath -buildvcs=false -tags windowsqtstatic -ldflags "-s -w -H windowsgui -buildid=" -o dist/DPLocker.exe .

rm -rf dist/portable && mkdir -p dist/portable
cp dist/DPLocker.exe dist/portable/
cp LICENSE dist/portable/LICENSE.txt
cp THIRD_PARTY_NOTICES.txt dist/portable/
cp installer/PORTABLE-README.txt dist/portable/README.txt
rm -f "dist/DPLocker-$VERSION-portable.zip"
(cd dist/portable && zip -q -9 "../DPLocker-$VERSION-portable.zip" ./*)

(cd installer && makensis -V2 -DVERSION="$VERSION" dplocker.nsi)
(cd dist && sha256sum "DPLocker-$VERSION"-*.zip "DPLocker-$VERSION"-*.exe $(ls "DPLocker-$VERSION"-*.tar.gz 2>/dev/null) > SHA256SUMS.txt)
echo "Built dist/DPLocker-$VERSION-portable.zip and dist/DPLocker-$VERSION-setup.exe"
