#!/usr/bin/env bash
# Makes a release of Fileflop: builds the Docker image for linux/amd64 and linux/arm64, tries it, pushes it to the
# GitHub container registry and makes a release on GitHub.
#
#   scripts/release.sh --build-only  build and try only; nothing leaves this computer
#   scripts/release.sh --ci          what GitHub Actions runs when the tag v<version> is pushed
#                                    (.github/workflows/release.yml): build, try, push and release, no question
#   scripts/release.sh               the same by hand on a computer: asks before it pushes, and makes the tag
#
# A release is made by pushing the tag: `git tag -a v<version> -m "Fileflop <version>" && git push origin v<version>`
# on a commit of main. The version is the one in Cargo.toml. Source and image are in the same place on GitHub
# ($GH_REPO, the remote "origin"); the image is $IMAGE:<version> and $IMAGE:latest; the release carries the notes
# of docs/releases/<version>.md.
#
# Needed by hand: Docker (buildx comes with it), gh, cargo install cargo-about --features cli
#              gh auth refresh -s write:packages      (so gh's login may push images)
# After the first push: on github.com, the package's settings > Change visibility > Public, and connect it to
#              the repository (GitHub makes a new package private).
set -euo pipefail

GH_REPO="${FILEFLOP_GH_REPO:-pezzking/fileflop}"       # the source and the release
IMAGE="${FILEFLOP_IMAGE:-ghcr.io/pezzking/fileflop}"   # docker pull ghcr.io/pezzking/fileflop
PLATFORMS="linux/amd64,linux/arm64"
BUILDER=fileflop                                       # a buildx builder of its own, so it can build both

BUILD_ONLY=0
CI_RUN=0
for a in "$@"; do
    case "$a" in
        --build-only) BUILD_ONLY=1 ;;
        --ci) CI_RUN=1 ;;
        *) echo "unknown option: $a" >&2; exit 1 ;;
    esac
done

cd "$(dirname "$0")/.."
ROOT="$PWD"
export PATH="$HOME/.cargo/bin:$PATH"
say() { printf '\n== %s\n' "$*"; }
stop() { printf '\nStopped: %s\n' "$*" >&2; exit 1; }

V="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[ -n "$V" ] || stop "no version found in Cargo.toml"
TAG="v$V"
DIST="$ROOT/target/dist"

for tool in cargo cargo-about docker gh shasum curl strings; do
    command -v "$tool" >/dev/null || stop "$tool isn't installed (see the top of this script)"
done
docker info >/dev/null 2>&1 || stop "Docker isn't running"
[ -d crates/server ] && [ -d crates/web ] || stop "the web version (plan 001: crates/server, crates/web) isn't built yet"

say "Fileflop $V: checks"
if [ "$CI_RUN" = 1 ]; then
    # Started by the tag: it must be this version's, and its commit must be on main.
    [ "${GITHUB_REF_NAME:-}" = "$TAG" ] || stop "the tag pushed (${GITHUB_REF_NAME:-none}) isn't $TAG, the version in Cargo.toml"
    git fetch -q origin main
    git merge-base --is-ancestor HEAD origin/main || stop "the tag $TAG isn't on main"
    [ -s "docs/releases/$V.md" ] || stop "docs/releases/$V.md (the release notes) is missing"
else
    [ "$(git rev-parse --abbrev-ref HEAD)" = "main" ] || stop "not on main"
fi
if [ -n "$(git status --porcelain)" ]; then
    [ "$BUILD_ONLY" = 1 ] || stop "there are changes that aren't committed"
    echo "Note: there are changes that aren't committed (fine for --build-only)."
fi
if [ "$CI_RUN" = 1 ]; then
    gh release view "$TAG" --repo "$GH_REPO" >/dev/null 2>&1 && stop "$GH_REPO has a release $TAG already"
elif [ "$BUILD_ONLY" = 0 ]; then
    git fetch -q origin
    [ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || stop "main here and on the server differ; push or pull first"
    git rev-parse -q --verify "refs/tags/$TAG" >/dev/null && stop "the tag $TAG exists already; raise the version in Cargo.toml"
    gh release view "$TAG" --repo "$GH_REPO" >/dev/null 2>&1 && stop "$GH_REPO has a release $TAG already"
fi
cargo test --workspace --quiet 2>&1 | grep -E "^test result|FAILED|panicked" || true
cargo test --workspace --quiet >/dev/null 2>&1 || stop "the tests fail"

say "Notices of the libraries"
rm -rf "$DIST"; mkdir -p "$DIST"
# (`--no-default-features`: as the image is built, without the window code that only takes pictures.)
# Inside the image with the other notices: written into the sources' THIRD-PARTY-LIBRARIES.txt only for the build.
# (In a folder of its own: the image takes everything in the folder it is given, and $DIST also holds the
# built programs and the image's archive, which must not end up inside the image.)
mkdir -p "$DIST/notices"
cargo about generate --no-default-features -c scripts/about.toml scripts/about.hbs -o "$DIST/notices/THIRD-PARTY-LIBRARIES.txt"

docker buildx inspect "$BUILDER" >/dev/null 2>&1 || docker buildx create --name "$BUILDER" --driver docker-container >/dev/null
build() { # build <more buildx options...>
    docker buildx build --builder "$BUILDER" --build-arg VERSION="$V" \
        --build-context notices="$DIST/notices" "$@" .
}

say "Build: the programs alone, to look inside"
for arch in amd64 arm64; do
    build --platform "linux/$arch" --target bin --output "type=local,dest=$DIST/bin-$arch"
done

say "Checks on what was built"
# Nothing of this computer, and nothing from the list of names that must never be published
# (plans/never-publish.txt: one word or name per line; the file itself is never committed).
for p in "$DIST"/bin-*/fileflop "$DIST"/bin-amd64/web/*.wasm; do
    if strings -a "$p" | grep -F -m3 -e "$HOME" -e "/Users/${USER:-nobody}/"; then stop "$p holds a path of this computer"; fi
    if [ -s plans/never-publish.txt ] && strings -a "$p" | grep -i -F -m3 -f plans/never-publish.txt; then
        stop "$p holds a name from plans/never-publish.txt"
    fi
done
[ -s plans/never-publish.txt ] || echo "Note: no plans/never-publish.txt, so only this computer's paths were looked for."

say "Build: the image, both platforms"
build --platform "$PLATFORMS" --output "type=oci,dest=$DIST/fileflop-$V.oci.tar" -t "$IMAGE:$V"

say "Try it: start the image here, ask it whether it's well, stop it"
build --load -t "fileflop:try" >/dev/null
[ "$(docker run --rm fileflop:try --version)" = "fileflop $V" ] || stop "the image doesn't say version $V"
CID="$(docker run -d --rm -p 127.0.0.1::8080 fileflop:try)"
trap 'docker rm -f "$CID" >/dev/null 2>&1 || true' EXIT
# (Right after the start the port may not be given yet: ask a few times.)
PORT=""
for _ in $(seq 1 10); do
    PORT="$(docker port "$CID" 8080/tcp 2>/dev/null | head -1 | sed 's/.*://')"
    [ -n "$PORT" ] && break
    sleep 1
done
[ -n "$PORT" ] || stop "the image's port wasn't given within 10 s"
ok=0
for _ in $(seq 1 30); do
    if curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1; then ok=1; break; fi
    sleep 1
done
[ "$ok" = 1 ] || { docker logs "$CID" | tail -20; stop "the image didn't answer on /healthz within 30 s"; }
curl -fsS "http://127.0.0.1:$PORT/" | grep -q "<title>Fileflop" || stop "the image doesn't serve the page"
docker rm -f "$CID" >/dev/null; trap - EXIT
# The editors of editors.lock (plan 026): each with its index.html, read-only for Fileflop's user, its notices
# beside Fileflop's. (No signed-in step here, so the server's own list of found editors isn't asked.)
EDITORS="$(awk '!/^#/ && NF { print $1 }' editors.lock)"
[ -n "$EDITORS" ] || stop "editors.lock names no editor"
# shellcheck disable=SC2086
missing="$(docker run --rm --entrypoint sh fileflop:try -c 'for f in "$@"; do d="$FILEFLOP_EDITORS/$f"
    { [ -f "$d/index.html" ] && [ ! -w "$d" ] && [ ! -w "$d/index.html" ] && [ -d "/usr/share/doc/fileflop/editors/$f" ]; } || echo "$f"
    done' sh $EDITORS)"
[ -z "$missing" ] || stop "in the image, these editors are missing, writable or without their notices: $missing"
# Nothing of the build's own output inside the image (it once carried the built programs and its own archive).
extra="$(docker run --rm --entrypoint sh fileflop:try -c 'ls /usr/share/doc/fileflop | grep -E "^bin-|\.tar$|^SHA256SUMS$|^notices$" || true')"
[ -z "$extra" ] || stop "the image carries build output in /usr/share/doc/fileflop: $extra"
echo "Editors in the image: $(echo $EDITORS)"

say "Made, in target/dist"
(cd "$DIST" && shasum -a 256 "fileflop-$V.oci.tar" > SHA256SUMS && ls -lh fileflop-* | awk '{print "  " $5 "\t" $9}' && cat SHA256SUMS)

if [ "$BUILD_ONLY" = 1 ]; then
    echo
    echo "Build only: nothing was pushed or published. Try it: docker run --rm -p 8080:8080 fileflop:try"
    exit 0
fi

echo
echo "Next: the image $IMAGE:$V (and :latest) is pushed for $PLATFORMS,"
echo "then: the tag $TAG and a release $TAG on github.com/$GH_REPO."
if [ "$CI_RUN" = 0 ]; then
    printf 'Type the version (%s) to go on, anything else to stop: ' "$V"
    read -r answer
    [ "$answer" = "$V" ] || stop "nothing was pushed"
fi

say "Push the image"
# By hand: with gh's own login, which needs write:packages (see the top of this script). In Actions the
# workflow has signed in to the registry already.
if [ "$CI_RUN" = 0 ]; then
    gh auth token | docker login ghcr.io -u "$(gh api user -q .login)" --password-stdin >/dev/null
fi
build --platform "$PLATFORMS" --push -t "$IMAGE:$V" -t "$IMAGE:latest"
DIGEST="$(docker buildx imagetools inspect "$IMAGE:$V" | awk '/^Digest:/ { print $2; exit }')"
[ -n "$DIGEST" ] || stop "the pushed image's digest wasn't found"

say "Tag and release"
if [ "$CI_RUN" = 0 ]; then
    git tag -a "$TAG" -m "Fileflop $V"
    git push -q origin "$TAG"
fi
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
NOTES="$WORK/notes.md"
if [ -f "docs/releases/$V.md" ]; then cp "docs/releases/$V.md" "$NOTES"; else : > "$NOTES"; fi
cat >> "$NOTES" <<NOTES_END

**Run it:**

\`\`\`sh
docker run -d --name fileflop -p 8080:8080 -v fileflop-data:/data $IMAGE:$V
\`\`\`

Then open http://localhost:8080. For linux/amd64 and linux/arm64. Image digest: \`$DIGEST\`. See the [README](https://github.com/$GH_REPO#run-it).
NOTES_END
gh release create "$TAG" --repo "$GH_REPO" --verify-tag --title "Fileflop $V" --notes-file "$NOTES"

say "Done: https://github.com/$GH_REPO/releases/tag/$TAG"
echo "Try it: docker pull $IMAGE:$V"
