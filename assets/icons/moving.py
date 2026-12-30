#!/usr/bin/env python3
"""The Discord server's moving picture: the logo's own hills, the fox asleep on them.
It breathes, an ear twitches once a loop, stars twinkle and sparks drift up. Every movement ends where it began, so the loop has no seam.
  python3 moving.py        the picture (512 x 512) as GIF and PNG, into 5-discord-moving/
  python3 moving.py still    only the PNG
The server's banner is banner.py's.
Needs Pillow, ffmpeg and Inkscape (through make.py)."""
import math, pathlib, random, re, subprocess, sys, tempfile
from concurrent.futures import ProcessPoolExecutor
from PIL import Image, ImageChops, ImageDraw, ImageFilter

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = HERE / "5-discord-moving"
from make import drawn

FPS, SECS, SS = 15, 6, 2
N = FPS * SECS
FOX = (ROOT / "assets/icons/drawings/bright.svg").read_text()
EAR = re.findall(r'<path fill="#cbbdff" d="M638\.36.*?/>|<path fill="#7c61f6" d="M683\.72.*?/>', FOX)


def layers(size):
    """the far ear and the rest of the fox, each on the drawing's whole square, so they fit on each other"""
    head = FOX[:FOX.index("<g ")] + '<g>'
    body = re.sub(r'<rect width="1024" height="1024" rx="282" fill="url\(#b\)"/>(<path [^>]*/>){2}', "", FOX)
    body = re.sub(r'<g filter="url\(#s\)".*?</g>', "", body)
    for e in EAR:
        body = body.replace(e, "")
    out = drawn({"ear": head + "".join(EAR) + "</g></svg>", "body": body}, size)
    return out["ear"], out["body"]


def fox(parts, t):
    """the fox at this moment: a breath every three seconds, the ear twice, quickly"""
    ear, body = parts
    s = body.width
    k = max(0.0, 1 - abs(t * SECS - 4.1) / 0.55)
    turn = 9 * math.sin(k * math.pi * 2) * k if k else 0
    im = ear.rotate(-turn, Image.BICUBIC, center=(s * .675, s * .3))
    im.alpha_composite(body)
    h = 1 + 0.012 * math.sin(2 * math.pi * 2 * t)            # the feet stay where they are
    foot = s * .9
    return im.transform(im.size, Image.AFFINE, (h ** .5, 0, s * .5 * (1 - h ** .5), 0, 1 / h, foot * (1 - 1 / h)), Image.BICUBIC)


def gradient(w, h, stops):
    im = Image.new("RGB", (1, h))
    for y in range(h):
        v = y / (h - 1)
        for (a, ca), (b, cb) in zip(stops, stops[1:]):
            if a <= v <= b:
                f = (v - a) / (b - a)
                im.putpixel((0, y), tuple(round(p + (q - p) * f) for p, q in zip(ca, cb)))
                break
    return im.resize((w, h))


def ground(w, h, line, moon):
    """sky, light behind the fox and three hills; `line` = where the hills begin (part of the height)"""
    im = gradient(w, h, [(0, (0x1c, 0x12, 0x4a)), (.42, (0x4a, 0x31, 0xb4)), (.75, (0x90, 0x72, 0xff)), (1, (0x90, 0x72, 0xff))])
    light = Image.new("RGB", (w, h))
    x, y, r = moon
    ImageDraw.Draw(light).ellipse((x - r * 1.5, y - r, x + r * 1.5, y + r), fill=(0x4c, 0x38, 0x86))
    im = ImageChops.add(im, light.filter(ImageFilter.GaussianBlur(r * .5)))
    d = ImageDraw.Draw(im)
    for colour, top, waves in (((0x6d, 0x51, 0xec), line - .05, ((.030, 1.3, .1), (.012, 3.1, .5))), ((0x5a, 0x40, 0xd4), line + .06, ((.034, .9, .62), (.010, 2.3, .2))), ((0x43, 0x2d, 0xa6), line + .2, ((.030, 1.1, .3), (.012, 2.7, .8)))):
        d.polygon([(0, h)] + [(i, h * (top + sum(a * math.sin(2 * math.pi * (f * i / w + p)) for a, f, p in waves))) for i in range(0, w + 1, 2)] + [(w, h)], fill=colour)
    return im


class Sky:
    def __init__(self, w, h, stars, sparks, sc, seed=4):
        r = random.Random(seed)
        self.w, self.h, self.sc = w, h, sc
        self.stars = [(r.random() * w, r.random() ** 1.3 * h * .5, r.uniform(.7, 1.7) * sc, r.choice([1, 2, 3]), r.random()) for _ in range(stars)]
        self.sparks = [(r.random() * w, r.random(), r.uniform(1.1, 2.5) * sc, r.choice([1, 1, 2]), r.random(), r.uniform(.01, .035) * w) for _ in range(sparks)]

    def draw(self, im, t):
        lay = Image.new("RGB", im.size)
        d = ImageDraw.Draw(lay)
        for x, y, s, n, p in self.stars:
            a = .35 + .4 * math.sin(2 * math.pi * (n * t + p))
            if a > 0:
                d.ellipse((x - s, y - s, x + s, y + s), fill=tuple(round(v * a) for v in (225, 215, 255)))
        for x, y0, s, laps, p, sway in self.sparks:
            v = (y0 + laps * t) % 1                         # 0 = just born at the bottom, 1 = gone at the top
            y = self.h * (1.04 - 1.0 * v)
            x = x + sway * math.sin(2 * math.pi * (laps * t + p))
            a = min(1, v * 6, (1 - v) * 2.2) * (.75 + .25 * math.sin(2 * math.pi * (3 * t + p)))
            d.ellipse((x - s, y - s, x + s, y + s), fill=tuple(round(c * a) for c in (255, 196, 236)))
        glow = lay.filter(ImageFilter.GaussianBlur(3.2 * self.sc))
        return ImageChops.add(ImageChops.add(ImageChops.add(im, glow), glow), lay)


def shadow(size, box, dark):
    lay = Image.new("RGBA", size, (0x14, 0x0a, 0x3c, 0))
    a = Image.new("L", size)
    ImageDraw.Draw(a).ellipse(box, fill=dark)
    lay.putalpha(a.filter(ImageFilter.GaussianBlur((box[3] - box[1]) * .28)))
    return lay


def scene():
    w = h = 512 * SS
    size, cx, cy = 440 * SS, 256 * SS, 256 * SS
    under = shadow((w, h), (cx - size * .36, cy + size * .3, cx + size * .36, cy + size * .47), 150)
    return dict(back=ground(w, h, .72, (cx, cy, 230 * SS)), sky=Sky(w, h, 18, 14, SS * 1.6, 9), under=under, parts=layers(size), at=(cx - size // 2, cy - size // 2), out=(w // SS, h // SS))


def frame(s, t):
    im = s["sky"].draw(s["back"], t).convert("RGBA")
    im.alpha_composite(s["under"])
    im.alpha_composite(fox(s["parts"], t), s["at"])
    return im.convert("RGB").resize(s["out"], Image.LANCZOS)


def flat(path):
    """the fox's own three colours exactly as they are in the palette: a near-white instead of white shows as a pattern of dots"""
    pal = Image.open(path).convert("RGBA")
    px = pal.load()
    for c in ((255, 255, 255), (0xcb, 0xbd, 0xff), (0xbc, 0xaa, 0xff)):
        far = {(x, y): sum((a - b) ** 2 for a, b in zip(px[x, y], c)) for x in range(16) for y in range(16) if px[x, y][3]}
        for q in [q for q, v in far.items() if v < 260] or [min(far, key=far.get)]:
            px[q] = (*c, 255)
    pal.save(path)


def one(job):
    s, i, to = job
    frame(s, i / N).save(to)


if __name__ == "__main__":
    for name in ("echo-discord-icon",):
        s = scene()
        frame(s, .3).save(OUT / f"{name}.png", optimize=True)
        if "still" in sys.argv:
            continue
        with tempfile.TemporaryDirectory(dir=pathlib.Path.home() / ".cache") as d:
            with ProcessPoolExecutor(6) as pool:
                list(pool.map(one, [(s, i, f"{d}/f{i:03}.png") for i in range(N)], chunksize=5))
            src = ["ffmpeg", "-v", "error", "-y", "-framerate", str(FPS), "-i", f"{d}/f%03d.png"]
            subprocess.run(src + ["-vf", "palettegen=max_colors=255:stats_mode=full", f"{d}/pal.png"], check=True)
            flat(f"{d}/pal.png")
            subprocess.run(src + ["-i", f"{d}/pal.png", "-lavfi", "paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle", "-loop", "0", str(OUT / f"{name}.gif")], check=True)
