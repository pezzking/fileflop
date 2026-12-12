#!/bin/sh
# The editors the image carries (plan 026): downloads each zip named in editors.lock, checks it against its pinned
# SHA-256, unpacks it, keeps the licence files apart, and packs the big files with brotli. The Dockerfile's
# `editors` stage runs it; it runs the same on a Mac, to try the result without Docker.
#
#   scripts/editors.sh <editors.lock> <zips> <editors> <notices>
#
#   <zips>     where the zips are downloaded to; a zip already there is used when its SHA-256 is right
#   <editors>  made new: <editors>/<folder>/ with index.html, the program and what it loads
#   <notices>  made new: <notices>/<folder>/ with the editor's licence files, notices and README
#
# The zips are data from outside: nothing in them is run; a name outside its one top folder, a `..`, a link or
# anything but plain files and folders stops it. Needs curl, unzip, brotli and sha256sum (or shasum).
set -eu

[ "$#" = 4 ] || { echo "usage: $0 <editors.lock> <zips> <editors> <notices>" >&2; exit 2; }
LOCK="$1" ZIPS="$2" OUT="$3" DOCS="$4"
stop() { echo "editors.sh: $*" >&2; exit 1; }

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# A name with a content hash in it, as the server's `hashed` sees it (editors.rs): the part after the last `-`,
# up to the first `_` or `.`, is at least 16 hex digits.
hashed() {
    tail="${1##*-}"
    [ "$tail" != "$1" ] || return 1
    hash="${tail%%[_.]*}"
    [ "${#hash}" -ge 16 ] && case "$hash" in *[!0-9a-fA-F]*) return 1 ;; *) return 0 ;; esac
}

# The kinds the server packs too (editors.rs, `worth_packing`), when at least 64 KiB.
packs() {
    case "$1" in *.wasm|*.js|*.mjs|*.css|*.json|*.svg|*.txt|*.map|*.onnx|*.bin|*.traineddata) return 0 ;; *) return 1 ;; esac
}

[ -f "$LOCK" ] || stop "$LOCK isn't there"
for tool in curl unzip brotli; do command -v "$tool" >/dev/null 2>&1 || stop "$tool isn't installed"; done
rm -rf "$OUT" "$DOCS"
mkdir -p "$ZIPS" "$OUT" "$DOCS"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

count=0
while read -r folder version sum url rest; do
    case "$folder" in ''|'#'*) continue ;; esac
    [ -z "$rest" ] || stop "$LOCK: more than four fields on the line of $folder"
    case "$folder" in *[!a-z0-9]*) stop "$LOCK: \"$folder\" isn't a plain folder name" ;; esac
    case "$sum" in *[!0-9a-f]*) stop "$LOCK: the SHA-256 of $folder isn't 64 hex digits" ;; esac
    [ "${#sum}" = 64 ] || stop "$LOCK: the SHA-256 of $folder isn't 64 hex digits"
    case "$url" in https://*) ;; *) stop "$LOCK: the address of $folder isn't https" ;; esac
    zip="$ZIPS/$folder-web-$version.zip"
    top="$folder-web-$version"

    # The zip: the one there when it is right, otherwise downloaded (to another name first).
    if [ ! -f "$zip" ] || [ "$(sha256 "$zip")" != "$sum" ]; then
        echo "editors.sh: downloading $folder $version"
        rm -f "$zip.part"
        curl -fsSL --proto '=https' --retry 3 -o "$zip.part" "$url"
        mv "$zip.part" "$zip"
    fi
    got="$(sha256 "$zip")"
    [ "$got" = "$sum" ] || stop "$folder $version: the zip's SHA-256 is $got, editors.lock says $sum"

    # What is in it, before anything is written: every name inside the one top folder, plain.
    unzip -Z1 "$zip" </dev/null > "$WORK/names"
    while IFS= read -r name; do
        case "$name" in
            "$top/"*) ;;
            *) stop "$folder: \"$name\" is outside the zip's folder $top/" ;;
        esac
        case "/$name/" in */../*|*/./*|*'\'*) stop "$folder: the name \"$name\" isn't plain" ;; esac
    done < "$WORK/names"
    # (No links: their lines in the long listing start with `l`.)
    if unzip -Z "$zip" </dev/null | grep -q '^l'; then stop "$folder: the zip holds a link"; fi

    rm -rf "$WORK/unpack"
    mkdir -p "$WORK/unpack"
    unzip -q -o "$zip" -d "$WORK/unpack" </dev/null
    src="$WORK/unpack/$top"
    [ -f "$src/index.html" ] || stop "$folder: the zip has no $top/index.html"
    odd="$(find "$WORK/unpack" ! -type f ! -type d | head -1)"
    [ -z "$odd" ] || stop "$folder: the zip holds something that is neither a file nor a folder: ${odd#"$WORK/unpack/"}"

    # Not needed here: the sample settings of other web servers.
    rm -f "$src/_headers" "$src/.htaccess" "$src/HOSTING.md"
    # The licences, notices and the README go to the notices folder, with their place inside the editor.
    mkdir -p "$DOCS/$folder"
    (cd "$src" && find . -type f \( -name 'LICENSE*' -o -name 'LICENCE*' -o -name '*.LICENSE*' -o -name '*.LICENCE*' \
        -o -name 'NOTICE*' -o -name 'ATTRIBUTION*' -o -name 'OFL-*' -o -name 'README*' -o -path './licenses/*' \)) > "$WORK/notices"
    while IFS= read -r f; do
        f="${f#./}"
        mkdir -p "$DOCS/$folder/$(dirname "$f")"
        mv "$src/$f" "$DOCS/$folder/$f"
    done < "$WORK/notices"
    find "$src" -depth -type d -empty -exec rmdir {} \;
    # Nothing hidden is ever served; nothing hidden is kept.
    find "$src" -name '.*' -exec rm -rf {} +

    # The big files packed now, once: `<file>.br` beside each; a hashed program's own file goes (the server
    # unpacks it while sending to a browser that doesn't take brotli).
    find "$src" -type f -size +65535c > "$WORK/big"
    while IFS= read -r f; do
        name="$(basename "$f")"
        packs "$name" || continue
        brotli -q 11 -w 24 -f -o "$f.br" "$f" </dev/null
        if hashed "$name"; then
            case "$name" in *.wasm|*.js) rm -f "$f" ;; esac
        fi
    done < "$WORK/big"

    mv "$src" "$OUT/$folder"
    count=$((count + 1))
    echo "editors.sh: $folder $version ready ($(du -sk "$OUT/$folder" | cut -f1) KB)"
done < "$LOCK"

[ "$count" -gt 0 ] || stop "$LOCK names no editor"
# Readable by everyone, changeable by nobody but root (the image runs as uid 10001).
chmod -R u=rwX,go=rX "$OUT" "$DOCS"
echo "editors.sh: $count editors in $OUT, their notices in $DOCS"
