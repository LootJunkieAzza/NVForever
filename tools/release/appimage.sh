#!/usr/bin/env bash
# Builds NVForever-x86_64.AppImage from a Linux release tarball (docs/design/linux-appimage.md,
# #6630). The same programs as the tarball, unchanged: the AppImage adds one file to start,
# desktop metadata and nothing else (no library is bundled; the host's glibc, ALSA, udev,
# Wayland's client library and OpenSSL 3 are used, as with the tarball).
#
#   tools/release/appimage.sh <NVForever-<tag>-x86_64-unknown-linux-gnu.tar.gz> <out dir> [<tag>]
#
# Downloads appimagetool and the type-2 runtime at pinned releases and checks them by sha256
# (fails closed: a re-uploaded file stops the build), into $NVF_APPIMAGE_TOOLS (default: a
# folder under the out dir). appimagetool runs as its own AppImage, extracted afresh into the
# scratch folder on every run, so the build needs no FUSE; it brings its own mksquashfs and
# desktop-file-validate. The host needs `file`, `readelf` and, for the AppStream check this
# script runs itself, `appstreamcli`.
set -euo pipefail

APPIMAGETOOL_URL=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
RUNTIME_URL=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
ID=io.github.lootjunkieazza.NVForever
# The libraries the programs may take from the system (readelf NEEDED). Anything else is a
# new host requirement: add it here and to docs/linux-appimage.md, or link it in.
ALLOWED_NEEDED='^(libc|libm|libdl|libpthread|librt|libgcc_s|ld-linux-x86-64|libasound|libudev|libwayland-client|libssl|libcrypto)\.so'
# A release tag (v0.1.0, v0.9.2, v1.0.0-rc.1): it goes into sed, the metainfo and appimagetool's
# VERSION, so nothing else is let through.
TAG_RE='^v?[0-9]+(\.[0-9]+)*(-[A-Za-z0-9.]+)?$'

die() { echo "appimage.sh: $*" >&2; exit 1; }

# The release tag in a tarball's name, empty when it has another name.
tag_of() {
    local name=$1 suffix=-x86_64-unknown-linux-gnu.tar.gz
    if [[ $name == NVForever-v*"$suffix" ]]; then
        name=${name#NVForever-}
        printf '%s\n' "${name%"$suffix"}"
    fi
}

# Whether every entry of a RUNPATH or RPATH stays in the tree: it starts with $ORIGIN and does
# not climb with "..". An empty entry (a colon at either end, two together) is the folder the
# program is started from [observed 2026-12-24: glibc loads a library from there with the
# RUNPATH `$ORIGIN:`].
own_paths() {
    local rest=$1: entry
    while [ -n "$rest" ]; do
        entry=${rest%%:*}
        rest=${rest#*:}
        case /$entry/ in
            */../*) return 1 ;;
            '/$ORIGIN/'* | '/${ORIGIN}/'*) ;;
            *) return 1 ;;
        esac
    done
}

# Sourced by its tests: the functions only.
[ "${BASH_SOURCE[0]}" = "$0" ] || return 0

[ $# -ge 2 ] || die "usage: $0 <linux tarball> <out dir> [<tag>]"
tarball=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
tag=${3:-$(tag_of "$(basename "$tarball")")}
[ -n "$tag" ] || die "no tag: pass it as the third argument"
[[ $tag =~ $TAG_RE ]] || die "the tag \"$tag\" is not a release tag (TAG_RE)"
here=$(cd "$(dirname "$0")" && pwd)
tools=${NVF_APPIMAGE_TOOLS:-$out/appimage-tools}
command -v readelf >/dev/null || die "the host needs readelf (package binutils)"
command -v file >/dev/null || die "the host needs file (appimagetool calls it)"
command -v appstreamcli >/dev/null || die "the host needs appstreamcli (package appstream)"

fetch() { # url sha256 dest
    if [ ! -f "$3" ] || ! echo "$2  $3" | sha256sum -c --status; then
        curl -sSfL --retry 3 -o "$3.part" "$1"
        echo "$2  $3.part" | sha256sum -c --status || die "$1 does not match its pinned sha256 $2"
        mv "$3.part" "$3"
    fi
}
mkdir -p "$tools"
fetch "$APPIMAGETOOL_URL" "$APPIMAGETOOL_SHA256" "$tools/appimagetool-x86_64.AppImage"
fetch "$RUNTIME_URL" "$RUNTIME_SHA256" "$tools/runtime-x86_64"
# A tree an older version of this script unpacked there is never used again.
rm -rf "$tools/appimagetool" "$tools/squashfs-root"

# The AppDir, made fresh in a scratch folder: appimagetool rewrites its desktop file.
work=$(mktemp -d "$out/appdir.XXXXXX")
trap 'rm -rf "$work"' EXIT
# appimagetool unpacked each run from the file just checked by sha256, so a changed pin (or a
# tree changed since) never runs an older tool.
chmod +x "$tools/appimagetool-x86_64.AppImage"
(cd "$work" && "$tools/appimagetool-x86_64.AppImage" --appimage-extract >/dev/null)
mv "$work/squashfs-root" "$work/appimagetool"
tool="$work/appimagetool"
appdir="$work/NVForever.AppDir"
lib="$appdir/usr/lib/nvforever"
mkdir -p "$lib" "$appdir/usr/share/applications" "$appdir/usr/share/metainfo" \
    "$appdir/usr/share/icons/hicolor/256x256/apps" "$appdir/usr/share/icons/hicolor/64x64/apps"
tar -xzf "$tarball" -C "$lib" --strip-components=1
for p in nvforever nvforever-launcher nvf-viewer fnvtool nvforever.sh nvf-viewer.sh; do
    [ -x "$lib/$p" ] || die "$p is not in the tarball, or not executable"
done

install -m 755 "$here/appimage/AppRun" "$appdir/AppRun"
# The root desktop file is the real one (appimagetool writes X-AppImage-Version into it); the
# one under usr/share/applications links to it.
install -m 644 "$here/appimage/$ID.desktop" "$appdir/$ID.desktop"
ln -s "../../../$ID.desktop" "$appdir/usr/share/applications/$ID.desktop"
version=${tag#v}
date=$(git -C "$here" log -1 --format=%cs 2>/dev/null || date -u +%F)
sed -e "s/@VERSION@/$version/" -e "s/@DATE@/$date/" "$here/appimage/$ID.appdata.xml" >"$appdir/usr/share/metainfo/$ID.appdata.xml"
icons="$here/../../crates/nvf-launcher/assets"
install -m 644 "$icons/logo-256.png" "$appdir/usr/share/icons/hicolor/256x256/apps/$ID.png"
install -m 644 "$icons/icon-64.png" "$appdir/usr/share/icons/hicolor/64x64/apps/$ID.png"
install -m 644 "$icons/logo-256.png" "$appdir/$ID.png"

# The runtime's own notices: it is built into the AppImage file (static musl, libfuse3,
# squashfuse, zstd, zlib, mimalloc).
cat >>"$lib/THIRD-PARTY-LICENSES.txt" <<EOF

==============================================================================
The AppImage type-2 runtime (the start of NVForever-x86_64.AppImage)
==============================================================================
Release 20251108 of https://github.com/AppImage/type2-runtime, unchanged, sha256
$RUNTIME_SHA256. Its source: https://github.com/AppImage/type2-runtime/tree/20251108
The runtime is MIT-licensed and statically links musl (MIT), libfuse3 (LGPL-2.1),
squashfuse (BSD-2-Clause), zstd (BSD-3-Clause), zlib (Zlib) and mimalloc (MIT); their
sources are at the projects' own repositories, at the versions the runtime's build names.
EOF

# Every shipped ELF file takes only the allowed libraries from the system (NEEDED) and looks for
# none outside its own folder tree (RUNPATH, RPATH; none is set today).
bad=0
while IFS= read -r -d '' f; do
    readelf -h "$f" >/dev/null 2>&1 || continue
    name=${f#"$lib/"}
    dynamic=$(readelf -d "$f") || die "readelf cannot read $name"
    while IFS= read -r so; do
        if ! [[ $so =~ $ALLOWED_NEEDED ]]; then
            echo "appimage.sh: $name needs $so, not in the allowed list" >&2
            bad=1
        fi
    done < <(sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' <<<"$dynamic")
    while IFS= read -r paths; do
        if ! own_paths "$paths"; then
            echo "appimage.sh: $name has the RUNPATH/RPATH \"$paths\", which leaves \$ORIGIN" >&2
            bad=1
        fi
    done < <(sed -n 's/.*(\(RUNPATH\|RPATH\)).*\[\(.*\)\]/\2/p' <<<"$dynamic")
done < <(find "$lib" -type f -print0)
[ $bad = 0 ] || die "a shipped program needs a library from outside what the AppImage allows (above)"

# The metadata, checked here and not by appimagetool (-n): any warning fails the build, and
# no network is used. The metainfo file must be named after the desktop file.
[ -f "$appdir/usr/share/metainfo/$(basename "$appdir/$ID.desktop" .desktop).appdata.xml" ] || die "the metainfo file is not named after the desktop file"
appstreamcli validate-tree --no-net --explain "$appdir"
"$tool/usr/bin/desktop-file-validate" "$appdir/$ID.desktop"

dest="$out/NVForever-x86_64.AppImage"
rm -f "$dest"
ARCH=x86_64 VERSION="$version" "$tool/AppRun" -n --comp zstd --runtime-file "$tools/runtime-x86_64" "$appdir" "$dest"
chmod +x "$dest"
echo "appimage.sh: $dest ($(du -h "$dest" | cut -f1)), version $version"
