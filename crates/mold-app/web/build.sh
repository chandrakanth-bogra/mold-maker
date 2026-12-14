#!/usr/bin/env bash
# Build the browser version into crates/mold-app/web/dist.
# Needs: rustup target add wasm32-unknown-unknown; cargo install wasm-bindgen-cli --version <matching Cargo.lock>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
out="$here/dist"
cd "$root"
cargo build --profile web -p mold-app --lib --target wasm32-unknown-unknown
rm -rf "$out" && mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" "$target/wasm32-unknown-unknown/web/mold_app.wasm"
if command -v wasm-opt >/dev/null; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int "$out/mold_app_bg.wasm" -o "$out/mold_app_bg.wasm"
fi
cp "$here/index.html" "$here/worker.js" "$here/vendor/manifold.js" "$here/vendor/manifold.wasm" "$out/"
ls -la "$out"
echo "Serve it with any static server, e.g.: python3 -m http.server -d $out 8080"
