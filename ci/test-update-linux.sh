#!/usr/bin/env bash
# Does an older Echo on Linux really become the new one? Starts the older AppImage in a home of its own, with a local stand-in for the update
# server that offers the new AppImage as version 99.0.0, and lets Echo click its own Update button. Then the file has to be the new one,
# the old Echo gone, and exactly one Echo running from the new file. Nothing here may reach echoclip.link: the caller sees to that
# (the hosts file on GitHub, a sandbox without a network on a PC).
#   xvfb-run -a bash ci/test-update-linux.sh <older Echo.AppImage> <new Echo.AppImage, its .sig next to it> [good|gone|cut|wrong]
# The third word (28 Dec 2026): the server also names our own copy, and that one is fine, not there (404), dead after 16 KB as in a network that
# blocks it, or another file. Whatever it is, the update has to arrive. For an older Echo that knows such a copy (updget.rs).
set -uo pipefail
old=$(readlink -f "$1"); new=$(readlink -f "$2"); own=${3:-}
case "$own" in ""|good|gone|cut|wrong) ;; *) echo "our own copy: good, gone, cut or wrong, not $own"; exit 2 ;; esac
if curl -s -o /dev/null --max-time 5 https://echoclip.link/health; then echo "echoclip.link can be reached: this start would count as a player's"; exit 2; fi
H=$(mktemp -d); failed=0
# Echo gets a runtime folder of its own, so a Wayland window server is named by its whole path (GitHub has X11 here)
[ -n "${WAYLAND_DISPLAY:-}" ] && export WAYLAND_DISPLAY="${XDG_RUNTIME_DIR:-}/${WAYLAND_DISPLAY##*/}"
check() { if [ "$1" = 0 ]; then echo "ok    $2"; else echo "FAIL  $2"; failed=1; fi; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
mkdir -p "$H/.config/EchoClip" "$H/.cache" "$H/.local/share" "$H/tmp" "$H/run" "$H/clips"; chmod 700 "$H/run"
cp "$old" "$H/Echo.AppImage"; chmod +x "$H/Echo.AppImage"
cat > "$H/.config/EchoClip/settings.json" <<S
{"clips_dir":"$H/clips","lang":"en","setup_done":true,"onboarded":true,"first_run":false,"lang_asked":true,"start_with_windows":false}
S
echo '{"auto_update":false}' > "$H/.config/EchoClip/native_ui.json"
NEW="$new" OWN="$own" python3 -I - > "$H/server.log" 2>&1 <<'P' &
import http.server, json, os, time
F = os.environ["NEW"]; SIG = open(F + ".sig").read().strip(); OWN = os.environ["OWN"]; HERE = "http://127.0.0.1:8977"
class S(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        print(self.path.split("?")[0], flush=True)
        if self.path.startswith("/update/"):
            o = json.dumps(dict(version="99.0.0", notes="test", url=HERE + "/Echo.AppImage", signature=SIG, **({"own": HERE + "/own/Echo.AppImage"} if OWN else {}))).encode()
        elif self.path in ("/Echo.AppImage", "/own/Echo.AppImage"):
            o = open(F, "rb").read()
            if self.path.startswith("/own/") and OWN == "gone":
                return self.send_error(404)
            if self.path.startswith("/own/") and OWN == "cut":
                self.send_response(200); self.send_header("content-length", str(len(o))); self.end_headers(); self.wfile.write(o[:16384]); self.wfile.flush()
                return time.sleep(600)
            if self.path.startswith("/own/") and OWN == "wrong":
                o = o[:-1] + bytes([o[-1] ^ 1])
        else:
            o = b"{}"
        self.send_response(200); self.send_header("content-length", str(len(o))); self.end_headers(); self.wfile.write(o)
    def do_POST(self):
        self.send_response(200); self.send_header("content-length", "2"); self.end_headers(); self.wfile.write(b"{}")
    do_PUT = do_POST
http.server.ThreadingHTTPServer(("127.0.0.1", 8977), S).serve_forever()
P
server=$!
# every Echo of this test: "<pid> <version it was built as>" (the window's program, not the AppImage's own starter)
echos() {
  local p e
  for p in /proc/[0-9]*; do
    e=$(readlink "$p/exe" 2>/dev/null) || continue
    case "$e" in *"/usr/bin/"*) ;; *) continue ;; esac
    tr '\0' '\n' < "$p/environ" 2>/dev/null | grep -qx "HOME=$H" || continue
    tr '\0' '\n' < "$p/environ" 2>/dev/null | grep -q "^APPIMAGE=$H/Echo.AppImage" && echo "${p#/proc/}"
  done
}
env HOME="$H" XDG_CONFIG_HOME="$H/.config" XDG_DATA_HOME="$H/.local/share" XDG_CACHE_HOME="$H/.cache" XDG_RUNTIME_DIR="$H/run" TMPDIR="$H/tmp" \
  DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null/no-bus ECHO_NO_RECORDER=1 ECHO_MPV_OPTS=ao=null APPIMAGE_EXTRACT_AND_RUN=1 \
  ECHO_CLOUD_API=http://127.0.0.1:8977 ECHO_UPDATE_CLICK="1 app" "$H/Echo.AppImage" > "$H/out.txt" 2>&1 &
sleep 15
first=$(echos); check $([ -n "$first" ]; echo $?) "the older Echo runs (${first:-none})"
want=$(sum "$new"); end=$((SECONDS + ${WAIT:-240}))
while [ $SECONDS -lt $end ] && [ "$(sum "$H/Echo.AppImage")" != "$want" ]; do sleep 2; done
check $([ "$(sum "$H/Echo.AppImage")" = "$want" ]; echo $?) "Echo's file is the new one"
sleep 25
now=$(echos); check $([ "$(echo "$now" | grep -c .)" = 1 ] && [ "$now" != "$first" ]; echo $?) "exactly one Echo runs, and not the one from before (${now:-none})"
sleep 20
check $([ -n "$now" ] && [ "$(echos)" = "$now" ]; echo $?) "it's still there 20 s later"
check $([ -z "$(find "$H" -maxdepth 1 -name '*.new')" ]; echo $?) "no half-written file is left"
# by what it found, not by how find ended: a folder of the running Echo may go while it looks
said() { [ -n "$(find "$H" -name "*.log" ! -name server.log -exec grep -hF -- "$1" {} + 2>/dev/null)" ]; }
asked() { grep -qx -- "$1" "$H/server.log"; }
if [ "$own" = good ]; then
  check $(asked /own/Echo.AppImage && ! asked /Echo.AppImage && said "update: from 127.0.0.1:8977: "; echo $?) "it came from our own copy alone"
elif [ -n "$own" ]; then
  check $(asked /own/Echo.AppImage && asked /Echo.AppImage && said "update: now from GitHub"; echo $?) "our own copy ($own) was tried, then GitHub's was taken"
fi
echo "== update server"; cat "$H/server.log"
echo "== what Echo wrote"; tail -n 25 "$H/out.txt"
find "$H" -name "*.log" ! -name server.log -size -2M -exec grep -hE "update:|APP CRASH|signature" {} + 2>/dev/null | tail -n 40
for p in $(echos); do kill "$p"; done; kill $server; sleep 1
rm -rf "${H:?}"
[ $failed = 0 ] && echo "The older Echo became the new one."
exit $failed
