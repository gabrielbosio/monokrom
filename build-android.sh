#!/bin/sh
set -e

if [ -z "$NDK_HOME" ]; then
    echo "NDK_HOME must point to the Android NDK" >&2
    exit 1
fi

if [ -z "$ANDROID_HOME" ] && [ -z "$ANDROID_SDK_HOME" ]; then
    echo "ANDROID_HOME or ANDROID_SDK_HOME must point to the Android SDK" >&2
    exit 1
fi

if ! command -v cargo-quad-apk >/dev/null 2>&1; then
    echo "cargo-quad-apk not found. Install a version compatible with your Rust toolchain." >&2
    exit 1
fi

cargo quad-apk build --release --bin monokrom_explorer "$@"

echo "APK output:"
echo "  target/android-artifacts/release/apk/monokrom_explorer.apk"
