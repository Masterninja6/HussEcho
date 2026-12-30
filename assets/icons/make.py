#!/usr/bin/env python3
"""Echo's logo, the fox: every size of every version, in one folder per use, and the icon files the app and the site take from here.

    python3 assets/icons/make.py            the folders next to this file
    python3 assets/icons/make.py install    ... and copies them to where the app, the site and the bot read them

The drawings are in drawings/. Change one there and run this again, never a PNG by hand. Needs Inkscape and Pillow."""
import os, pathlib, re, shutil, subprocess, sys, tempfile
from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SIZES = (16, 20, 24, 32, 40, 48, 64, 96, 128, 180, 192, 256, 512, 1024)
STORE = (300, 1080, 2160)
# at 20 px and less the colour inside the ears only makes them grey, so it is left out there
EARS = re.compile(r'<path fill="#\w{6}" d="M(?:535\.06 126\.52|683\.72 131\.56|531\.53 182\.41|658\.58 186\.72)[^"]*"/>')
# folder, file name, drawing, sizes on top of SIZES, sizes in an .ico
USES = [
    ("1-taskbar-and-desktop", "echo", "dark", (), (16, 20, 24, 32, 40, 48, 64, 96, 128, 256)),
    ("2-top-left-dark-themes", "top-left-dark", "bright", (28, 56), ()),
    ("3-top-left-light-themes", "top-left-light", "light", (28, 56), ()),
    ("4-website-tab", "website", "bright", (), (16, 32, 48)),
    ("5-discord", "discord", "bright-square", (), ()),
    ("6-clip-watermark", "watermark", "dark", (), ()),
    ("7-store-and-listings", "store", "dark", STORE, ()),
    ("8-support-email", "support-email", "white-square", (), ()),
    ("9-spare-graphite", "graphite-square", "graphite-square", (), ()),
    ("9-spare-graphite", "graphite-rounded", "graphite-tile", (), ()),
]


def drawn(svgs, width):
    """{name: picture} of these SVG texts, by Inkscape, away from the desktop and its settings"""
    with tempfile.TemporaryDirectory() as t:
        steps = []
        for n, s in svgs.items():
            pathlib.Path(t, n + ".svg").write_text(s)
            steps.append(f"file-open:{t}/{n}.svg; export-filename:{t}/{n}.png; export-width:{width}; export-do; file-close")
        env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY")}
        env |= {"HOME": t, "XDG_CONFIG_HOME": t + "/c", "INKSCAPE_PROFILE_DIR": t + "/c", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/dev/null/no-bus"}
        os.mkdir(t + "/c")
        subprocess.run(["inkscape", "--shell"], input="\n".join(steps) + "\n", text=True, env=env, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return {n: Image.open(f"{t}/{n}.png").convert("RGBA").copy() for n in svgs}


def ico(path, sizes, at):
    """an .ico with each size drawn for itself, the biggest first or Pillow leaves the others out"""
    a = [at(s) for s in sorted(sizes, reverse=True)]
    a[0].save(path, sizes=[i.size for i in a], append_images=a[1:])


def folders():
    svgs = {p.stem: p.read_text() for p in (HERE / "drawings").glob("*.svg")}
    tiny = {n: EARS.sub("", s) for n, s in svgs.items()}
    assert all(len(EARS.findall(s)) == 2 for s in svgs.values()), "a drawing without the two inner ears"
    big, small = drawn(svgs, 2160), drawn(tiny, 1024)
    for d in {u[0] for u in USES}:
        shutil.rmtree(HERE / d, ignore_errors=True)
    for folder, name, drawing, more, icon in USES:
        out = HERE / folder
        out.mkdir(exist_ok=True)

        def at(s):
            im = small[drawing] if s <= 20 else big[drawing]
            return im if im.width == s else im.resize((s, s), Image.LANCZOS)
        (out / f"{name}.svg").write_text(svgs[drawing])
        for s in sorted(SIZES + more):
            at(s).save(out / f"{name}-{s}.png", optimize=True)
        if icon:
            ico(out / f"{name}.ico", icon, at)


def install():
    app, web, bot = HERE / "1-taskbar-and-desktop", HERE / "4-website-tab", HERE / "5-discord"
    site = ROOT / "cloud/site"
    for src, to in [
        (app / "echo.ico", "prototype-native/echo.ico"), (app / "echo.ico", "src-tauri/icons/icon.ico"),
        (app / "echo-256.png", "src-tauri/icons/icon.png"), (app / "echo-256.png", "prototype-native/ui/echo-icon.png"),
        (app / "echo-256.png", "flatpak/link.echoclip.Echo.png"), (bot / "discord-128.png", "discord-bot/public/echo.png"),
        (web / "website.ico", site / "favicon.ico"), (web / "website.svg", site / "favicon.svg"),
        (web / "website-192.png", site / "icon-192.png"), (web / "website-512.png", site / "icon-512.png"),
        (bot / "discord-180.png", site / "apple-touch-icon.png"),   # phones round it themselves
    ]:
        shutil.copyfile(src, ROOT / to)
    # the small picture on Discord's cards: the logo with room for its glow
    from PIL import ImageFilter
    logo = Image.open(web / "website-128.png")
    glow = Image.new("RGBA", (160, 160), (124, 92, 255, 0))
    glow.paste((124, 92, 255, 110), (16, 20), logo.getchannel("A"))
    glow = glow.filter(ImageFilter.GaussianBlur(8))
    glow.alpha_composite(logo, (16, 16))
    glow.save(site / "echo-card.png", optimize=True)


if __name__ == "__main__":
    folders()
    if "install" in sys.argv[1:]:
        install()
