#!/usr/bin/env python3
"""The fox as it stands in the site's pages, drawn from plain shapes in the colours of the site's theme (echo.css).

    python3 assets/icons/shapes.py            writes fox-inline.svg next to this file
    python3 assets/icons/shapes.py install    ... and puts it into the site's pages, in place of the one that is there

A page shows it several times, so it can't hold a cut, a blur or a gradient: they need names, and a name counts once a page. The
tail's tip is cut to the tail here, the tile is the box around it. Taken from drawings/bright.svg. Needs shapely."""
import pathlib, re, sys
from shapely.geometry import Polygon

HERE = pathlib.Path(__file__).resolve().parent
CLOUD = HERE.parents[1] / "cloud"


def points(d):
    """the outline as points: M, L, H, V, C, all absolute"""
    t = re.findall(r"[MLHVCZ]|-?\d+(?:\.\d+)?", d)
    out, i, op = [], 0, ""
    while i < len(t):
        if t[i].isalpha():
            op, i = t[i], i + 1
            if op == "Z":
                break
        n = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6}[op]
        v, i = [float(x) for x in t[i:i + n]], i + n
        if op == "H":
            out.append((v[0], out[-1][1]))
        elif op == "V":
            out.append((out[-1][0], v[0]))
        elif op == "C":
            a, b, c, e = out[-1], v[0:2], v[2:4], v[4:6]
            for k in range(1, 25):
                s = k / 24
                out.append(tuple((1 - s) ** 3 * a[j] + 3 * (1 - s) ** 2 * s * b[j] + 3 * (1 - s) * s * s * c[j] + s ** 3 * e[j] for j in (0, 1)))
        else:
            out.append((v[0], v[1]))
    return out


def cut(d, by):
    g = Polygon(points(d)).buffer(0) & Polygon(points(by)).buffer(0)
    parts = [p for p in getattr(g, "geoms", [g]) if p.area > 20]
    return "".join("M" + "L".join(f"{round(x)} {round(y)}" for x, y in p.simplify(.9).exterior.coords[:-1]) + "Z" for p in parts)


def inline():
    svg = (HERE / "drawings/bright.svg").read_text().split('rx="282" fill="url(#b)"/>')[1]
    d = [m[2] for m in re.finditer(r'<path fill="(#\w+)"(?: clip-path="[^"]*")? d="([^"]+)"/>', svg)]
    hill, near, ear, band, tail, tip, gap, head, eye, in1, in2, nose = [x if n == 5 else re.sub(r"-?\d+\.\d+", lambda m: str(round(float(m[0]))), x) for n, x in enumerate(d)]
    tip = cut(tip, tail)
    v = lambda k, c: f'fill="var(--fx-{k},{c})"'
    return ('<svg viewBox="0 0 1024 1024" aria-hidden="true">'
            f'<path {v("w", "#5f44dd")} d="{hill}"/><path {v("v", "#513aba")} d="{near}"/>'
            f'<path {v("b", "#cbbdff")} d="{ear}{band}"/><path fill="#fff" d="{tail}"/><path {v("t", "#bcaaff")} d="{tip}"/>'
            f'<path {v("g", "#2a1e62")} d="{gap}"/><path fill="#fff" d="{head}"/><path {v("e", "#1e1545")} d="{eye}"/>'
            f'<path {v("b", "#cbbdff")} d="{in1}"/><path {v("d", "#7c61f6")} d="{in2}"/><path fill="#fff" d="{nose}"/></svg>')


# the mark in a page: the fox, or the ring with the play button it was before 27 Dec 2026
MARK = re.compile(r'<svg viewBox=\\?"0 0 (?:64 64|1024 1024)\\?"[^>]*>(?:<g opacity=\\?"\.72\\?"><path d=\\?"M11\.8 40|<path fill=\\?"var\(--fx-w).*?</svg>', re.S)


def install(svg):
    """into the English pages and the server's; the other languages come from i18n/build.py"""
    files = [p for p in (CLOUD / "site").rglob("*.html") if len(p.relative_to(CLOUD / "site").parts[0]) != 2]
    n = 0
    for p in files + [CLOUD / "src/site-shell.js", CLOUD / "src/index.js"]:
        s = p.read_text()
        new, k = MARK.subn(lambda m: svg.replace('"', '\\"') if '\\"' in m[0] else svg, s)
        if new != s:
            p.write_text(new)
        n += k
    print(n, "marks in", len(files) + 2, "files")


if __name__ == "__main__":
    s = inline()
    (HERE / "fox-inline.svg").write_text(s.replace("<svg ", '<svg xmlns="http://www.w3.org/2000/svg" ') + "\n")
    print(len(s), "characters")
    if "install" in sys.argv[1:]:
        install(s)
