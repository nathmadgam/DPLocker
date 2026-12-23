#!/usr/bin/env sh
# Builds the release files into dist/. Needs Rust 1.90+ (https://rustup.rs).
#
# Linux: DPLocker-<version>-linux-x86_64.tar.gz. On Ubuntu/Debian it needs:
#   apt install g++ cmake pkg-config libclang-dev libgtk-3-dev libpng-dev libjpeg-dev libtiff-dev \
#     libexpat1-dev libxkbcommon-dev libgl1-mesa-dev libglu1-mesa-dev
# Windows: DPLocker.exe, the portable zip and the installer. Run it in an MSYS2 UCRT64
#   shell with the x86_64-pc-windows-gnu Rust toolchain, after
#   pacman -S zip mingw-w64-ucrt-x86_64-{gcc,cmake,ninja,clang,nsis}
#
# The first build compiles wxWidgets and takes several minutes.
set -eu
cd "$(dirname "$0")"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
SYSTEM="$(uname -s)"
if [ "$SYSTEM" = Linux ]; then native() { echo "$1"; }; else native() { cygpath -m "$1"; }; fi
TARGET="${CARGO_TARGET_DIR:-$(native "$PWD")/target}"
CRATES="${CARGO_HOME:-$(native "$HOME")/.cargo}"

# Keeps the folder names of the computer it was built on out of the program.
tab="$(printf '\037')"
flags="--remap-path-prefix=$(native "$PWD")=${tab}--remap-path-prefix=$CRATES=${tab}--remap-path-prefix=$TARGET="
if [ "$SYSTEM" != Linux ]; then
  back() { echo "$1" | tr / '\\'; }
  flags="$flags${tab}--remap-path-prefix=$(back "$CRATES")=${tab}--remap-path-prefix=$(back "$TARGET")="
  flags="$flags${tab}-Ctarget-feature=+crt-static${tab}-Clink-arg=-static"
fi
export CARGO_ENCODED_RUSTFLAGS="$flags"
case "$TARGET$CRATES" in
  *" "*) ;; # The C++ build can't take a folder with a space here.
  *) export CXXFLAGS="-ffile-prefix-map=$TARGET= -ffile-prefix-map=$CRATES=" ;;
esac
cargo build --release --locked
mkdir -p dist

if [ "$SYSTEM" = Linux ]; then
  NAME="DPLocker-$VERSION-linux-x86_64"
  rm -rf "dist/$NAME" && mkdir -p "dist/$NAME"
  cp "$TARGET/release/DPLocker" "dist/$NAME/"
  cp LICENSE "dist/$NAME/LICENSE.txt"
  cp THIRD_PARTY_NOTICES.txt "dist/$NAME/"
  cp installer/LINUX-README.txt "dist/$NAME/README.txt"
  tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
  (cd dist && sha256sum "$NAME.tar.gz")
  exit 0
fi

cp "$TARGET/release/DPLocker.exe" dist/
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
