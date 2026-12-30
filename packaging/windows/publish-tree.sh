#!/bin/bash
# The public copy of the source in <folder>: branch huss without Huss's private notes and the original's build robots.
# Usage: publish-tree.sh <empty folder>. Then commit and push it to the GitHub repo (vault: How-To/Echo Custom Build.md).
set -e
P=$1; cd "$(dirname "$0")/../.."; mkdir -p "$P"; git archive huss | tar -x -C "$P"
rm -rf "$P/.github" "$P/CLAUDE.md" "$P/AGENTS.md" "$P/huss-build.sh" "$P/huss-env.sh"
mv "$P/README.md" "$P/README-ECHO.md"; mv "$P/packaging/windows/GITHUB-README.md" "$P/README.md"
# the same name in the corner as nameless.js puts into the exe
sed -i 's/root\.own ? "Huss"/root.own ? "Me\xc2\xa0"/' "$P/prototype-native/ui/community_me.slint"
if grep -rnIE "Users[/\\\\]$(basename "$HOME")|192\.168\.0\.[0-9]+|100\.(88|84)\.[0-9]+\.[0-9]" "$P"; then echo "private details above: not ready to publish"; exit 1; fi
echo ready
