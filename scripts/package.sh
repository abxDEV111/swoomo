#!/usr/bin/env bash
# Builds the packages in target/package/: an AppImage, a .deb and the source.
# The AGPL asks for the source beside every package that is given away. The programs
# need only glibc 2.17 (CentOS 7), whatever this PC runs.
# Needs mksquashfs and dpkg-deb. Run scripts/build-ffmpeg.sh once before.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n '/^\[workspace.package\]/,/^version/s/^version = "\(.*\)"/\1/p' Cargo.toml)
target=x86_64-unknown-linux-gnu
out=target/package tree=target/package/tree
[ -x .deps/sw/bin/ffmpeg ] || { echo "FFmpeg is not built yet. Run scripts/build-ffmpeg.sh first."; exit 1; }

# Tools, checked against known sums. The compiler targets the old glibc.
mkdir -p .deps/src .deps/zig .deps/libinput
get() { # name, sha256, url
  [ -f ".deps/src/$1" ] || { curl -fsSL -o ".deps/src/$1.part" "$3" && mv ".deps/src/$1.part" ".deps/src/$1"; }
  echo "$2  .deps/src/$1" | sha256sum -c --quiet
}
get zig.tar.xz 3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a \
  https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz
get cargo-zigbuild.tar.xz 20a4b392889ff06823585df5df214db0ba10d083763efe2aa52f097f3fbb6715 \
  https://github.com/rust-cross/cargo-zigbuild/releases/download/v0.25.1/cargo-zigbuild-x86_64-unknown-linux-musl.tar.xz
get appimage-runtime 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d \
  https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
get libxcb1.deb 87d9ed9340dc3cb6d7ce024d2e046a659d91356863083715d2c428a32e908833 \
  http://archive.debian.org/debian/pool/main/libx/libxcb/libxcb1_1.13.1-2_amd64.deb
[ -x .deps/zig/zig ] || tar xf .deps/src/zig.tar.xz -C .deps/zig --strip-components=1
[ -x .deps/zig/cargo-zigbuild ] || tar xf .deps/src/cargo-zigbuild.tar.xz -C .deps/zig --strip-components=1 --wildcards '*/cargo-zigbuild'
export PATH="$PWD/.deps/zig:$PATH"

# A stand-in to link the click helper against. The real libinput is newer than
# glibc 2.17, and the helper finds the user's own one when it starts.
sed 's/.*/void &(void) {}/' packaging/libinput.symbols >.deps/libinput/libinput.c
zig cc -target x86_64-linux-gnu.2.17 -shared -Wl,-soname,libinput.so.10 -o .deps/libinput/libinput.so .deps/libinput/libinput.c

rustup target list --installed | grep -qx $target || rustup target add $target
cargo zigbuild --release --target $target.2.17 -p swoomo-cli -p swoomo-desktop -p swoomo-keys
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-L native=$PWD/.deps/libinput" \
  cargo zigbuild --release --target $target.2.17 -p swoomo-input

# What both packages contain.
rm -rf "$out"; mkdir -p $tree/usr/{bin,lib/swoomo,share/applications,share/icons/hicolor/scalable/apps,share/swoomo,share/doc/swoomo}
lib=$tree/usr/lib/swoomo
install -s -m755 target/$target/release/{swoomo,swoomo-app,swoomo-input,swoomo-keys} $lib/
install -s -m755 .deps/sw/bin/ffmpeg $lib/swoomo-ffmpeg
ln -s ../lib/swoomo/swoomo ../lib/swoomo/swoomo-app $tree/usr/bin/
install -m644 packaging/swoomo.desktop $tree/usr/share/applications/
install -m644 packaging/swoomo.svg $tree/usr/share/icons/hicolor/scalable/apps/
# Not active: udev reads it only after the user copies it to /etc.
install -m644 packaging/70-swoomo-clicks.rules $tree/usr/share/swoomo/
{
  echo "Swoomo $version, Copyright (c) 2026 The Swoomo contributors."
  echo "Licensed under the GNU AGPL, version 3 or later. The text is at the end."
  echo "Its source, with that of FFmpeg, x264, dav1d and OpenH264, is in"
  echo "swoomo-$version-source.tar.xz, offered at the same place as this package."
  echo; echo "swoomo-ffmpeg is FFmpeg 9.1 with x264 and dav1d, all unchanged, built by"
  echo "scripts/build-ffmpeg.sh. Together they are under the GPL, version 2 or later."
  echo "FFmpeg's own licence is the LGPL 2.1 or later."
  echo; echo "OpenH264 2.7.0:"; tar xOf .deps/src/openh264.tar.gz --wildcards '*/LICENSE'
  echo; echo "x264 (Copyright (C) 2003-2025 x264 project):"; tar xOf .deps/src/x264.tar.gz --wildcards 'x264-*/COPYING'
  echo; echo "dav1d 1.5.5, which reads AV1:"; tar xOf .deps/src/dav1d.tar.xz --wildcards 'dav1d-*/COPYING'
  echo; echo "FFmpeg:"; tar xOf .deps/src/ffmpeg.tar.xz --wildcards '*/COPYING.LGPLv2.1'
  echo; echo "RNNoise 0.2, which takes noise out of the voice:"; cat crates/voice/rnnoise/COPYING
  echo; echo "Inter, the typeface inside swoomo and swoomo-app:"; cat crates/notes/assets/Inter-OFL.txt
  echo; echo "Noto Sans SC, for the Chinese texts of swoomo-app. Only the letters it needs:"; cat apps/desktop/assets/NotoSansSC-OFL.txt
  echo; echo "The Rust packages inside the programs: see rust-packages.txt beside this file."
  echo; echo "Swoomo:"; cat LICENSE
} >$tree/usr/share/doc/swoomo/copyright
scripts/licences.py >$tree/usr/share/doc/swoomo/rust-packages.txt
install -m644 CHANGELOG.md $tree/usr/share/doc/swoomo/

for f in $lib/*; do
  new=$(objdump -T "$f" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)
  [ "$(printf '%s\nGLIBC_2.17\n' "$new" | sort -V | tail -1)" = GLIBC_2.17 ] || { echo "$f needs $new"; exit 1; }
  echo "$(basename "$f"): $(du -h "$f" | cut -f1), $new, needs$(objdump -p "$f" | awk '/NEEDED/{printf " %s", $2}')"
done

appimage() {
  local dir=$out/AppDir
  cp -a $tree $dir
  install -m755 packaging/AppRun $dir/AppRun
  # For Ubuntu 16.04 only. See AppRun.
  mkdir $dir/usr/lib/swoomo/old $out/xcb
  dpkg-deb -x .deps/src/libxcb1.deb $out/xcb
  cp -L $out/xcb/usr/lib/x86_64-linux-gnu/libxcb.so.1 $dir/usr/lib/swoomo/old/
  { echo; echo "libxcb 1.13.1, from Debian 10:"; cat $out/xcb/usr/share/doc/libxcb1/copyright; } >>$dir/usr/share/doc/swoomo/copyright
  cp $dir/usr/share/applications/swoomo.desktop $dir/usr/share/icons/hicolor/scalable/apps/swoomo.svg $dir/
  ln -s swoomo.svg $dir/.DirIcon
  mksquashfs $dir $out/app.squashfs -root-owned -noappend -comp zstd -quiet -no-progress
  cat .deps/src/appimage-runtime $out/app.squashfs >"$out/Swoomo-$version-x86_64.AppImage"
  chmod +x "$out/Swoomo-$version-x86_64.AppImage"
  rm -r $out/app.squashfs $out/xcb $dir
}
deb() {
  local dir=$out/deb
  cp -a $tree $dir; mkdir $dir/DEBIAN
  install -m755 packaging/postrm $dir/DEBIAN/postrm
  cat >$dir/DEBIAN/control <<X
Package: swoomo
Version: $version
Architecture: amd64
Section: video
Priority: optional
Maintainer: Swoomo
Installed-Size: $(du -sk $tree | cut -f1)
Depends: libc6 (>= 2.17), libstdc++6, libgcc-s1 | libgcc1, zlib1g, libx11-6, libx11-xcb1, libxcb1 (>= 1.13), libxkbcommon0, libxkbcommon-x11-0, libxcursor1, libxi6, libxrandr2, libgl1 | libgl1-mesa-glx, libegl1 | libegl1-mesa, libfontconfig1
Recommends: libinput10 (>= 1.7), libpipewire-0.3-0t64 | libpipewire-0.3-0, libwayland-client0, libvulkan1, xdg-utils
Description: Screen recorder with smooth zooms
 Records the screen, a window or an area, with sound, and remembers clicks so
 that zooms can follow them.
X
  # Old systems cannot open packages compressed with zstd.
  dpkg-deb -Zxz --root-owner-group --build $dir "$out/swoomo_${version}_amd64.deb" >/dev/null
  rm -r $dir
}
# Our files as they are now, and the exact archives that build-ffmpeg.sh used.
# The Rust packages are named in Cargo.lock, and cargo fetches them.
source_archive() {
  local dir=$out/swoomo-$version
  [ -z "$(git status --porcelain)" ] || echo "NOTE: not everything is committed. Commit first before you publish these." >&2
  mkdir -p $dir/third-party
  git ls-files -z | while IFS= read -r -d '' f; do [ ! -e "$f" ] || printf '%s\0' "$f"; done | tar c --null -T - | tar x -C $dir
  cp .deps/src/{ffmpeg.tar.xz,x264.tar.gz,dav1d.tar.xz,openh264.tar.gz,nvcodec.tar.gz} $dir/third-party/
  tar c --owner=0 --group=0 -C $out swoomo-$version | xz -T0 -6 >$out/swoomo-$version-source.tar.xz
  rm -r $dir
}
appimage & a=$!; deb & d=$!; source_archive & s=$!; wait $a; wait $d; wait $s
ls -lh $out/*.AppImage $out/*.deb $out/*-source.tar.xz | awk '{print $5, $9}'
