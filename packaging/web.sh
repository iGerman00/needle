#!/bin/sh
# Builds the engine for the website's checker into docs/check.wasm. Also run it after
# changing the page's scripts or styles.
# Needs: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")/.."
export RUSTFLAGS="-C target-feature=+simd128 --remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/needle"
cargo build --locked --profile web -p needle-web --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/web/needle_web.wasm docs/check.wasm

# Browsers keep old copies of these files, so the page names each by its contents.
sum() { cat "$@" | cksum | cut -d' ' -f1; }
sed -i.old \
  -e "s/style\.css?v=[0-9]*/style.css?v=$(sum docs/style.css)/" \
  -e "s/needle\.js?v=[0-9]*/needle.js?v=$(sum docs/needle.js)/" \
  -e "s/check\.js?v=[0-9]*/check.js?v=$(sum docs/check.js)/" \
  -e "s/data-engine=\"[0-9]*/data-engine=\"$(sum docs/check.wasm docs/check-worker.js)/" docs/index.html
rm docs/index.html.old
ls -l docs/check.wasm
