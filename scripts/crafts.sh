#!/bin/sh
# The crafts' command-line programs the image carries (plan 061): downloads each package crafts.lock names for one
# platform, checks it against its pinned SHA-256, and takes out the program and its licence files, nothing else. The
# Dockerfile's `crafts` stage runs it; it runs the same on a Mac, to try the result without Docker.
#
#   scripts/crafts.sh <crafts.lock> <platform> <packages> <crafts> <notices>
#
#   <platform>  amd64 or arm64, as in crafts.lock
#   <packages>  where the packages are downloaded to; one already there is used when its SHA-256 is right
#   <crafts>    made new: <crafts>/<craft>-cli
#   <notices>   made new: <notices>/<craft>/ with the package's licence files, notices and README
#
# The packages are data from outside: nothing in them is run; a name outside its one top folder, a `..`, or
# anything but plain files and folders stops it. Needs curl, tar and sha256sum (or shasum).
set -eu

[ "$#" = 5 ] || { echo "usage: $0 <crafts.lock> <platform> <packages> <crafts> <notices>" >&2; exit 2; }
LOCK="$1" ARCH="$2" PACKAGES="$3" OUT="$4" DOCS="$5"
stop() { echo "crafts.sh: $*" >&2; exit 1; }

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

[ -f "$LOCK" ] || stop "$LOCK isn't there"
for tool in curl tar; do command -v "$tool" >/dev/null 2>&1 || stop "$tool isn't installed"; done
rm -rf "$OUT" "$DOCS"
mkdir -p "$PACKAGES" "$OUT" "$DOCS"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

count=0
while read -r craft version arch sum url rest; do
    case "$craft" in ''|'#'*) continue ;; esac
    [ -z "$rest" ] || stop "$LOCK: more than five fields on a line of $craft"
    case "$craft" in *[!a-z0-9]*) stop "$LOCK: \"$craft\" isn't a plain name" ;; esac
    case "$sum" in *[!0-9a-f]*) stop "$LOCK: the SHA-256 of $craft ($arch) isn't 64 hex digits" ;; esac
    [ "${#sum}" = 64 ] || stop "$LOCK: the SHA-256 of $craft ($arch) isn't 64 hex digits"
    case "$url" in https://*.tar.gz) ;; *) stop "$LOCK: the address of $craft ($arch) isn't a .tar.gz at an https address" ;; esac
    [ "$arch" = "$ARCH" ] || continue
    file="$(basename "$url")"
    package="$PACKAGES/$file"
    top="${file%.tar.gz}"

    # The package: the one there when it is right, otherwise downloaded (to another name first).
    if [ ! -f "$package" ] || [ "$(sha256 "$package")" != "$sum" ]; then
        echo "crafts.sh: downloading $craft $version for $arch"
        rm -f "$package.part"
        curl -fsSL --proto '=https' --retry 3 -o "$package.part" "$url"
        mv "$package.part" "$package"
    fi
    got="$(sha256 "$package")"
    [ "$got" = "$sum" ] || stop "$craft $version for $arch: the package's SHA-256 is $got, crafts.lock says $sum"

    # What is in it, before anything is written: every name inside the one top folder, plain, and no links.
    tar -tzf "$package" > "$WORK/names"
    while IFS= read -r name; do
        case "$name" in
            "$top/"*) ;;
            *) stop "$craft: \"$name\" is outside the package's folder $top/" ;;
        esac
        case "/$name/" in */../*|*/./*|*'\'*) stop "$craft: the name \"$name\" isn't plain" ;; esac
    done < "$WORK/names"
    if tar -tvzf "$package" | grep -qv '^[-d]'; then stop "$craft: the package holds something that is neither a file nor a folder"; fi

    # PdfCraft has a package of the program alone, with its notices beside it; the others bring the whole desktop
    # program too (left out here), with their notices in share/doc.
    if grep -qx "$top/$craft-cli" "$WORK/names"; then
        program="$top/$craft-cli"
        docs="$top"
        tar --no-same-owner -xzf "$package" -C "$WORK"
    else
        program="$top/bin/$craft-cli"
        docs="$top/share/doc/$craft"
        grep -qx "$program" "$WORK/names" || stop "$craft: the package has no $craft-cli"
        tar --no-same-owner -xzf "$package" -C "$WORK" "$program" "$docs"
    fi
    [ -f "$WORK/$program" ] || stop "$craft: the package has no $craft-cli"
    mv "$WORK/$program" "$OUT/$craft-cli"
    mv "$WORK/$docs" "$DOCS/$craft"
    ls "$DOCS/$craft" | grep -q '^LICENSE' || stop "$craft: the package has no licence file"
    rm -rf "${WORK:?}/$top"
    count=$((count + 1))
    echo "crafts.sh: $craft $version for $arch ready ($(du -sk "$OUT/$craft-cli" | cut -f1) KB)"
done < "$LOCK"

[ "$count" -gt 0 ] || stop "$LOCK names no craft for $ARCH"
# Readable and runnable by everyone, changeable by nobody but root (the image runs as uid 10001).
chmod -R u=rwX,go=rX "$OUT" "$DOCS"
chmod 755 "$OUT"/*-cli
echo "crafts.sh: $count programs in $OUT, their notices in $DOCS"
