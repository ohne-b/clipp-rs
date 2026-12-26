#!/usr/bin/env bash
set -euo pipefail

[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]]
cd "$(dirname "$0")/.."
output=${1:-dist/linux}
mkdir -p "$output"
version=$(node scripts/release.mjs version)
name="clipp-rs-$version-linux-x64"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/AppDir"
bin="$app/usr/lib/clipp-rs"
share="$app/usr/share"
docs="$share/doc/clipp-rs"
SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
export SOURCE_DATE_EPOCH
umask 022

cargo build --release --workspace --locked
for program in clipp-engine clipp-dashboard; do
    install -Dm755 "${CARGO_TARGET_DIR:-target}/release/$program" "$bin/$program"
done
test "$("$bin/clipp-engine" --update-public-key)" = "$(node scripts/release.mjs public-key)"
install -Dm644 packaging/linux/clipp-rs.desktop "$share/applications/clipp-rs.desktop"
install -Dm644 assets/clipp.svg "$share/icons/hicolor/scalable/apps/clipp-rs.svg"
install -Dm644 LICENSE.md "$docs/copyright"
install -m644 NOTICE.md assets/fonts/OFL.txt assets/logo-notice.txt "$docs/"
mkdir -p "$app/usr/bin" "$app/DEBIAN"
ln -s ../lib/clipp-rs/clipp-dashboard "$app/usr/bin/clipp-rs"
cat > "$app/DEBIAN/control" <<CONTROL
Package: clipp-rs
Version: ${version/-/\~}
Architecture: amd64
Section: video
Priority: optional
Maintainer: ohne-b <192783337+ohne-b@users.noreply.github.com>
Homepage: https://github.com/ohne-b/clipp-rs
Depends: libc6 (>= 2.39), libgcc-s1, libfontconfig1, libxkbcommon-x11-0, libglib2.0-0t64, libgstreamer1.0-0, libgstreamer-plugins-base1.0-0, gstreamer1.0-libav, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-pipewire, gstreamer1.0-pulseaudio, ffmpeg, pulseaudio-utils, xdg-utils
Recommends: xdg-desktop-portal, libnotify-bin, wl-clipboard, libcanberra-gtk3-bin
Description: Desktop replay and session recorder
 Save recent gameplay, record sessions, take screenshots and edit clips.
CONTROL
dpkg-deb --root-owner-group -Zxz -z6 --build "$app" "$output/$name.deb"
rm -r "$app/DEBIAN"

# Pin the runtime and license independently. The AppImage uses the host's
# media stack so distro codecs, driver updates and portal plugins stay aligned.
fetch() {
    curl -fsSL --retry 3 "$1" -o "$2"
    echo "$3  $2" | sha256sum --check
}
fetch https://raw.githubusercontent.com/AppImage/type2-runtime/20251108/LICENSE \
    "$docs/AppImage-runtime.txt" aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    "$work/runtime" 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
install -m755 packaging/linux/AppRun "$app/"
cp "$share/applications/clipp-rs.desktop" "$app/"
cp "$share/icons/hicolor/scalable/apps/clipp-rs.svg" "$app/"
ln -s clipp-rs.svg "$app/.DirIcon"
mksquashfs "$app" "$work/filesystem" -noappend -all-root -comp zstd -no-progress
cat "$work/runtime" "$work/filesystem" > "$output/$name.AppImage"
chmod 755 "$output/$name.AppImage"
test "$("$output/$name.AppImage" --appimage-extract-and-run --engine --update-public-key)" = "$(node scripts/release.mjs public-key)"
