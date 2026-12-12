#!/usr/bin/env python3
# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
"""Makes the starter set's normal maps (docs/DESIGN-normal-maps.md, "The starter set"): run once by hand, the output checked in as
src/starter_normals/<id>_n.png, one repeat of the stock picture each. The game has none, so each is made from the picture:

- gravel: a height from the picture's brightness, band-passed at the size of a stone (the spike's method 1);
- laid stone: a height from the joints (method 2). The joints are thin lines darker (or, for pale mortar, lighter) than the
  stone around them; a stone's height is its distance from the nearest joint, capped, shaped as a flat top with rounded edges,
  plus a little of method 1 for the stone's own surface.

Heights are in pixels, so a pixel's normal is the true slope; the starter list's `relief` scales it per texture when the library
is made. Everything wraps at the picture's edges, so the normal map tiles as the picture does.

    XDG_DATA_HOME=<data> landscaper textures init       # a starter library to read the pictures from
    scripts/starter-normals.py <data>/landscaper/textures src/starter_normals [--preview DIR]

Needs numpy, Pillow and OpenCV (cv2).
"""

import argparse
import json
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

# Per texture: the method and its settings, at the picture's size of one repeat (px). `bands` are the blurs whose sum is the
# height (method 1); `amp` the height of one evened-out unit of brightness. `joint` is the joints' colour, `width` the widest
# joint, `cut` how far a line must stand out (in the picture's own spread of brightness), `speck` the smallest joint piece kept,
# `cap` the distance from a joint at which a stone stops rising, `depth` how high it rises, `detail` method 1's share on top.
TEXTURES = {
    "gravelPebbles": {"method": "bands", "bands": [1.2, 2.5, 5.0], "amp": 2.0},
    # (Muddy gravel is the same stock picture: the engine gives it this one.)
    "gravelGrey": {"method": "bands", "bands": [0.8, 1.6, 3.0], "amp": 1.2},
    "floorCobble": {"method": "joints", "joint": "dark", "width": 5, "cut": 0.7, "speck": 12, "cap": 6, "depth": 3.0, "detail": 0.4},
    "floorFlag": {"method": "joints", "joint": "dark", "width": 5, "cut": 0.9, "speck": 60, "cap": 10, "depth": 4.0, "detail": 0.5},
    "floorStone": {"method": "joints", "joint": "light", "width": 5, "cut": 0.8, "speck": 30, "cap": 10, "depth": 4.0, "detail": 0.5},
    # Its cracks are a web, not joints around slabs: the joints found are specks, so it takes method 1.
    "floorSlabs": {"method": "bands", "bands": [1.5, 3.0, 6.0], "amp": 2.5},
    "floorBrick": {"method": "joints", "joint": "dark", "width": 3, "cut": 0.5, "speck": 8, "cap": 3, "depth": 2.0, "detail": 0.1},
    "wallFieldstone": {"method": "joints", "joint": "light", "width": 7, "cut": 0.7, "speck": 20, "cap": 8, "depth": 4.0, "detail": 0.5},
    "wallField": {"method": "joints", "joint": "light", "width": 7, "cut": 0.7, "speck": 20, "cap": 8, "depth": 4.0, "detail": 0.5},
}


def wrapped(a: np.ndarray, pad: int, f):
    """`f` of `a` as if `a` repeated on every side (`pad` px of it are enough for `f` to see across an edge)."""
    big = cv2.copyMakeBorder(a, pad, pad, pad, pad, cv2.BORDER_WRAP)
    return f(big)[pad:-pad, pad:-pad]


def gauss(a: np.ndarray, sigma: float) -> np.ndarray:
    pad = int(np.ceil(sigma * 4)) + 1
    return wrapped(a.astype(np.float32), pad, lambda b: cv2.GaussianBlur(b, (0, 0), sigma))


def evened(lum: np.ndarray) -> np.ndarray:
    """Brightness without what is larger than an eighth of the picture (light, stains), in units of its local spread."""
    big = lum.shape[0] / 8
    hp = lum - gauss(lum, big)
    return hp / (np.sqrt(gauss(hp * hp, big)) + 1e-3)


def bands(lum: np.ndarray, sigmas: list[float]) -> np.ndarray:
    """Method 1: a dark stone and a pale one bulge alike, glints don't spike, and mostly the stone-wide bands count."""
    hp = np.tanh(evened(lum) / 1.5)
    weights = np.array([1.0 / (k + 1) for k in range(len(sigmas))])[::-1]
    return sum(w * gauss(hp, s) for w, s in zip(weights, sigmas)) / weights.sum()


def joints(lum: np.ndarray, t: dict) -> tuple[np.ndarray, np.ndarray]:
    """Method 2: the joint lines (a mask) and each pixel's height from them, in px."""
    z = evened(gauss(lum, 0.7))
    if t["joint"] == "light":
        z = -z
    k = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (t["width"], t["width"]))
    pad = t["width"] + 2
    # How much darker a pixel is than the stone on both sides of it: a thin dark line stands out, a dark stain does not.
    line = wrapped(z, pad, lambda b: cv2.morphologyEx(b, cv2.MORPH_BLACKHAT, k))
    mask = (line > t["cut"]).astype(np.uint8)
    pad = max(lum.shape) // 4
    big = cv2.copyMakeBorder(mask, pad, pad, pad, pad, cv2.BORDER_WRAP)
    n, labels, stats, _ = cv2.connectedComponentsWithStats(big, connectivity=8)
    keep = np.zeros(n, np.uint8)
    keep[1:] = stats[1:, cv2.CC_STAT_AREA] >= t["speck"]
    big = keep[labels]
    dist = cv2.distanceTransform((1 - big).astype(np.uint8), cv2.DIST_L2, 5)[pad:-pad, pad:-pad]
    s = np.minimum(dist / t["cap"], 1.0)
    height = t["depth"] * np.sqrt(1 - (1 - s) ** 2)  # a quarter circle: a rounded edge, then flat
    return big[pad:-pad, pad:-pad], gauss(height, 0.8)


def normal_of(height: np.ndarray) -> np.ndarray:
    """Unit normals of a height in px, OpenGL's way: x to the picture's right, y to its top as displayed, z out of it."""
    dx = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) / 2
    drow = (np.roll(height, -1, 0) - np.roll(height, 1, 0)) / 2
    n = np.stack([-dx, drow, np.ones_like(height)], -1)  # up the picture is down its rows
    return n / np.linalg.norm(n, axis=-1, keepdims=True)


def lit(rgb: np.ndarray, n: np.ndarray, sun: tuple[float, float, float]) -> np.ndarray:
    """The picture lit by `sun` (x right, y up, z out), keeping the flat picture's brightness."""
    sun = np.array(sun) / np.linalg.norm(sun)
    shade = 0.35 + 0.65 * np.clip(n @ sun, 0, 1)
    return np.clip(rgb * shade[..., None] / (0.35 + 0.65 * sun[2]), 0, 1)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("library", type=Path, help="a starter library's textures folder (catalog.json and the pictures)")
    p.add_argument("out", type=Path, help="where the normal maps go (src/starter_normals)")
    p.add_argument("--preview", type=Path, help="also write each picture lit from a low western sun, and the joints found")
    p.add_argument("ids", nargs="*", help="only these")
    a = p.parse_args()
    catalog = {e["id"]: e for e in json.loads((a.library / "catalog.json").read_text())["textures"]}
    a.out.mkdir(parents=True, exist_ok=True)
    for tid, t in TEXTURES.items():
        if a.ids and tid not in a.ids:
            continue
        e = catalog[tid]
        rgb = np.asarray(Image.open(a.library / e["render"]).convert("RGB"), dtype=np.float32) / 255
        r = int(e.get("repeats", 1))
        rgb = rgb[: rgb.shape[0] // r, : rgb.shape[1] // r]  # one repeat
        lum = rgb @ np.array([0.299, 0.587, 0.114], np.float32)
        if t["method"] == "bands":
            mask, height = None, t["amp"] * bands(lum, t["bands"])
        else:
            mask, height = joints(lum, t)
            height = height + t["detail"] * bands(lum, [1.0, 2.0])
        n = normal_of(height.astype(np.float64))
        Image.fromarray(np.round((n * 0.5 + 0.5) * 255).astype(np.uint8)).save(a.out / f"{tid}_n.png", optimize=True)
        slope = np.hypot(n[..., 0], n[..., 1]) / n[..., 2]
        print(f"{tid}: {rgb.shape[1]} px, mean facing {n[..., 2].mean():.3f}, slope p50 {np.median(slope):.2f} p95 {np.percentile(slope, 95):.2f}")
        if a.preview:
            a.preview.mkdir(parents=True, exist_ok=True)
            row = [rgb, lit(rgb, n, (-1, 0, 0.45)), lit(rgb, n, (0, -1, 0.45))]
            if mask is not None:
                row.append(np.repeat(mask[..., None].astype(np.float32), 3, -1))
            img = np.concatenate(row, 1)
            Image.fromarray((img * 255).astype(np.uint8)).save(a.preview / f"{tid}.png")


if __name__ == "__main__":
    main()
