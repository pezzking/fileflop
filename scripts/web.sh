#!/usr/bin/env bash
# Builds the web page into target/web, where `cargo run -p fileflop-server` finds it.
# Needs once: rustup target add wasm32-unknown-unknown, and wasm-bindgen-cli of the version in Cargo.lock.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
want="$(awk '/^name = "wasm-bindgen"$/ {getline; gsub(/"/, "", $3); print $3; exit}' Cargo.lock)"
have="$(wasm-bindgen --version 2>/dev/null | awk '{print $2}')"
if [ "$have" != "$want" ]; then
  echo "wasm-bindgen $want is needed (found: ${have:-none}): cargo install --locked wasm-bindgen-cli@$want" >&2
  exit 1
fi
profile="${1:-page}"
cargo build --profile "$profile" -p fileflop-web --target wasm32-unknown-unknown
dir="$profile"; [ "$profile" = dev ] && dir=debug
rm -rf target/web
wasm-bindgen --target web --no-typescript --remove-name-section --out-dir target/web "target/wasm32-unknown-unknown/$dir/fileflop_web.wasm"
cp crates/web/static/* target/web/
# The packed copies the server sends to browsers that take them (as in the image; without brotli it goes unpacked).
if command -v brotli >/dev/null; then
  for f in target/web/*.wasm target/web/*.js; do brotli -q 11 -w 24 -f -o "$f.br" "$f" && touch "$f.br"; done
fi
echo "The page is in target/web."
