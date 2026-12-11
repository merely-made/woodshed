#!/usr/bin/env bash
# Build Woodshed's browser target: woodshed-web for wasm32, through
# wasm-bindgen, then wasm-opt when it is installed.
#
#   scripts/build-web.sh [out-dir]     (default: target/web/pkg)
#
# Honors CARGO_TARGET_DIR. The profile is `web-release` in Cargo.toml.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-"$root/target/web/pkg"}
target_dir=${CARGO_TARGET_DIR:-"$root/target"}

cargo build --manifest-path "$root/Cargo.toml" -p woodshed-web \
  --target wasm32-unknown-unknown --profile web-release

rm -rf "$out"/* 2>/dev/null || true
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" \
  "$target_dir/wasm32-unknown-unknown/web-release/woodshed_web.wasm"

if command -v wasm-opt >/dev/null; then
  wasm-opt -Os --enable-bulk-memory --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals --enable-reference-types \
    "$out/woodshed_web_bg.wasm" -o "$out/woodshed_web_bg.wasm"
fi

ls -l "$out"
