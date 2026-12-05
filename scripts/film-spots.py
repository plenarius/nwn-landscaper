#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The spots film-compare.sh films, one a still: each of a spot's N angles on its own, the camera stepped back along its view line
# until nothing within CLEAR metres of it blocks it (the ground, or the area's objects: a tree's crown, its trunk), nor the ground
# or a trunk its view of the pivot, and the pivot off a trunk; forward instead when the hill behind it is in the way; in a wood
# with no clear place, the clearest within MOST metres.
#
# The camera as nwn-director puts it (its camera log measured it, plenarius/nwn-director#35 and #36): the pivot is the spot, or,
# off the walkmesh (a cliff), the first walkable point on rings of 1 to 5 m round it, every 30 degrees from east (dir_load's
# Dir_Ground), PIVOT m above the ground; the eye SPOT_DIST m from it, looking the still's way, SPOT_PITCH degrees from straight
# down. The client didn't pull the eye in at any still measured. Walkable comes from the export's tile walkmeshes (--hak-dir).
#
# Usage: scripts/film-spots.py [--sizes PLACEABLES.json] [--hak-dir DIR] AREA.json N SPOT...
#   SPOT as nwn-director's --spot; prints one a still, a line each. PLACEABLES.json: `nwn-bake placeables`, each object's size
#   by its appearance (without it, every object a large tree's). DIR: the export's hak folder (without it, every spot walkable).
# scripts/film-spots.py --check [--sizes PLACEABLES.json] [--hak-dir DIR] AREA.json SPOTS.txt STILLS
#   Compares each still's camera log (STILLS/*.camera.json, nwn-director) with the camera modelled for its line of SPOTS.txt;
#   exits 1 when a pivot or eye is TOLERANCE m or more off, or a log is missing. Also says how clear the real camera was.
import base64
import glob
import json
import math
import os
import struct
import sys

SPOT_DIST, SPOT_PITCH = 9.0, 68.0  # nwn-director's dir_load.nss DIRECTOR_SPOT_DIST and _PITCH
PIVOT = 1.0  # dir_load.nss DIRECTOR_PIVOT_HEIGHT: the pivot's height above the ground
TOLERANCE = 0.3  # metres the real pivot or eye may be off the model's
CLEAR = 1.5  # metres round the camera kept clear
STEP, MOST = 0.5, 8.0  # how far back each try steps, and at most
# A tree (taller than TREE_TALL m, its trunk a fraction of its width) as two standing cylinders: its trunk (the walkmesh's
# footprint) up its height, and its crown, CROWN of its width, from CROWN_FROM of its height up: the leaves are sparse at the
# bounds' edge, and a box round them would leave no place clear in a wood. Anything else a cylinder round its bounds.
TREE_TALL, CROWN, CROWN_FROM = 4.0, 0.7, 0.35
LARGE_TREE = {"size": [9.4, 9.6, 20.6], "walkmesh": {"footprint": [[-0.9, -0.9], [0.9, 0.9]]}}
# surfacemat.2da's walkable rows (Walk 1), the base game's.
WALKABLE = {1, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14, 18, 19, 20, 21, 22}
WOK = 2016  # the walkmesh resource type


def hak_files(path):
    """{name.ext: bytes} of an ERF V1.0 (a .hak): the tileset (.set) and walkmeshes (.wok) only."""
    data = open(path, "rb").read()
    if data[4:8] != b"V1.0":
        return {}
    count, keys, res = struct.unpack_from("<I", data, 0x10)[0], *struct.unpack_from("<II", data, 0x18)
    files = {}
    for i in range(count):
        name = data[keys + 24 * i:keys + 24 * i + 16].rstrip(b"\0").decode("ascii", "replace").lower()
        kind = struct.unpack_from("<H", data, keys + 24 * i + 20)[0]
        ext = {WOK: "wok", 2013: "set"}.get(kind)
        if ext:
            off, size = struct.unpack_from("<II", data, res + 8 * i)
            files[f"{name}.{ext}"] = data[off:off + size]
    return files


def walkmesh(hak_dir):
    """walkable(x, y) by the export's tile walkmeshes (each tile <set>_<i><j>, unturned, as the Landscaper exports them), as
    dir_load's Dir_Walkable sees it; None without a tileset in DIR."""
    files = {}
    for hak in sorted(glob.glob(os.path.join(hak_dir, "*.hak"))):
        files.update(hak_files(hak))
    sets = [n[:-4] for n in files if n.endswith(".set")]
    if not sets:
        return None
    prefix, tiles = sets[0], {}

    def faces(i, j):
        if (i, j) not in tiles:
            text = files.get(f"{prefix}_{i:02d}{j:02d}.wok", b"").decode("ascii", "replace").split("\n")
            verts, tris, k = [], [], 0
            while k < len(text):
                p = text[k].split()
                if p[:1] == ["verts"]:
                    verts = [tuple(map(float, text[k + 1 + n].split()[:2])) for n in range(int(p[1]))]
                    k += int(p[1])
                elif p[:1] == ["faces"]:
                    tris = [tuple(map(int, text[k + 1 + n].split())) for n in range(int(p[1]))]
                    k += int(p[1])
                k += 1
            tiles[(i, j)] = [(verts[t[0]], verts[t[1]], verts[t[2]], t[-1]) for t in tris]
        return tiles[(i, j)]

    def walkable(x, y):
        # (a point on the edge between a walkable face and another is walkable: the server took one so, at 19.5,65.5 of a test
        # area, a ring point of dir_load's search)
        i, j = int(x // 10), int(y // 10)
        lx, ly = x - (i * 10 + 5), y - (j * 10 + 5)
        for a, b, c, mat in faces(i, j):
            d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1])
            if abs(d) < 1e-12 or mat not in WALKABLE:
                continue
            u = ((b[1] - c[1]) * (lx - c[0]) + (c[0] - b[0]) * (ly - c[1])) / d
            v = ((c[1] - a[1]) * (lx - c[0]) + (a[0] - c[0]) * (ly - c[1])) / d
            if min(u, v, 1 - u - v) >= -1e-4:
                return True
        return False

    return walkable


def dir_ground(walkable, x, y):
    """Where dir_load's Dir_Ground puts a spot (x, y): there if walkable, else the first walkable point on rings of 1 to 5 m round
    it, every 30 degrees from east; there anyway if none is."""
    if walkable is None or walkable(x, y):
        return x, y
    for r in (1.0, 2.0, 3.0, 4.0, 5.0):
        for a in range(0, 360, 30):
            px, py = x + r * math.cos(math.radians(a)), y + r * math.sin(math.radians(a))
            if walkable(px, py):
                return px, py
    return x, y


class Area:
    def __init__(self, path, sizes, walkable):
        area = json.load(open(path))
        self.name, self.walkable = area["name"], walkable
        side = area["tiles"] * 16 + 1
        self.spacing = area["tiles"] * 10.0 / (side - 1)
        raw = base64.b64decode(area["heights"])
        self.heights = struct.unpack(f"<{len(raw) // 4}f", raw)
        self.cols, self.side = len(self.heights) // side, side
        self.shapes, self.trunks = [], []
        for o in area.get("objects", []):
            s, z = o.get("scale", 1.0), o.get("z", self.ground(o["x"], o["y"]))
            r = sizes.get(o.get("appearance"), LARGE_TREE)
            w, h = max(r["size"][0], r["size"][1]) / 2 * s, r["size"][2] * s
            foot = (r.get("walkmesh") or {}).get("footprint")
            trunk = max(map(abs, foot[0] + foot[1])) * s if foot else 0.0
            if h > TREE_TALL and 0 < trunk < w / 2:
                self.shapes += [(o["x"], o["y"], trunk, z, z + h), (o["x"], o["y"], CROWN * w, z + CROWN_FROM * h, z + h)]
                self.trunks.append((o["x"], o["y"], trunk))
            else:
                self.shapes.append((o["x"], o["y"], w, z, z + h))

    def ground(self, x, y):
        fx = min(max(x / self.spacing, 0.0), self.cols - 1.001)
        fy = min(max(y / self.spacing, 0.0), self.side - 1.001)
        i, j = int(fx), int(fy)
        tx, ty = fx - i, fy - j
        h = lambda a, b: self.heights[b * self.cols + a]
        return (1 - ty) * ((1 - tx) * h(i, j) + tx * h(i + 1, j)) + ty * ((1 - tx) * h(i, j + 1) + tx * h(i + 1, j + 1))

    def camera(self, sx, sy, f):
        """(pivot, eye) of a still at spot (sx, sy) looking f degrees, as nwn-director puts them."""
        px, py = dir_ground(self.walkable, sx, sy)
        pivot = (px, py, self.ground(px, py) + PIVOT)
        back, up = SPOT_DIST * math.sin(math.radians(SPOT_PITCH)), SPOT_DIST * math.cos(math.radians(SPOT_PITCH))
        ux, uy = math.cos(math.radians(f)), math.sin(math.radians(f))
        return pivot, (px - ux * back, py - uy * back, pivot[2] + up)

    def clearance(self, cx, cy, cz):
        # (how far the camera is from the nearest object, and from the ground within CLEAR of it)
        near = CLEAR
        for ox, oy, r, lo, hi in self.shapes:
            near = min(near, math.hypot(max(0.0, math.hypot(cx - ox, cy - oy) - r), max(0.0, lo - cz, cz - hi)))
        for dy in (-1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5):
            for dx in (-1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5):
                gap = cz - self.ground(cx + dx, cy + dy)
                near = min(near, math.hypot(dx, dy, max(gap, 0.0)) if gap < CLEAR else near)
        return near

    def blocked(self, eye, pivot):
        # (what most blocks the line from the camera to the pivot, short of it: how far the ground rises over it, in metres, or
        # "a trunk"; None when nothing does)
        steps = int(math.dist(eye, pivot) / 0.25)
        worst = None
        for k in range(1, steps - 3):
            t = k / steps
            x, y, z = (e + (p - e) * t for e, p in zip(eye, pivot))
            if any(math.hypot(x - ox, y - oy) < r for ox, oy, r in self.trunks):
                return "a trunk"
            over = self.ground(x, y) - (z - 0.3)
            if over > 0 and (worst is None or over > worst):
                worst = over
        return None if worst is None else f"the ground, {worst:.1f} m over the line"

    def in_trunk(self, x, y):
        return any(math.hypot(x - ox, y - oy) < r + 0.5 for ox, oy, r in self.trunks)

    def score(self, pivot, eye):
        """How clear a camera is: its clearance, less CLEAR if its view is blocked, far below when the pivot is in a trunk."""
        if self.in_trunk(pivot[0], pivot[1]):
            return -CLEAR - 1.0
        return self.clearance(*eye) - (0.0 if self.blocked(eye, pivot) is None else CLEAR)

    def place(self, x, y, f):
        """The spot a still looking f degrees from (x, y) is filmed at, and how clear its camera is (None: not clear)."""
        ux, uy = math.cos(math.radians(f)), math.sin(math.radians(f))
        # (back first; then forward, for a camera in the hill behind it)
        tries = [k * STEP for k in range(int(MOST / STEP) + 1)] + [-k * STEP for k in range(1, int(MOST / STEP) + 1)]
        best = (-CLEAR - 1.0, 0.0, 0.0)
        for moved in tries:
            c = self.score(*self.camera(x - ux * moved, y - uy * moved, f))
            if c >= CLEAR:
                return x - ux * moved, y - uy * moved, None
            best = max(best, (c, -abs(moved), moved))
        moved = best[2]
        return x - ux * moved, y - uy * moved, moved


def shot_names(area, spots):
    """nwn-director's names for the spots' shots (spot_shot and unique_name), in order."""
    names = []
    for s in spots:
        x, y = map(float, s.split("@", 1)[1].split("/")[0].split(","))
        name, n = f"{area}-{round(x)}-{round(y)}", 2
        base = name
        while name in names:
            name, n = f"{base}-{n}", n + 1
        names.append(name)
    return names


def check(area, spots, stills):
    """Each still's camera log against the model; returns the number of stills off it or without a log."""
    bad = 0
    for spot, name in zip(spots, shot_names(area.name, spots)):
        where, _, facing = spot.split("@", 1)[1].partition("/")
        if "," not in where:
            print(f"film-spots: {name}: an object by tag, not modelled")
            continue
        sx, sy = map(float, where.split(","))
        pivot, eye = area.camera(sx, sy, float(facing or 0))
        path = os.path.join(stills, f"{name}-00.camera.json")
        try:
            log = json.load(open(path))
            real_eye, real_pivot = log["client"]["eye"], log["derived"]["pivot"]
        except (OSError, ValueError, KeyError, TypeError) as e:
            print(f"film-spots: {name}: no camera log to check ({path}: {e})")
            bad += 1
            continue
        dp, de = math.dist(pivot, real_pivot), math.dist(eye, real_eye)
        clear = area.clearance(*real_eye)
        view = area.blocked(real_eye, real_pivot)
        state = "clear" if clear >= CLEAR and view is None else \
            f"NOT CLEAR: the eye {clear:.1f} m from the ground or an object" + (f", its view blocked by {view}" if view else "")
        fmt = lambda v: ",".join(f"{c:.2f}" for c in v)
        off = dp >= TOLERANCE or de >= TOLERANCE
        print(f"film-spots: {name}: pivot {fmt(real_pivot)} (model {dp:.2f} m off), eye {fmt(real_eye)} "
              f"(model {de:.2f} m off){'  OFF THE MODEL' if off else ''}; {state}")
        bad += off
    return bad


def main():
    args = sys.argv[1:]
    checking = args[:1] == ["--check"]
    args = args[1:] if checking else args
    sizes, walkable = {}, None
    while args[:1] in (["--sizes"], ["--hak-dir"]):
        if args[0] == "--sizes":
            sizes = {r["row"]: r for r in json.load(open(args[1])) if r.get("size")}
        else:
            walkable = walkmesh(args[1])
            if walkable is None:
                print(f"film-spots: no tileset in {args[1]}: every spot taken as walkable", file=sys.stderr)
        args = args[2:]
    area = Area(args[0], sizes, walkable)
    if checking:
        spots = [s for s in open(args[1]).read().split() if s]
        bad = check(area, spots, args[2])
        if bad:
            print(f"film-spots: {bad} of {len(spots)} stills off the model by {TOLERANCE} m or more, or not logged", file=sys.stderr)
        sys.exit(1 if bad else 0)
    n, spots = int(args[1]), args[2:]
    for spot in spots:
        name, _, rest = spot.partition("@")
        where, _, facing = rest.partition("/")
        f0 = float(facing) if facing else 0.0
        if "," not in where:
            # (an object by its tag: where it stands is in the module, not here, so its angles are filmed as they are)
            print("\n".join(f"{name}@{where}/{(f0 + 360.0 * k / n) % 360.0:.0f}" for k in range(n)))
            continue
        x, y = map(float, where.split(","))
        for k in range(n):
            f = (f0 + 360.0 * k / n) % 360.0
            px, py, moved = area.place(x, y, f)
            if moved is not None:
                way = "back" if moved >= 0 else "forward"
                print(f"film-spots: {spot} at {f:.0f} degrees: nothing clear within {MOST:.0f} m; the clearest, {abs(moved):.1f} m {way}",
                      file=sys.stderr)
            print(f"{name}@{px:.2f},{py:.2f}/{f:.0f}")


if __name__ == "__main__":
    main()
