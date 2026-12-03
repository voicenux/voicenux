#!/usr/bin/env bash
#
# Builds the AppImage into dist/: voicenux-x86_64.AppImage, and the .zsync file that AppImage
# updaters read. It has no version in its name, so the README can link the one of the latest
# release.
#
# It holds what `make install` produced and nothing more. Voicenux links only glibc and
# PipeWire, and loads the libraries of the desktop (Wayland, X11, Vulkan, fontconfig) when it
# starts. Every desktop has those, and PipeWire has to come from the computer anyway, to fit the
# PipeWire that runs there. So the AppImage bundles no libraries. Instead it is built on an old
# system, Debian 12: it runs where glibc is as old or newer. Older ones have too old a PipeWire
# for the Rust bindings.
#
# appimagetool and the runtime it puts in front are pinned by release and hash.
#
# Needs: make, cargo, clang, the -dev packages of release.yml, curl, file, zsync.

set -euo pipefail

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
app=io.github.voicenux.Voicenux
arch="$(uname -m)"
tool_version=1.9.1
tool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
runtime_version=20251108
runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

[[ "$arch" == x86_64 ]] || { echo "$0: the hashes are for x86_64, not $arch" >&2; exit 1; }
for tool in cargo curl file zsyncmake; do
	command -v "$tool" > /dev/null || { echo "$0: $tool is not installed" >&2; exit 1; }
done

work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT

curl -fsSL -o "$work/appimagetool" \
	"https://github.com/AppImage/appimagetool/releases/download/$tool_version/appimagetool-$arch.AppImage"
curl -fsSL -o "$work/runtime" \
	"https://github.com/AppImage/type2-runtime/releases/download/$runtime_version/runtime-$arch"
sha256sum -c --quiet <<EOF
$tool_sha256  $work/appimagetool
$runtime_sha256  $work/runtime
EOF
chmod +x "$work/appimagetool"

dir="$work/Voicenux.AppDir"
make -C "$here" build
make -C "$here" install DESTDIR="$dir" PREFIX=/usr
# What an AppImage wants at its top: the program, its desktop file and its icon.
ln -s usr/bin/voicenux "$dir/AppRun"
cp "$dir/usr/share/applications/$app.desktop" "$dir/"
cp "$dir/usr/share/icons/hicolor/scalable/apps/$app.svg" "$dir/"
ln -s "$app.svg" "$dir/.DirIcon"

mkdir -p "$here/dist"
out="$here/dist/voicenux-$arch.AppImage"
# Inside a container there is no FUSE, so appimagetool unpacks itself to run.
(
	cd "$here/dist"
	ARCH="$arch" VERSION="$(make -s -C "$here" version)" "$work/appimagetool" --appimage-extract-and-run \
		--runtime-file "$work/runtime" \
		--updateinformation "gh-releases-zsync|voicenux|voicenux|latest|voicenux-$arch.AppImage.zsync" \
		"$dir" "$out"
)

echo "$out"
