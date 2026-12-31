#!/bin/bash
# A new version for everybody: their HussEcho shows a popup and updates itself with one click.
#   release.sh make <version> <notes> <parts folder> <makensis.exe> <out folder>    the setup, signed, and update.json; nothing is online yet
#   release.sh publish <version> <out folder>                                      source and setup to GitHub. From then on everybody is offered it
# Before "make": commit, then ECHO_VERSION=<version> bash huss-build.sh build --release. Between the two: try the setup (host pc).
# The key in ~/.hussecho signs it. Without that file no copy out there takes an update any more, so keep it, and never put it in the repo.
set -e
ROOT=$(cd "$(dirname "$0")/../.." && pwd); HERE="$ROOT/packaging/windows"; KEY="$HOME/.hussecho/update-key.json"; REPO=Masterninja6/HussEcho
V=$2; [[ $V =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version like 1.0.2"; exit 1; }
case $1 in
make)
  OUT=$6; mkdir -p "$OUT"
  IS=$(powershell -NoProfile -Command "(Get-Item '$(cygpath -w "$ROOT/prototype-native/target/release/echo-native-proto.exe")').VersionInfo.FileVersion" | tr -d '\r')
  [ "$IS" = "$V" ] || { echo "the built app says $IS, not $V: build it with ECHO_VERSION=$V"; exit 1; }
  bash "$HERE/build.sh" "$V" "$4" "$5" "$OUT"
  SIG=$(node "$HERE/sign.js" "$(cygpath -w "$KEY")" "$(cygpath -w "$OUT/HussEcho-Setup.exe")")
  V="$V" NOTES="$3" SIG="$SIG" URL="https://github.com/$REPO/releases/download/v$V/HussEcho-Setup.exe" node -e '
    const e = process.env;
    process.stdout.write(JSON.stringify({ version: e.V, notes: e.NOTES, pub_date: new Date().toISOString(), url: e.URL, signature: e.SIG }, null, 1))' > "$OUT/update.json"
  echo "made: $OUT" ;;
publish)
  OUT=$3; cd "$ROOT"
  [ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "not everything is committed"; exit 1; }
  grep -q "\"version\": \"$V\"" "$OUT/update.json"; (cd "$OUT" && sha256sum -c SHA256SUMS.txt)
  T=$(mktemp -d); G=(git -c credential.helper= -c "credential.helper=!gh auth git-credential")
  "${G[@]}" clone -q "https://github.com/$REPO.git" "$T/repo"
  (cd "$T/repo" && git rm -rq . ); bash "$HERE/publish-tree.sh" "$T/repo"
  cd "$T/repo"; git add -A
  git -c user.name=Huss -c user.email=huss@localhost commit -qm "HussEcho $V"
  "${G[@]}" push -q origin HEAD:main
  node -p 'JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).notes' "$(cygpath -w "$OUT/update.json")" > "$T/notes.md"
  gh release create "v$V" "$OUT/HussEcho-Setup.exe" "$OUT/update.json" "$OUT/SHA256SUMS.txt" -R "$REPO" --target main --latest --title "HussEcho $V" --notes-file "$T/notes.md" ;;
*) echo "make or publish"; exit 1 ;;
esac
