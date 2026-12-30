#!/usr/bin/env python3
"""The Discord server's banner (960 x 540) in five styles, into 5-discord-moving/:
  1 the old blurry game backdrop with the fox and the address, 2 the same with the fox only (both stills),
  3 dark like the bot's cards with a large pale violet fox on the right, 4 a big white fox cut off at the bottom, 5 the fox of 3 on the backdrop of 1
  with its falling sparks (these three move, GIF + PNG).
  python3 banner.py           all of them
  python3 banner.py still     only the PNGs
  python3 banner.py banner-5-starry     only that one
In 3 and 4 the light drifts, the fox breathes and both ears twitch. Every movement ends where it began, so the loop has no seam.

In a wide channel list Discord cuts the banner at the top and bottom (351 px wide: only 92 to 448 of the 540 are left) and lays the
server's name over it, dark down to 240: what has to be seen sits between 240 and 448.
Needs Pillow, numpy, fontTools, ffmpeg and Inkscape (through make.py)."""
import functools, importlib.util, math, pathlib, re, subprocess, sys, tempfile
from concurrent.futures import ProcessPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
import numpy as np
from PIL import Image, ImageChops, ImageFilter, ImageOps
from make import drawn

W, H, SS = 960, 540, 2
FPS, SECS = 12.5, 6          # a GIF counts in hundredths of a second: 8 each
N = round(FPS * SECS)
OUT = HERE / "5-discord-moving"
VIOLET, DEEP = "#6a4cf5", "#2a1a80"

SVG = (ROOT / "assets/icons/drawings/bright.svg").read_text()
FAR = re.findall(r'<path fill="#cbbdff" d="M638\.36.*?/>|<path fill="#7c61f6" d="M683\.72.*?/>', SVG)
INNER = re.search(r'<path fill="#cbbdff" d="M535\.06.*?/>', SVG)[0]
# the near ear is a part of the head's line: cut out here, with a foot that reaches into the head so that no gap opens when it turns
EDGE = "C487.19 158.44 495.59 118.13 519.11 89.57C577.90 101.33 626.61 156.76 647.78 225.15"
NEAR = f'<path fill="#ffffff" d="M487.19 189.51{EDGE}L640 262C590 290 530 280 492 240Z"/>' + INNER
TURN = {"near": (567, 232), "far": (692, 300)}      # where each ear is fixed


def pieces(size):
    """far ear, body and near ear, each on the drawing's whole square, so they fit on each other"""
    head = SVG[:SVG.index("<g ")] + "<g>"
    body = re.sub(r'<rect width="1024" height="1024" rx="282" fill="url\(#b\)"/>(<path [^>]*/>){2}', "", SVG)
    body = re.sub(r'<g filter="url\(#s\)".*?</g>', "", body)
    for e in (*FAR, INNER):
        body = body.replace(e, "")
    assert body.count(EDGE) == 1, "the head's line looks different: cut the ear out anew"
    body = body.replace(EDGE, "C540 189 598 202 647.78 225.15")
    return drawn({"far": head + "".join(FAR) + "</g></svg>", "body": body, "near": head + NEAR + "</g></svg>"}, size)


def twitch(t, at, long=.6):
    """0 at rest; a quick to and fro around `at` seconds"""
    k = max(0.0, 1 - abs(t * SECS - at) / long)
    return math.sin(k * math.pi * 2) * k


def fox(parts, t):
    s = parts["body"].width
    turn = {"near": 9 * twitch(t, 1.5) + 5 * twitch(t, 4.6, .45), "far": 10 * twitch(t, 1.66) + 9 * twitch(t, 3.4)}
    im = Image.new("RGBA", (s, s))
    for n in ("far", "body", "near"):
        p = parts[n]
        if turn.get(n):
            p = p.rotate(-turn[n], Image.BICUBIC, center=tuple(v * s / 1024 for v in TURN[n]))
        im.alpha_composite(p)
    h = 1 + .016 * math.sin(4 * math.pi * t)                 # a breath every three seconds, the feet stay where they are
    foot = s * .9
    return im.transform(im.size, Image.AFFINE, (h ** .5, 0, s * .5 * (1 - h ** .5), 0, 1 / h, foot * (1 - 1 / h)), Image.BICUBIC)


def wave(t, laps=1, shift=0.0):
    return math.sin(2 * math.pi * (laps * t + shift))


def dark(lights):
    """the dark ground of our cards (shared/cards/page_cards.py) with softer lights (x, y, radius, colour, strength; parts of the width). No
    noise in it: that made the GIFs 18 MB, and Discord takes 10"""
    y, x = np.mgrid[0:H, 0:W] / W
    px = np.ones((H, W, 3)) * (0x10, 0x10, 0x14)
    for lx, ly, r, c, k in lights:
        a = np.clip(1 - ((x - lx) ** 2 + (y - ly) ** 2) / r ** 2, 0, 1) ** 3 * k
        px += (np.array([int(c[i:i + 2], 16) for i in (1, 3, 5)]) - px) * a[..., None]
    return Image.fromarray(np.clip(px + .5, 0, 255).astype("uint8")).convert("RGBA")


def third(parts, t):
    im = dark([(.72 + .13 * wave(t), .43 + .05 * wave(t, 1, .25), .52 + .05 * wave(t, 2, .1), VIOLET, .9 + .1 * wave(t, 2)),
               (.12 - .08 * wave(t, 1, .1), .4 + .04 * wave(t, 1, .4), .42, DEEP, .75 + .2 * wave(t, 1, .6))])
    size = 512
    f = fox(parts, t).resize((size, size), Image.LANCZOS)
    # pale violet instead of the fox's colours: the brighter a part of it, the more of it is there
    light = ImageChops.multiply(f.convert("L"), f.getchannel("A"))
    shine = Image.new("RGBA", f.size, (190, 172, 255, 0))
    most = 128 + 14 * wave(t, 2)
    shine.putalpha(light.point(lambda v: round((v / 255) ** 2.2 * most)))
    im.alpha_composite(shine, (445, 155))
    return im


def fourth(parts, t):
    im = dark([(.5 + .2 * wave(t), .36 + .03 * wave(t, 1, .25), .46 + .04 * wave(t, 2, .1), VIOLET, .9 + .1 * wave(t, 2)),
               (.5 - .36 * wave(t), .46, .4, DEEP, .8)])
    size = 500
    f = fox(parts, t).resize((size, size), Image.LANCZOS)
    shade = Image.new("L", im.size)
    shade.paste(f.getchannel("A").point(lambda v: v * 90 // 255), (230, 196))
    ink = Image.new("RGBA", im.size, (14, 8, 40, 0))
    ink.putalpha(shade.filter(ImageFilter.GaussianBlur(16)))
    im.alpha_composite(ink)
    im.alpha_composite(f, (230, 190))
    return im


@functools.cache
def scenery():
    """the blurry game scene and the falling sparks of the banner before the fox, from its own script. Turned round, so that its bright
    spot lies beside the fox"""
    was, sys.argv = sys.argv, ["make.py", ".", "sw2"]
    try:
        spec = importlib.util.spec_from_file_location("oldbanner", HERE / "old-logo/discord/animated/make.py")
        old = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(old)
    finally:
        sys.argv = was
    back = ImageOps.mirror(old.grade(W * SS, H * SS))
    return back, back.resize((W, H), Image.LANCZOS), old.Embers(60, W * SS, H * SS, 3, SS)


def fifth(parts, t):
    """the fox of 3 on the backdrop of 1 and 2"""
    back, calm, sparks = scenery()
    size = 512
    f, at = fox(parts, t).resize((size, size), Image.LANCZOS), (445, 155)
    here = Image.new("L", (W, H))
    here.paste(f.getchannel("A"), at)
    im = Image.composite(calm, sparks.draw(back, t).resize((W, H), Image.LANCZOS), here).convert("RGBA")   # no sparks through the fox
    ink = Image.new("RGBA", im.size, (14, 6, 44, 0))
    shade = Image.new("L", im.size)
    shade.paste(f.getchannel("A").point(lambda v: v * 150 // 255), at)
    ink.putalpha(shade.filter(ImageFilter.GaussianBlur(26)))
    im.alpha_composite(ink)
    light = ImageChops.multiply(f.convert("L"), f.getchannel("A"))
    shine = Image.new("RGBA", f.size, (208, 190, 255, 0))
    shine.putalpha(light.point(lambda v: round((v / 255) ** 1.9 * 215)))
    im.alpha_composite(shine, at)
    return im


def address(cx, base, cap):
    from fontTools.ttLib import TTFont
    from PIL import ImageDraw, ImageFont
    big = (W * SS, H * SS)
    cx, base, cap = cx * SS, base * SS, cap * SS
    with tempfile.NamedTemporaryFile(suffix=".ttf") as f:
        t = TTFont(ROOT / "cloud/site/fonts/host-grotesk.woff2")
        t.flavor = None
        t.save(f.name)
        font = ImageFont.truetype(f.name, 100)
        font.set_variation_by_axes([800])
        font = ImageFont.truetype(f.name, round(100 * cap / -font.getbbox("H", anchor="ls")[1]))
        font.set_variation_by_axes([800])
        text, track, a = "ECHOCLIP.LINK", cap * .3, Image.new("L", big)
        wide = [font.getlength(c) for c in text]
        x = cx - (sum(wide) + track * (len(text) - 1)) / 2
        for c, w in zip(text, wide):
            ImageDraw.Draw(a).text((x, base), c, font=font, fill=255, anchor="ls")
            x += w + track
    lay = Image.new("RGBA", big, (0x1e, 0x10, 0x5c, 0))
    lay.putalpha(a.filter(ImageFilter.GaussianBlur(cap * .3)).point(lambda v: round(v * .9)))
    lay.paste((255, 255, 255, 255), (0, 0), a)
    return lay.resize((W, H), Image.LANCZOS)


def backdrop(parts, size, cy, text):
    """1 and 2: the blurry game scene of the banner before the fox"""
    im = Image.open(HERE / "old-logo/discord/animated/echo-discord-invite-background.png").convert("RGBA").resize((W, H), Image.LANCZOS)
    f, at = fox(parts, 0).resize((size, size), Image.LANCZOS), (W // 2 - size // 2, cy - size // 2)
    shade = Image.new("L", im.size)
    shade.paste(f.getchannel("A").point(lambda v: v * 70 // 255), (at[0], at[1] + 6))
    ink = Image.new("RGBA", im.size, (20, 8, 50, 0))
    ink.putalpha(shade.filter(ImageFilter.GaussianBlur(14)))
    im.alpha_composite(ink)
    im.alpha_composite(f, at)
    if text:
        im.alpha_composite(address(W // 2, 404, 18))
    return im


STILL = {"banner-1-backdrop-and-address": (170, 284, True), "banner-2-backdrop": (215, 308, False)}
MOVES = {"banner-3-dark": third, "banner-4-big-fox": fourth, "banner-5-starry": fifth}


def one(job):
    name, parts, i, to = job
    MOVES[name](parts, i / N).convert("RGB").save(to)


if __name__ == "__main__":
    parts = pieces(512 * SS)
    only = [a for a in sys.argv[1:] if a in STILL or a in MOVES] or [*STILL, *MOVES]
    for name, how in STILL.items():
        if name not in only:
            continue
        backdrop(parts, *how).convert("RGB").save(OUT / f"{name}.png", optimize=True)
    for name, make in MOVES.items():
        if name not in only:
            continue
        make(parts, 0).convert("RGB").save(OUT / f"{name}.png", optimize=True)
        if "still" in sys.argv:
            continue
        with tempfile.TemporaryDirectory(dir=pathlib.Path.home() / ".cache") as d:
            with ProcessPoolExecutor(6) as pool:
                list(pool.map(one, [(name, parts, i, f"{d}/f{i:03}.png") for i in range(N)], chunksize=5))
            src = ["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", f"{d}/f%03d.png"]
            subprocess.run(src + ["-vf", "palettegen=max_colors=255:stats_mode=full", f"{d}/pal.png"], check=True)
            subprocess.run(src + ["-i", f"{d}/pal.png", "-lavfi", "paletteuse=dither=bayer:bayer_scale=5", "-loop", "0", str(OUT / f"{name}.gif")], check=True)
        size = (OUT / f"{name}.gif").stat().st_size / 1e6     # scale 3 makes it 17 MB, without dots the light shows rings
        assert size < 9.95, f"{name}.gif has {size:.1f} MB, Discord takes 10"
