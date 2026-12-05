#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
"""Draws an export's ground faces from above, each in how the game draws it: walkable ground (the ground's paint, green), steep
faces (their own paint, brown), steep faces drawn by the score maps (orange), the rest grey. Where the walkable and the steep
meet is the edge a cliff's foot shows in the game; a face with two sides on that edge is a spike, the tip of a tooth (a sliver isn't), and is
filled red. With the export's feet.txt (the foot samples the smoothing repainted), each is a blue dot, and only spikes within a
metre of one are counted. Four more, counted everywhere: a face steeper than walkable drawn as ground (magenta: grass up a
face, a bay in its foot), a steep face its texture's blend takes from above at a corner (yellow: smeared down the face), gentle
ground (under 40 degrees) drawn as rock (cyan: rock spilt onto the flat), and walkable ground of 40 to 50 degrees above a steep
face within 1.25 m of a repainted foot (white: grass up a wall, a tooth the foot's paint shows; without feet.txt, anywhere).

Usage: scripts/faces-map.py EXPORT OUT.svg [--box X0,Y0,X1,Y1] [--scale PX] [--feet FILE]
  EXPORT   an export's folder made with LS_DUMP=1 (each tile's *.mdl.txt), as the game gets it (LS_FULL_GROUND=1 adds every face
           of the grid, before the ground is simplified)
  --box    the part of the area to draw, in metres (default: the whole area)
  --scale  pixels a metre (default 40)
Prints the spikes, and writes OUT.svg (and OUT.png beside it when ImageMagick's convert is on the PATH)."""

import argparse
import math
import re
import shutil
import subprocess
import sys
from pathlib import Path

TILE = 10.0
# (a sliver the size of a cut's piece is no tooth: half a square of the 0.5 m mesh is 0.125 m²)
MIN_SPIKE = 0.01
COLOURS = {"ground": "#6f9440", "rock": "#7a5a44", "blended": "#d08a3a", "other": "#808080"}
WALKABLE_NZ = 0.64  # the export's walkable limit: a face's unit normal's up part
REACH = 1.25  # foot_cut.rs REACH: how far from a repainted foot its paint and cut reach
GENTLE_NZ = 0.766  # soft.rs FOOT_GENTLE_NZ: gentler than this is no slope a foot's rock may reach onto


def kind(node):
    if node.endswith("_gnd"):
        return "ground"
    if node.endswith("_rckb"):
        return "blended"
    if re.search(r"_rck\d+$", node):
        return "rock"
    return "other"


def read_tile(path, tx, ty):
    """The tile's trimesh faces, in area coordinates: (kind, [(x, y, z)] * 3, the up part of its corners' blend normals)."""
    faces, node, verts, blend, lines = [], None, [], [], path.read_text().splitlines()
    i = 0
    while i < len(lines):
        parts = lines[i].split()
        if parts[:2] == ["node", "trimesh"]:
            node, verts, blend = parts[2], [], []
        elif node and parts[:1] == ["verts"]:
            n = int(parts[1])
            verts = [tuple(map(float, lines[i + 1 + k].split()[:3])) for k in range(n)]
            i += n
        elif node and parts[:1] == ["tverts2"]:
            # (a blend normal's x and y, each plus 2: mdl.rs blend_uv)
            n = int(parts[1])
            for k in range(n):
                u, v = (float(c) - 2.0 for c in lines[i + 1 + k].split()[:2])
                blend.append(math.sqrt(max(0.0, 1.0 - u * u - v * v)))
            i += n
        elif node and parts[:1] == ["faces"]:
            n = int(parts[1])
            ox, oy = tx * TILE + TILE / 2, ty * TILE + TILE / 2
            for k in range(n):
                f = list(map(int, lines[i + 1 + k].split()))
                up = [blend[t] for t in f[4:7]] if blend else []
                faces.append((kind(node), [(verts[j][0] + ox, verts[j][1] + oy, verts[j][2]) for j in f[:3]], up))
            i += n
        elif parts[:1] == ["endnode"]:
            node = None
        i += 1
    return faces


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("export")
    ap.add_argument("out")
    ap.add_argument("--box")
    ap.add_argument("--scale", type=float, default=40.0)
    ap.add_argument("--feet")
    a = ap.parse_args()
    export = Path(a.export)
    faces = []
    for p in sorted(export.glob("*.mdl.txt")):
        m = re.search(r"_(\d{2})(\d{2})\.mdl\.txt$", p.name)
        if m:
            faces += read_tile(p, int(m.group(1)), int(m.group(2)))
    if not faces:
        sys.exit(f"faces-map: no tile models in {export} (export with LS_DUMP=1)")
    feet_file = Path(a.feet) if a.feet else export / "feet.txt"
    feet = [tuple(map(float, l.split()[:2])) for l in feet_file.read_text().splitlines() if l.strip()] if feet_file.exists() else []
    xs = [v[0] for _, f, _ in faces for v in f]
    ys = [v[1] for _, f, _ in faces for v in f]
    x0, y0, x1, y1 = map(float, a.box.split(",")) if a.box else (min(xs), min(ys), max(xs), max(ys))

    # The edge between walkable and steep: each face side by the faces on it (sides keyed by their ends, to the millimetre).
    key = lambda v: (round(v[0] * 1000), round(v[1] * 1000))
    sides = {}
    for n, (k, f, _) in enumerate(faces):
        for s in range(3):
            e = tuple(sorted((key(f[s]), key(f[(s + 1) % 3]))))
            sides.setdefault(e, []).append(n)
    steep = lambda k: k in ("rock", "blended")
    spikes = []
    for n, (k, f, _) in enumerate(faces):
        if k == "other":
            continue
        across = 0
        for s in range(3):
            e = tuple(sorted((key(f[s]), key(f[(s + 1) % 3]))))
            across += any(faces[o][0] != "other" and steep(faces[o][0]) != steep(k) for o in sides[e] if o != n)
        p0, p1, p2 = f
        size = abs((p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1])) / 2
        if across >= 2 and size >= MIN_SPIKE:
            spikes.append(n)
    if feet:
        cell = {}
        for fx, fy in feet:
            cell.setdefault((math.floor(fx), math.floor(fy)), []).append((fx, fy))

        def near(n, reach=1.0):
            cx = sum(v[0] for v in faces[n][1]) / 3
            cy = sum(v[1] for v in faces[n][1]) / 3
            return any(
                (fx - cx) ** 2 + (fy - cy) ** 2 <= reach * reach
                for i in (-2, -1, 0, 1, 2)
                for j in (-2, -1, 0, 1, 2)
                for fx, fy in cell.get((math.floor(cx) + i, math.floor(cy) + j), [])
            )

        spikes = [n for n in spikes if near(n)]

    def nz(f):
        a, b, c = f
        u, v = [b[d] - a[d] for d in range(3)], [c[d] - a[d] for d in range(3)]
        n = (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0])
        return abs(n[2]) / max(math.hypot(*n), 1e-12)

    lost = [n for n, (k, f, _) in enumerate(faces) if k == "ground" and nz(f) < WALKABLE_NZ - 1e-3]
    smear = [n for n, (k, f, up) in enumerate(faces) if steep(k) and nz(f) < WALKABLE_NZ - 1e-3 and any(u >= WALKABLE_NZ for u in up)]
    apron = [n for n, (k, f, _) in enumerate(faces) if steep(k) and nz(f) >= GENTLE_NZ]
    middle_z = lambda f: sum(v[2] for v in f) / 3
    wall_grass = [
        n
        for n, (k, f, _) in enumerate(faces)
        if k == "ground"
        and WALKABLE_NZ <= nz(f) < GENTLE_NZ
        and (not feet or near(n, REACH))
        and any(
            steep(faces[o][0]) and middle_z(faces[o][1]) < middle_z(f) - 0.05
            for s in range(3)
            for o in sides[tuple(sorted((key(f[s]), key(f[(s + 1) % 3]))))]
            if o != n
        )
    ]

    def size(f):
        p0, p1, p2 = f
        return abs((p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1])) / 2

    inside = lambda f: any(x0 <= v[0] <= x1 and y0 <= v[1] <= y1 for v in f)
    sc = a.scale
    px = lambda v: f"{(v[0] - x0) * sc:.1f},{(y1 - v[1]) * sc:.1f}"
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{(x1 - x0) * sc:.0f}" height="{(y1 - y0) * sc:.0f}">',
        '<rect width="100%" height="100%" fill="#202020"/>',
    ]
    for k, f, _ in faces:
        if inside(f):
            out.append(f'<polygon points="{" ".join(px(v) for v in f)}" fill="{COLOURS[k]}" stroke="#000000" stroke-opacity="0.2" stroke-width="0.5"/>')
    for n in spikes:
        if inside(faces[n][1]):
            out.append(f'<polygon points="{" ".join(px(v) for v in faces[n][1])}" fill="#ff2020" fill-opacity="0.7"/>')
    for marked, colour in ((lost, "#e040e0"), (smear, "#f0e020"), (apron, "#40d0d0"), (wall_grass, "#ffffff")):
        for n in marked:
            if inside(faces[n][1]):
                out.append(f'<polygon points="{" ".join(px(v) for v in faces[n][1])}" fill="{colour}" fill-opacity="0.85"/>')
    for fx, fy in feet:
        if x0 <= fx <= x1 and y0 <= fy <= y1:
            out.append(f'<circle cx="{(fx - x0) * sc:.1f}" cy="{(y1 - fy) * sc:.1f}" r="{max(2.0, sc / 16):.1f}" fill="#3070ff"/>')
    out.append("</svg>")
    Path(a.out).write_text("\n".join(out) + "\n")
    shown = [n for n in spikes if inside(faces[n][1])]
    where = "within a metre of a foot" if feet else "anywhere"
    print(f"faces-map: {len(spikes)} spike(s) {where}, {len(shown)} in the box; {a.out}")
    lost_in = [n for n in lost if inside(faces[n][1])]
    smear_in = [n for n in smear if inside(faces[n][1])]
    apron_in = [n for n in apron if inside(faces[n][1])]
    wall_grass_in = [n for n in wall_grass if inside(faces[n][1])]
    print(
        f"faces-map: {len(lost)} steep face(s) drawn as ground, {len(lost_in)} in the box; "
        f"{len(smear)} steep face(s) textured from above at a corner, {len(smear_in)} in the box; "
        f"{sum(size(faces[n][1]) for n in apron):.1f} m² of gentle ground drawn as rock, "
        f"{sum(size(faces[n][1]) for n in apron_in):.1f} m² in the box; "
        f"{len(wall_grass)} face(s) of grass up a wall by a repainted foot, {len(wall_grass_in)} in the box"
    )
    for label, marked in (("steep as ground", lost_in), ("smeared", smear_in), ("grass up a wall", wall_grass_in)):
        for n in marked[:10]:
            cx = sum(v[0] for v in faces[n][1]) / 3
            cy = sum(v[1] for v in faces[n][1]) / 3
            print(f"  {label} at ({cx:.2f}, {cy:.2f})")
    for n in shown[:40]:
        cx = sum(v[0] for v in faces[n][1]) / 3
        cy = sum(v[1] for v in faces[n][1]) / 3
        print(f"  spike {faces[n][0]} at ({cx:.2f}, {cy:.2f})")
    if len(out) > 30000:
        print("faces-map: too many faces for a PNG; give a --box")
    elif shutil.which("convert"):
        subprocess.run(["convert", a.out, str(Path(a.out).with_suffix(".png"))], check=False)


if __name__ == "__main__":
    main()
