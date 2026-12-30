#!/usr/bin/env python3
"""Our own copy of the two files Echo updates itself with, in the storage behind files.echoclip.link (28 Dec 2026). GitHub's server near
somebody often has to fetch a new release from America first, and an update took minutes.

  own-files.py up <folder with the files> <version>   uploads them, loads them back and compares, then prints the folder's name
  own-files.py tidy <the server's answer to the release push>   removes old builds, never one the server still names
  own-files.py selftest

One folder per build: app/<version>-<12 letters of a SHA-256 over both files>/. Other bytes get another folder, so a file never changes and
may stay in every cache. GitHub keeps all files; without a copy Echo loads from there, so nothing here may stop a release.
OWN_STORE = rclone's name of the place (r2:echo-flatpak), OWN_BASE = its public address. The bucket also holds the Flatpak (repo/, deps/):
nothing outside app/ is ever touched."""
import hashlib, json, os, pathlib, re, subprocess, sys, tempfile, time, urllib.request

FILES = ["Echo-Setup.exe", "Echo-x86_64.AppImage"]
STORE = os.environ.get("OWN_STORE", "r2:echo-flatpak")
BASE = os.environ.get("OWN_BASE", "https://files.echoclip.link").rstrip("/")
NAME = re.compile(r"(\d+)\.(\d+)\.(\d+)(?:-(beta|dev)\.(\d+))?-[0-9a-f]{12}")
KEEP = 3
FOREVER = "Cache-Control: public, max-age=31536000, immutable"


def sha(stream):
    h = hashlib.sha256()
    while piece := stream.read(1 << 20):
        h.update(piece)
    return h.hexdigest()


def rclone(*args):
    return subprocess.run(["rclone", "--retries", "5", *args], check=True, stdout=subprocess.PIPE, text=True).stdout


def loaded(address):
    """the SHA-256 of what the world gets there. A new file can take a moment"""
    for wait in (0, 5, 20):
        time.sleep(wait)
        try:
            ask = urllib.request.Request(address, headers={"User-Agent": "Echo-release"})
            with urllib.request.urlopen(ask, timeout=60) as r:
                return sha(r)
        except OSError as e:
            why = e
    raise SystemExit(f"{address}: {why}")


def up(out, version):
    found = {p.name: p for p in sorted(pathlib.Path(out).rglob("*")) if p.name in FILES and p.is_file()}
    if not found:
        raise SystemExit("none of the files is here")
    sums = {n: sha(p.open("rb")) for n, p in sorted(found.items())}
    folder = f"{version}-{hashlib.sha256(' '.join(f'{n}:{s}' for n, s in sums.items()).encode()).hexdigest()[:12]}"
    if not NAME.fullmatch(folder):
        raise SystemExit(f"not a version: {version}")
    for n, p in found.items():
        # in one piece: then the file's mark (ETag) is one that can be compared when a download goes on
        rclone("copyto", str(p), f"{STORE}/app/{folder}/{n}", "--s3-upload-cutoff", "1G", "--header-upload", FOREVER)
        if (got := loaded(f"{BASE}/app/{folder}/{n}")) != sums[n]:
            raise SystemExit(f"{n} came back as other bytes ({got[:12]}, not {sums[n][:12]})")
        print(f"{n}: up and compared", file=sys.stderr)
    return f"app/{folder}"


def old(folders, named):
    """the folders that go: of each channel all but the newest three versions, except the ones the server names"""
    versions = {}
    for f in folders:
        if m := NAME.fullmatch(f):
            versions.setdefault(m[4], {}).setdefault(tuple(int(m[i] or 0) for i in (1, 2, 3, 5)), []).append(f)
    gone = [f for v in versions.values() for n in sorted(v, reverse=True)[KEEP:] for f in v[n]]
    return sorted(f for f in gone if f"app/{f}" not in named)


def tidy(answer):
    try:
        named = json.loads(pathlib.Path(answer).read_text())["own"]
    except (OSError, ValueError, KeyError, TypeError):
        named = None
    if not isinstance(named, list) or not named:
        print("the server named no folder: nothing is removed")
        return
    folders = [x.rstrip("/") for x in rclone("lsf", "--dirs-only", f"{STORE}/app").splitlines()]
    for f in old(folders, named):
        rclone("purge", f"{STORE}/app/{f}")
        print("removed", f)


def selftest():
    h = "-0123456789ab"
    f = [v + h for v in ("2.0.8", "2.0.9", "2.0.10", "2.0.11", "2.0.12-beta.9", "2.0.12-beta.10", "2.0.12-beta.11", "2.0.13-beta.1", "2.0.12-dev.1")]
    twice = "2.0.11-aaaaaaaaaaaa"   # two builds of one version count once
    assert old(f + [twice], []) == ["2.0.12-beta.9" + h, "2.0.8" + h]
    assert old(f, ["app/2.0.8" + h]) == ["2.0.12-beta.9" + h], "what the server names stays"
    assert old(["repo", "deps", "..", "", "2.0.1", "2.0.1-0123456789ab/x"] + f[1:4], []) == [], "foreign names are left alone"
    global rclone, STORE, BASE
    did, real = [], rclone
    with tempfile.TemporaryDirectory() as t:
        t = pathlib.Path(t)
        STORE, BASE = str(t / "store"), (t / "store").as_uri()
        broken = []

        def rclone(what, *a):
            """a folder instead of the storage"""
            did.append((what, a[0]))
            if what == "copyto":
                to = pathlib.Path(a[1])
                to.parent.mkdir(parents=True, exist_ok=True)
                to.write_bytes(b"half" if broken else pathlib.Path(a[0]).read_bytes())
            elif what == "purge":
                for p in pathlib.Path(a[0]).iterdir():
                    p.unlink()
                pathlib.Path(a[0]).rmdir()
            else:
                return "".join(f"{p.name}/\n" for p in pathlib.Path(a[1]).iterdir())
        try:
            for os_, n in (("windows", FILES[0]), ("linux", FILES[1])):
                (t / "out" / os_).mkdir(parents=True)
                (t / "out" / os_ / n).write_text(n)
            (t / "out" / "linux" / "Echo-x86_64.AppImage.zsync").write_text("not this one")
            one = up(t / "out", "2.0.9")
            assert NAME.fullmatch(one[4:]) and sorted(p.name for p in (t / "store" / one).iterdir()) == sorted(FILES)
            assert up(t / "out", "2.0.9") == one, "the same files again: the same folder"
            (t / "out" / "linux" / FILES[1]).write_text("built again")
            assert up(t / "out", "2.0.9") != one, "other bytes: another folder"
            for bad in ("2.0", "../2.0.9", "2.0.9-stable.1"):
                try:
                    up(t / "out", bad)
                    raise AssertionError(bad)
                except SystemExit:
                    pass
            broken.append(1)
            try:
                up(t / "out", "2.0.10")
                raise AssertionError("half a file was taken")
            except SystemExit as e:
                assert "other bytes" in str(e)
            broken.clear()
            for v in ("2.0.11", "2.0.12", "2.0.13"):
                newest = up(t / "out", v)
            left = lambda: sorted({p.name.split("-")[0] for p in (t / "store" / "app").iterdir()})
            before = left()
            for text in ("", "{}", '{"own": []}', '{"own": null}', "<html>"):
                (t / "answer").write_text(text)
                tidy(t / "answer")
            tidy(t / "nothing here")
            assert left() == before and not any(w == "purge" for w, _ in did), "no list: nothing is removed"
            (t / "answer").write_text(json.dumps({"own": [newest, one]}))
            tidy(t / "answer")
            assert left() == ["2.0.11", "2.0.12", "2.0.13", "2.0.9"] and (t / "store" / one).is_dir()
        finally:
            rclone = real
    print("own-files.py selftest: ok")


if __name__ == "__main__":
    a = sys.argv[1:]
    if a[:1] == ["selftest"]:
        selftest()
    elif a[:1] == ["up"] and len(a) == 3:
        print(up(a[1], a[2]))
    elif a[:1] == ["tidy"] and len(a) == 2:
        tidy(a[1])
    else:
        raise SystemExit(__doc__)
