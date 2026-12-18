#!/bin/sh
# Build the browser version into web/dist (index.html + pkg/). Needs:
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version 0.2.100
set -e
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown
rm -rf dist && mkdir -p dist
wasm-bindgen --target web --no-typescript --out-dir dist/pkg target/wasm32-unknown-unknown/release/water_demo_web.wasm
cp index.html dist/
echo "built web/dist; serve it with e.g. python3 -m http.server -d dist"
