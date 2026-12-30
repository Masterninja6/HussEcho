#!/bin/bash
# HussEcho-Setup.exe from a finished build. Usage: build.sh <version> <folder with libmpv-2.dll, tools/, vulkan/> <makensis.exe> <out folder>
set -e
ROOT=$(cd "$(dirname "$0")/../.." && pwd); V=$1; PARTS=$2; NSIS=$3; OUT=$4
S="$OUT/stage"; mkdir -p "$S/tools" "$S/vulkan"
cp "$PARTS/libmpv-2.dll" "$S/"; cp "$PARTS"/tools/{ffmpeg,ffprobe,rclone}.exe "$S/tools/"; cp "$PARTS"/vulkan/* "$S/vulkan/"
# the builder's Windows user name stands in the compiler's file paths: replaced by one of the same length
node "$ROOT/packaging/windows/nameless.js" "$ROOT/prototype-native/target/release/echo-native-proto.exe" "$S/EchoClip.exe"
W() { cygpath -w "$1"; }
MSYS_NO_PATHCONV=1 "$NSIS" /V2 $FAST "/DVERSION=$V" "/DROOT=$(W "$ROOT")" "/DSTAGE=$(W "$S")" "/DOUT=$(W "$OUT")\\HussEcho-Setup.exe" "$(W "$ROOT/packaging/windows/hussecho.nsi")"
(cd "$OUT" && sha256sum HussEcho-Setup.exe | tee SHA256SUMS.txt)
