#!/bin/sh
set -e

cargo build --release --target wasm32-unknown-unknown --bin monokrom --bin monokrom_explorer

if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "wasm-bindgen CLI not found. Install it with: cargo install wasm-bindgen-cli --version 0.2.129 --locked" >&2
    exit 1
fi

rm -rf web/dist
mkdir -p web/dist/editor web/dist/explorer
wasm-bindgen --target no-modules --no-typescript \
    --out-dir web/dist/editor --out-name monokrom_bindgen \
    target/wasm32-unknown-unknown/release/monokrom.wasm
wasm-bindgen --target no-modules --no-typescript \
    --out-dir web/dist/explorer --out-name monokrom_explorer_bindgen \
    target/wasm32-unknown-unknown/release/monokrom_explorer.wasm
mv web/dist/editor/monokrom_bindgen_bg.wasm web/dist/editor/monokrom.wasm
mv web/dist/explorer/monokrom_explorer_bindgen_bg.wasm web/dist/explorer/monokrom_explorer.wasm

python3 - web/dist/editor/monokrom_bindgen.js web/dist/explorer/monokrom_explorer_bindgen.js <<'PY'
import sys
from pathlib import Path

for arg in sys.argv[1:]:
    path = Path(arg)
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

cp web/index.html web/dist/editor/index.html
cp web/explorer.html web/dist/explorer/index.html

for dir in web/dist/editor web/dist/explorer; do
    cp web/gl.js "$dir/"
    cp web/sapp_jsutils.js "$dir/"
    cp web/quad-storage.js "$dir/"
    cp web/monokrom.js "$dir/"
done
cp web/explorer.js web/gamepad.png web/gamepad-labels.png web/dist/explorer/

echo "Build complete. Each directory is a standalone web build ready to zip."
echo "  editor:   web/dist/editor"
echo "  explorer: web/dist/explorer"
echo "Serve web/dist/ to test both:"
echo "  python3 -m http.server -d web/dist 8080"
