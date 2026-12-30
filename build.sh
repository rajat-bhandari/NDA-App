#!/bin/sh
# Builds the site into docs/. Needs Rust, the wasm32-unknown-unknown target and wasm-bindgen-cli 0.2.131.
set -e
cd "$(dirname "$0")"
cargo build --release --lib --target wasm32-unknown-unknown --locked
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir docs --out-name nda_app \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/nda_app.wasm"
cp web/* docs/
touch docs/.nojekyll
