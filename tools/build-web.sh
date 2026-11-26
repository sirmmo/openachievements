#!/bin/sh
# Builds the browser files into dist/: openachievements.js and openachievements.wasm. A game
# vendors these two files next to its achievements.json.
set -e
cd "$(dirname "$0")/.."
cargo build --release --target wasm32-unknown-unknown -p openachievements-web
mkdir -p dist
cp target/wasm32-unknown-unknown/release/openachievements_web.wasm dist/openachievements.wasm
cp web/openachievements.js dist/openachievements.js
ls -l dist
