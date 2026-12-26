#!/usr/bin/env bash
# Builds the component, checks and tests the package and packs joinery.zip (without tests).
# Needs: Rust with wasm32-unknown-unknown, wasm-tools, solidcraft-cli (on PATH or in $SOLIDCRAFT_CLI).
set -euo pipefail
cd "$(dirname "$0")"
CLI="${SOLIDCRAFT_CLI:-solidcraft-cli}"
(cd crate && cargo test --quiet && cargo build --release --target wasm32-unknown-unknown)
wasm-tools component new crate/target/wasm32-unknown-unknown/release/joinery.wasm -o joinery/joinery.wasm
"$CLI" plugin check joinery
"$CLI" plugin test joinery --require-cases
SOLIDCRAFT_CLI="$CLI" node scripts/check-reuse.mjs joinery
rm -f joinery.zip
(cd joinery && zip -rq ../joinery.zip plugin.json joinery.wasm icons)
echo "done: joinery.zip"
