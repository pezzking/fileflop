# Fileflop as one image: the server and the web page it serves, with the helper programs for thumbnails.
#
#   docker buildx build --platform linux/amd64,linux/arm64 -t fileflop .
#   docker run -p 8080:8080 -v fileflop-data:/data fileflop
#
# Layout it builds (plan 001, the web version): `crates/server` (the program `fileflop`), `crates/web` (the page,
# WebAssembly). The builder runs on the build computer's own platform and builds the server for each target
# platform with cargo-zigbuild, so a multi-platform build needs no emulation for Rust.

ARG RUST_VERSION=1.95.0
ARG DEBIAN=trixie

# ---- Build: the server for the target platform, the web page once --------------------------------------------
FROM --platform=$BUILDPLATFORM rust:${RUST_VERSION}-${DEBIAN} AS build
ARG TARGETARCH
# Zig links the programs for both platforms from one computer; these two versions are known to work together.
ARG ZIG_VERSION=0.17.1
ARG ZIGBUILD_VERSION=0.24.1
WORKDIR /src

RUN apt-get update && apt-get install -y --no-install-recommends brotli && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu wasm32-unknown-unknown \
 && curl -fsSL "https://ziglang.org/download/${ZIG_VERSION}/zig-$(uname -m)-linux-${ZIG_VERSION}.tar.xz" \
    | tar -xJ -C /opt && ln -s /opt/zig-*/zig /usr/local/bin/zig \
 && cargo install --locked cargo-zigbuild@${ZIGBUILD_VERSION}

COPY . .

# wasm-bindgen-cli has to be the same version as the wasm-bindgen library in Cargo.lock.
RUN WB="$(awk '/^name = "wasm-bindgen"$/ {getline; gsub(/"/, "", $3); print $3; exit}' Cargo.lock)" \
 && [ -n "$WB" ] && cargo install --locked "wasm-bindgen-cli@$WB"

# Paths of the build computer must not end up inside the programs.
ENV RUSTFLAGS="--remap-path-prefix=/src=fileflop --remap-path-prefix=/usr/local/cargo=cargo"

RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target,id=target-${TARGETARCH} \
    case "$TARGETARCH" in amd64) T=x86_64-unknown-linux-gnu ;; arm64) T=aarch64-unknown-linux-gnu ;; \
                          *) echo "unsupported: $TARGETARCH" >&2; exit 1 ;; esac \
 && cargo zigbuild --release --locked -p fileflop-server --no-default-features --target "$T.2.36" \
 && mkdir -p /out && cp "target/$T/release/fileflop" /out/fileflop \
 && cargo build --profile page --locked -p fileflop-web --target wasm32-unknown-unknown \
 && wasm-bindgen --target web --no-typescript --remove-name-section --out-dir /out/web target/wasm32-unknown-unknown/page/fileflop_web.wasm \
 && cp crates/web/static/* /out/web/ \
 && for f in /out/web/*.wasm /out/web/*.js; do brotli -q 11 -w 24 -f -o "$f.br" "$f" && touch "$f.br"; done

# ---- The editors: the four web editors "Edit in …" opens, as their releases publish them (plan 026) ----------
# Pinned by SHA-256 in editors.lock; scripts/editors.sh stops on a mismatch, unpacks, keeps the licence files
# apart and packs the big files with brotli. Runs once, on the build computer's platform: the same for both.
FROM --platform=$BUILDPLATFORM debian:${DEBIAN}-slim AS editors
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl unzip brotli \
 && rm -rf /var/lib/apt/lists/*
COPY editors.lock /src/editors.lock
COPY scripts/editors.sh /src/editors.sh
RUN sh /src/editors.sh /src/editors.lock /zips /out/editors /out/notices && rm -rf /zips

# ---- The crafts' command-line programs: agents work inside documents with them (plan 061) ----------------------
# Pinned by SHA-256 in crafts.lock, for each platform its own; scripts/crafts.sh stops on a mismatch. Runs on the
# build computer's platform: the programs are only unpacked here, never started. (What it leaves in /packages
# stays behind in this stage.)
FROM --platform=$BUILDPLATFORM debian:${DEBIAN}-slim AS crafts
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl
COPY crafts.lock /src/crafts.lock
COPY scripts/crafts.sh /src/crafts.sh
RUN sh /src/crafts.sh /src/crafts.lock "$TARGETARCH" /packages /out/crafts /out/notices

# The built program alone, so scripts/release.sh can look inside it (`--target bin --output type=local,...`).
FROM scratch AS bin
COPY --from=build /out/ /

# The libraries' notices (THIRD-PARTY-LIBRARIES.txt, made by `cargo about`). Empty here; scripts/release.sh gives
# the real one with `--build-context notices=target/dist/notices`, so a plain `docker build .` still works.
FROM scratch AS notices

# ---- Run ------------------------------------------------------------------------------------------------------
FROM debian:${DEBIAN}-slim
ARG VERSION=dev
# LibreOffice is the biggest part (pictures of office documents); WITH_OFFICE=0 leaves it out.
ARG WITH_OFFICE=1

LABEL org.opencontainers.image.title="Fileflop" \
      org.opencontainers.image.description="Fileflop - your files, tidy and close at hand" \
      org.opencontainers.image.source="https://github.com/pezzking/fileflop" \
      org.opencontainers.image.licenses="Apache-2.0" \
      org.opencontainers.image.version="${VERSION}"

# The helpers Fileflop looks for, by their program names: thumbnails of videos, PDFs, pictures, office documents.
# ImageMagick gets Fileflop's own policy (docker/imagemagick-policy.xml): no format that reads other files or the
# network. The build stops when there is no ImageMagick policy to replace.
COPY docker/imagemagick-policy.xml /tmp/imagemagick-policy.xml
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tini ffmpeg ghostscript imagemagick libvips-tools \
 && if [ "$WITH_OFFICE" = 1 ]; then apt-get install -y --no-install-recommends libreoffice-core-nogui libreoffice-writer-nogui \
        libreoffice-calc-nogui libreoffice-impress-nogui; fi \
 && rm -rf /var/lib/apt/lists/* \
 && set -- /etc/ImageMagick-*/policy.xml && [ -f "$1" ] \
 && for p in "$@"; do cp /tmp/imagemagick-policy.xml "$p"; done && rm /tmp/imagemagick-policy.xml \
 && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin fileflop \
 && mkdir -p /data && chown fileflop:fileflop /data

# The editors: owned by root, read-only for Fileflop. Their licences and notices beside Fileflop's own.
COPY --from=editors /out/editors /usr/share/fileflop/editors
COPY --from=editors /out/notices /usr/share/doc/fileflop/editors
# The crafts' programs for agents: the same, each with the notices of its own package.
COPY --from=crafts /out/crafts /usr/share/fileflop/crafts
COPY --from=crafts /out/notices /usr/share/doc/fileflop/crafts
COPY --from=build /out/fileflop /usr/local/bin/fileflop
COPY --from=build /out/web /usr/share/fileflop/web
COPY LICENSE THIRD-PARTY.md /usr/share/doc/fileflop/
COPY assets/fonts/OFL-*.txt /usr/share/doc/fileflop/licenses/
COPY --from=notices / /usr/share/doc/fileflop/

ENV FILEFLOP_DATA=/data \
    FILEFLOP_ADDR=0.0.0.0:8080 \
    FILEFLOP_WEB=/usr/share/fileflop/web \
    FILEFLOP_EDITORS=/usr/share/fileflop/editors \
    FILEFLOP_CRAFTS=/usr/share/fileflop/crafts
USER 10001:10001
VOLUME ["/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s CMD ["fileflop", "--health"]
ENTRYPOINT ["tini", "--", "fileflop"]
