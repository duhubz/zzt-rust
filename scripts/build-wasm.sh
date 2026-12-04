#!/usr/bin/env sh
set -eu

# Build the zzt-port HTML5/WebAssembly browser bundle into web/pkg/ (ADR 0071).
# Supports either `wasm-pack` or `cargo build` + `wasm-bindgen`.

ROOT=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$ROOT"

if ! rustup target list --installed 2>/dev/null | grep -qx 'wasm32-unknown-unknown'; then
  echo "Error: Rust target 'wasm32-unknown-unknown' is not installed." >&2
  echo "Install it with: rustup target add wasm32-unknown-unknown" >&2
  exit 1
fi

if command -v wasm-pack >/dev/null 2>&1; then
  echo "==> building with wasm-pack"
  wasm-pack build wasm --target web --out-dir ../web/pkg --release
elif command -v wasm-bindgen >/dev/null 2>&1; then
  echo "==> building wasm32 release binary"
  cargo build --manifest-path wasm/Cargo.toml --target wasm32-unknown-unknown --release
  echo "==> generating web JS bindings with wasm-bindgen"
  mkdir -p web/pkg
  wasm-bindgen \
    --target web \
    --out-dir web/pkg \
    wasm/target/wasm32-unknown-unknown/release/zzt_port_wasm.wasm
else
  echo "Error: neither 'wasm-pack' nor 'wasm-bindgen' is on PATH." >&2
  echo "Install one of:" >&2
  echo "  cargo install wasm-pack" >&2
  echo "  cargo install wasm-bindgen-cli" >&2
  exit 1
fi

echo "==> built browser bundle in web/pkg/"
echo "Serve locally with: python3 -m http.server -d web 8080"
