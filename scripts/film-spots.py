#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The spots film-compare.sh films, one a still: each of a spot's N angles on its own, the camera stepped back along its view line
# until nothing within CLEAR metres of it blocks it (the ground, or the area's objects: a tree's crown, its trunk), nor the ground
# or a trunk its view of the spot, and the spot off a trunk; forward instead when the hill behind it is in the way; in a wood
# with no clear place, the clearest within MOST metres. nwn-director's spot camera looks the spot's way from SPOT_DIST metres
# back, tilted SPOT_PITCH degrees from straight down, at the spot's height plus EYE; a still from inside a hill or a tree shows
# nothing.
#
# Usage: scripts/film-spots.py [--sizes PLACEABLES.json] AREA.json N SPOT...
#   SPOT as nwn-director's --spot; prints one a still, a line each. PLACEABLES.json: `nwn-bake placeables`, each object's size
#   by its appearance (without it, every object a large tree's).
import base64
import json
import math
import struct
import sys

SPOT_DIST, SPOT_PITCH, EYE = 9.0, 68.0, 1.6  # nwn-director's dir_load.nss DIRECTOR_SPOT_DIST and _PITCH; the walker's eyes, about
CLEAR = 1.5  # metres round the camera kept clear
STEP, MOST = 0.5, 8.0  # how far back each try steps, and at most
# A tree (taller than TREE_TALL m, its trunk a fraction of its width) as two standing cylinders: its trunk (the walkmesh's
# footprint) up its height, and its crown, CROWN of its width, from CROWN_FROM of its height up: the leaves are sparse at the
# bounds' edge, and a box round them would leave no place clear in a wood. Anything else a cylinder round its bounds.
TREE_TALL, CROWN, CROWN_FROM = 4.0, 0.7, 0.35
LARGE_TREE = {"size": [9.4, 9.6, 20.6], "walkmesh": {"footprint": [[-0.9, -0.9], [0.9, 0.9]]}}


def main():
    args = sys.argv[1:]
    sizes = {}
    if args[:1] == ["--sizes"]:
        sizes = {r["row"]: r for r in json.load(open(args[1])) if r.get("size")}
        args = args[2:]
    area, n, spots = json.load(open(args[0])), int(args[1]), args[2:]
    side = area["tiles"] * 16 + 1
    spacing = area["tiles"] * 10.0 / (side - 1)
    raw = base64.b64decode(area["heights"])
    heights = struct.unpack(f"<{len(raw) // 4}f", raw)
    cols = len(heights) // side

    def ground(x, y):
        fx = min(max(x / spacing, 0.0), cols - 1.001)
        fy = min(max(y / spacing, 0.0), side - 1.001)
        i, j = int(fx), int(fy)
        tx, ty = fx - i, fy - j
        h = lambda a, b: heights[b * cols + a]
        return (1 - ty) * ((1 - tx) * h(i, j) + tx * h(i + 1, j)) + ty * ((1 - tx) * h(i, j + 1) + tx * h(i + 1, j + 1))

    shapes, trunks = [], []
    for o in area.get("objects", []):
        s, z = o.get("scale", 1.0), o.get("z", ground(o["x"], o["y"]))
        r = sizes.get(o.get("appearance"), LARGE_TREE)
        w, h = max(r["size"][0], r["size"][1]) / 2 * s, r["size"][2] * s
        foot = (r.get("walkmesh") or {}).get("footprint")
        trunk = max(map(abs, foot[0] + foot[1])) * s if foot else 0.0
        if h > TREE_TALL and 0 < trunk < w / 2:
            shapes += [(o["x"], o["y"], trunk, z, z + h), (o["x"], o["y"], CROWN * w, z + CROWN_FROM * h, z + h)]
            trunks.append((o["x"], o["y"], trunk))
        else:
            shapes.append((o["x"], o["y"], w, z, z + h))

    def clearance(cx, cy, cz):
        # (how far the camera is from the nearest object, and from the ground within CLEAR of it)
        near = CLEAR
        for ox, oy, r, lo, hi in shapes:
            near = min(near, math.hypot(max(0.0, math.hypot(cx - ox, cy - oy) - r), max(0.0, lo - cz, cz - hi)))
        for dy in (-1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5):
            for dx in (-1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5):
                gap = cz - ground(cx + dx, cy + dy)
                near = min(near, math.hypot(dx, dy, max(gap, 0.0)) if gap < CLEAR else near)
        return near

    def sight(cx, cy, cz, tx, ty, tz):
        # (whether the line from the camera to the spot keeps above the ground and clear of the trunks, short of the spot)
        steps = int(math.hypot(tx - cx, ty - cy, tz - cz) / 0.25)
        for k in range(1, steps - 3):
            t = k / steps
            x, y, z = cx + (tx - cx) * t, cy + (ty - cy) * t, cz + (tz - cz) * t
            if ground(x, y) > z - 0.3 or any(math.hypot(x - ox, y - oy) < r for ox, oy, r in trunks):
                return False
        return True

    def in_trunk(x, y):
        return any(math.hypot(x - ox, y - oy) < r + 0.5 for ox, oy, r in trunks)

    back = SPOT_DIST * math.sin(math.radians(SPOT_PITCH))
    up = SPOT_DIST * math.cos(math.radians(SPOT_PITCH))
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
            ux, uy = math.cos(math.radians(f)), math.sin(math.radians(f))
            # (back first; then forward, for a camera in the hill behind it)
            tries = [k * STEP for k in range(int(MOST / STEP) + 1)] + [-k * STEP for k in range(1, int(MOST / STEP) + 1)]
            best = (-CLEAR - 1.0, 0.0, 0.0)
            for moved in tries:
                sx, sy = x - ux * moved, y - uy * moved
                tz = ground(sx, sy) + EYE
                cx, cy, cz = sx - ux * back, sy - uy * back, tz + up
                c = -CLEAR - 1.0 if in_trunk(sx, sy) else clearance(cx, cy, cz) - (0.0 if sight(cx, cy, cz, sx, sy, tz) else CLEAR)
                if c >= CLEAR:
                    break
                best = max(best, (c, -abs(moved), moved))
            else:
                moved = best[2]
                way = "back" if moved >= 0 else "forward"
                print(f"film-spots: {spot} at {f:.0f} degrees: nothing clear within {MOST:.0f} m; the clearest, {abs(moved):.1f} m {way}",
                      file=sys.stderr)
            print(f"{name}@{x - ux * moved:.2f},{y - uy * moved:.2f}/{f:.0f}")


if __name__ == "__main__":
    main()
