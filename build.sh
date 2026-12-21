#!/usr/bin/env bash
# Builds the plugin to dist/plugin.wasm (wasm32-wasip2 component).
set -euo pipefail
cd "$(dirname "$0")"
if ! rustup target list --installed | grep -qx wasm32-wasip2; then
  rustup target add wasm32-wasip2
fi
cargo build --release --target wasm32-wasip2
mkdir -p dist
cp target/wasm32-wasip2/release/openidea_plugin_terraform.wasm dist/plugin.wasm
echo "built dist/plugin.wasm ($(wc -c <dist/plugin.wasm | tr -d ' ') bytes)"
