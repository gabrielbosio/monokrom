#!/bin/sh
set -e

cargo build --release --target wasm32-unknown-unknown

if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "wasm-bindgen CLI not found. Install it with: cargo install wasm-bindgen-cli --version 0.2.129 --locked" >&2
    exit 1
fi

mkdir -p web/dist
wasm-bindgen --target no-modules --no-typescript \
    --out-dir web/dist --out-name monokrom_bindgen \
    target/wasm32-unknown-unknown/release/monokrom.wasm
mv web/dist/monokrom_bindgen_bg.wasm web/dist/monokrom.wasm

python3 - web/dist/monokrom_bindgen.js <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
source = path.read_text()
old = 'require("env")'
if old not in source:
    raise SystemExit("wasm-bindgen output did not contain expected env imports")
source = source.replace(old, "globalThis.__mkr_imports_env")

old = """
        wasm.__wbindgen_start();"""
if old not in source:
    raise SystemExit("wasm-bindgen output did not contain expected start call")
source = source.replace(old, "")
path.write_text(source)
PY

cp web/index.html web/dist/
cp web/gl.js web/dist/
cp web/sapp_jsutils.js web/dist/
cp web/quad-storage.js web/dist/
cp web/monokrom.js web/dist/

echo "Build complete. Serve web/dist/ to test."
echo "  python3 -m http.server -d web/dist 8080"
