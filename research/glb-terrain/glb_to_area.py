# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
"""GLB terrain diorama -> a Landscaper area file (the editor's own format, as File > Download area saves it), plus the features
the editor's own tools should draw (roads, the river) as JSON for apply_features.mjs.

Spike, not the feature: see research/glb-terrain/README.md.

    python glb_to_area.py MODEL.glb OUT_DIR --tiles 16 [--exaggerate 1.0] [--margin 0.01] [--paint semantic|nearest]
"""

import argparse
import warnings

warnings.filterwarnings("ignore", category=FutureWarning)
import base64
import json
import os
import secrets
import sys

import numpy as np
from PIL import Image
from scipy import ndimage as ndi
from skimage.morphology import disk, remove_small_objects, skeletonize

sys.path.insert(0, os.path.dirname(__file__))
import glb_ground  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
PER_TILE = 16
SPACING = 0.625
SUPER = 4  # hi-res samples per area sample, each way

# The semantic classes, and the library texture each is painted with (semantic paint).
CLASSES = ["grass", "grassDark", "rock", "road", "water", "tree", "building", "earth"]
CLASS_TEXTURE = {
    "grass": "grassBright",
    "grassDark": "grassMeadow",
    "rock": "rockGrey",
    "road": "gravelPebbles",
    "water": "gravelPebbles",
    "tree": "grassForest",
    "building": "dirt",
    "earth": "dirt",
}
CLASS_COLOUR = {  # for the class map picture
    "grass": (90, 160, 60),
    "grassDark": (50, 110, 40),
    "rock": (150, 150, 150),
    "road": (220, 180, 120),
    "water": (60, 120, 230),
    "tree": (20, 70, 20),
    "building": (220, 60, 60),
    "earth": (140, 100, 60),
}
# Ground textures nearest-colour may pick from (not floors and walls).
NEAREST_CATEGORIES = {"Grass", "Earth", "Sand", "Rock", "Snow"}
TREES = [
    ("tnp_tree_t11", 555),
    ("tnp_tree_t12", 556),
    ("tnp_tree_t21", 558),
    ("tnp_tree_t22", 559),
    ("tnp_tree_t31", 561),
    ("tnp_tree_t32", 562),
    ("tnp_tree_t41", 564),
]


def hsv(rgb):
    f = rgb.astype(float) / 255
    mx, mn = f.max(-1), f.min(-1)
    s = np.where(mx > 0, (mx - mn) / np.maximum(mx, 1e-9), 0)
    return f, s, mx


def fill_nan(a):
    bad = np.isnan(a)
    if not bad.any():
        return a
    idx = ndi.distance_transform_edt(bad, return_distances=False, return_indices=True)
    return a[tuple(idx)]


def library_means(tex_dir):
    lib = json.load(open(os.path.join(REPO, "src", "starter_textures.json")))["textures"]
    out = {}
    for t in lib:
        p = os.path.join(tex_dir, t["id"] + ".png")
        if t["category"] in NEAREST_CATEGORIES and os.path.exists(p):
            out[t["id"]] = np.asarray(Image.open(p).convert("RGB")).reshape(-1, 3).mean(0)
    return out


def classify(rgb, h_m, slope_deg, bump_m, step):
    """Each hi-res sample's class from its colour, the slope, how far it stands above the ground round it (trees, buildings) and
    how much its colour varies close by (a road's grey is even, rock's is not)."""
    f, s, v = hsv(rgb)
    r, g, b = f[..., 0], f[..., 1], f[..., 2]
    grey = s < 0.16
    lum = f.mean(-1)
    var = np.sqrt(np.maximum(ndi.uniform_filter(lum**2, 5) - ndi.uniform_filter(lum, 5) ** 2, 0))
    cls = np.full(rgb.shape[:2], CLASSES.index("grass"), np.uint8)
    green = (g > r) & (g > b + 0.08)
    cls[green & (v < 0.33)] = CLASSES.index("grassDark")
    cls[~green & (r > g) & (s > 0.18)] = CLASSES.index("earth")
    rock = grey & (var > 0.045) | (slope_deg > 40) & ~green
    cls[rock] = CLASSES.index("rock")
    road = (s < 0.2) & (var <= 0.05) & (slope_deg < 25) & (v > 0.28) & (v < 0.62)
    # Roads are strands: keep the grey that forms thin long shapes, not blobs of smooth rock.
    road = remove_small_objects(road, int(40 / step**2))
    cls[road] = CLASSES.index("road")
    white = (v > 0.62) & (s < 0.14)
    blue = (b > r + 0.06) & (b > g + 0.02) & (s > 0.12)
    # Standing water: a level, blue-green surface (a lake's mesh is its water's surface, not its bed).
    still = (b > r + 0.04) & (slope_deg < 2.0) & (s > 0.15)
    water = (white | blue & (bump_m < 0.3) | still) & (bump_m < 1.0)
    water = remove_small_objects(ndi.binary_closing(water, iterations=2), int(6 / step**2))
    cls[water] = CLASSES.index("water")
    # Meshy's ground is lumpy (bumps under a metre); trees stand taller and are a duller green than the grass.
    # (green over red: the gorge's shaded boulders are as tall and dark, but grey-olive)
    tree = (bump_m > 1.0) & ~grey & (lum < 0.42) & (s < 0.56) & (g > r + 0.02)
    tree = remove_small_objects(ndi.binary_closing(tree, iterations=1), int(1.5 / step**2))
    cls[tree] = CLASSES.index("tree")
    # Roofs: the blue-grey that stands up off the ground (a river's white water lies in it).
    building = blue & (bump_m > 0.3) | ~tree & ~green & (bump_m > 1.0) & (b > r + 0.01) & (s < 0.3)
    building = remove_small_objects(ndi.binary_opening(building, iterations=1), int(8 / step**2))
    cls[building] = CLASSES.index("building")
    return cls


def _bfs(sk, start):
    """Distances (in pixel steps) and parents over an 8-connected skeleton from start."""
    from collections import deque

    H, W = sk.shape
    dist = {start: 0}
    par = {start: None}
    q = deque([start])
    while q:
        p = q.popleft()
        for dy in (-1, 0, 1):
            for dx in (-1, 0, 1):
                n = (p[0] + dy, p[1] + dx)
                if (dy or dx) and 0 <= n[0] < H and 0 <= n[1] < W and sk[n] and n not in dist:
                    dist[n] = dist[p] + 1
                    par[n] = p
                    q.append(n)
    return dist, par


def longest_paths(mask, min_px, max_paths=40):
    """Centre lines of a mask: per piece, the longest path through its skeleton, then the longest of what is left, and so on
    (a road network's through roads first, then its branches)."""
    sk = skeletonize(mask)
    out = []
    while len(out) < max_paths:
        lbl, n = ndi.label(sk, np.ones((3, 3)))
        if n == 0:
            break
        sizes = ndi.sum(sk, lbl, range(1, n + 1))
        k = int(np.argmax(sizes)) + 1
        if sizes[k - 1] < min_px:
            break
        comp = lbl == k
        p0 = tuple(np.argwhere(comp)[0])
        d, _ = _bfs(comp, p0)
        a = max(d, key=d.get)
        d, par = _bfs(comp, a)
        b = max(d, key=d.get)
        path = []
        cur = b
        while cur is not None:
            path.append(cur)
            cur = par[cur]
        if len(path) >= min_px:
            out.append(path)
        cut = np.zeros_like(sk)
        for r, c in path:
            cut[r, c] = True
        cut = ndi.binary_dilation(cut, iterations=3)
        sk = sk & ~cut
        if len(path) < min_px:
            sk[comp] = False
    return out


def wet_steps(pts, h, step, every=3.0, drop=0.8):
    """A river down a slope as level reaches stepping down: the centre line resampled every `every` metres from its high end,
    cut into runs that fall at most `drop` metres, each with its water at the ground of its low end. Lowest first (each joins
    the one below it, which must be there already)."""
    seg = np.hypot(*np.diff(pts, axis=0).T)
    s = np.r_[0, np.cumsum(seg)]
    at = np.arange(0, s[-1], every)
    xs = np.interp(at, s, pts[:, 0])
    ys = np.interp(at, s, pts[:, 1])
    hs = np.array([h[int(round(y / step)), int(round(x / step))] for x, y in zip(xs, ys)])
    if hs[0] < hs[-1]:
        xs, ys, hs = xs[::-1], ys[::-1], hs[::-1]
    hs = np.minimum.accumulate(hs)  # water never climbs
    runs, start = [], 0
    for i in range(1, len(hs)):
        if hs[start] - hs[i] > drop or i == len(hs) - 1:
            runs.append((start, i))
            start = i
    out = []
    for a, b in runs:
        # (the lowest ground beside the run too: a bank lower than the water lets it out sideways)
        xa, ya = xs[a : b + 1], ys[a : b + 1]
        bank = min(
            float(h[int(round((y + oy) / step)) % h.shape[0], int(round((x + ox) / step)) % h.shape[1]])
            for x, y in zip(xa, ya)
            for ox, oy in ((-3, 0), (3, 0), (0, -3), (0, 3))
        )
        out.append({"level": round(min(float(hs[b]), bank) - 0.1, 2), "anchors": [{"x": round(float(xs[k]), 2), "y": round(float(ys[k]), 2)} for k in range(a, b + 1)]})
    return out[::-1]


def rdp(pts, eps):
    pts = np.asarray(pts, float)
    if len(pts) < 3:
        return pts
    a, b = pts[0], pts[-1]
    d = b - a
    n = np.hypot(*d)
    dist = np.abs(d[0] * (pts[:, 1] - a[1]) - d[1] * (pts[:, 0] - a[0])) / n if n > 0 else np.hypot(*(pts - a).T)
    i = int(np.argmax(dist))
    if dist[i] > eps:
        return np.vstack([rdp(pts[: i + 1], eps)[:-1], rdp(pts[i:], eps)])
    return np.vstack([a, b])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("glb")
    ap.add_argument("out")
    ap.add_argument("--tiles", type=int, default=16)
    ap.add_argument("--name", default="glbarea")
    ap.add_argument("--exaggerate", type=float, default=1.0)
    ap.add_argument("--margin", type=float, default=0.01, help="share of each side cut off (the diorama's rim)")
    ap.add_argument("--paint", choices=["semantic", "nearest", "cluster"], default="semantic")
    ap.add_argument("--clusters", type=int, default=8)
    ap.add_argument("--lake-depth", type=float, default=2.0)
    ap.add_argument("--textures", default=os.path.expanduser("~/.local/share/landscaper/textures"), help="the texture library (for the colours of nearest and cluster paint)")
    ap.add_argument("--trees", action="store_true", default=True)
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)

    N = args.tiles * PER_TILE + 1
    R = (N - 1) * SUPER + 1
    side = args.tiles * 10.0
    step = side / (R - 1)  # metres between hi-res samples

    tris, uvs, image = glb_ground.load(args.glb)
    pts = tris.reshape(-1, 3)
    # The footprint is the base's, not the whole mesh's: a tree or a roof may hang past the cut-away sides.
    zr = pts[:, 2].min(), pts[:, 2].max()
    base = pts[pts[:, 2] < zr[0] + 0.02 * (zr[1] - zr[0])]
    lo = np.r_[base[:, :2].min(0), zr[0]]
    hi = np.r_[base[:, :2].max(0), zr[1]]
    size = max(hi[0] - lo[0], hi[1] - lo[1])
    x0 = lo[0] + args.margin * size
    y0 = lo[1] + args.margin * size
    size_in = size * (1 - 2 * args.margin)
    h_u, rgb, nz, _ = glb_ground.top_surface(tris, uvs, image, x0, y0, size_in, R)
    holes = float(np.isnan(h_u).mean())
    mpu = side / size_in  # metres per model unit
    h_u = fill_nan(h_u)
    h_hi = (h_u - np.nanmin(h_u)) * mpu * args.exaggerate

    # Things standing on the ground (trees, buildings): what a ground-sized opening takes off.
    ground_hi = ndi.grey_opening(h_hi, footprint=disk(max(2, int(round(4.0 / step)))))
    ground_hi = ndi.gaussian_filter(ground_hi, 1.0)
    bump = h_hi - ground_hi
    gy, gx = np.gradient(h_hi, step)
    slope = np.degrees(np.arctan(np.hypot(gx, gy)))
    cls_hi = classify(rgb, h_hi, slope, bump, step)
    is_obj = np.isin(cls_hi, [CLASSES.index("tree"), CLASSES.index("building")])
    is_obj = ndi.binary_dilation(is_obj, iterations=2)
    h_clean = np.where(is_obj, ground_hi, h_hi)
    h_clean = np.where(is_obj, ndi.gaussian_filter(h_clean, 2.0), h_clean)

    # Area grid: every SUPER-th hi-res sample, after a blur the width of a sample (no aliasing of the mesh's facets).
    h_area = ndi.gaussian_filter(h_clean, SUPER / 2.5)[::SUPER, ::SUPER].astype(np.float32)

    # Lakes and ponds: water pieces that lie level. Their bed is dug under the surface (deepest in the middle, to
    # --lake-depth) and each becomes a water body at the surface's height; a river's sloping water is left to the streams.
    water_bodies = []
    wmask = ndi.binary_opening(cls_hi == CLASSES.index("water"), iterations=2)[::SUPER, ::SUPER]
    lbl_w, nw = ndi.label(wmask)
    for k in range(1, nw + 1):
        m = lbl_w == k
        if m.sum() * SPACING**2 < 30 or np.std(h_area[m]) > 0.3:
            continue
        level = float(np.median(h_area[m]))
        dist = ndi.distance_transform_edt(m) * SPACING
        bed = level - np.minimum(args.lake_depth, 0.15 + dist * 0.5)
        h_area = np.where(m, np.minimum(h_area, bed), h_area).astype(np.float32)
        jj, ii = np.unravel_index(np.argmax(np.where(m, dist, -1)), m.shape)
        rows, cols = np.nonzero(m)
        water_bodies.append(
            {"i": int(ii), "j": int(jj), "level": round(level, 3), "bounds": [int(max(cols.min() - 2, 0)), int(max(rows.min() - 2, 0)), int(min(cols.max() + 2, N - 1)), int(min(rows.max() + 2, N - 1))], "id": len(water_bodies) + 1}
        )
    rgb_area = np.stack([ndi.uniform_filter(rgb[..., k].astype(float), SUPER)[::SUPER, ::SUPER] for k in range(3)], -1)
    # Class per area sample: the most common class round it (a sample and a half each way: fewer specks).
    counts = np.stack(
        [ndi.uniform_filter((cls_hi == k).astype(float), 3 * SUPER)[::SUPER, ::SUPER] for k in range(len(CLASSES))], -1
    )
    cls_area = counts.argmax(-1).astype(np.uint8)

    # Paint.
    means = library_means(args.textures)
    if args.paint == "nearest":
        ids = list(means)
        m = np.array([means[i] for i in ids])
        d = ((rgb_area[..., None, :] - m[None, None]) ** 2).sum(-1)
        pick = d.argmin(-1)
        used = sorted(set(pick.ravel().tolist()))
        palette = [ids[i] for i in used]
        remap = np.zeros(len(ids), np.uint8)
        for k, i in enumerate(used):
            remap[i] = k
        materials = remap[pick]
    elif args.paint == "cluster":
        # Colour groups of the model's own picture (k-means in Lab), each painted with the library texture nearest in hue
        # (lightness counts for little: Meshy bakes its light in), steep groups with rock only.
        from skimage.color import rgb2lab
        from sklearn.cluster import KMeans

        lab = rgb2lab(rgb_area / 255.0).reshape(-1, 3)
        gy2, gx2 = np.gradient(h_area.astype(float), SPACING)
        sl = np.degrees(np.arctan(np.hypot(gx2, gy2))).ravel()
        km = KMeans(args.clusters, n_init=3, random_state=0).fit(lab[:: 7])
        lbl = km.predict(lab)
        lib = json.load(open(os.path.join(REPO, "src", "starter_textures.json")))["textures"]
        cat = {t["id"]: t["category"] for t in lib}
        ids = list(means)
        lab_lib = rgb2lab(np.array([means[i] for i in ids])[None] / 255.0)[0]
        w = np.array([0.35, 1.0, 1.0])
        pick = []
        for k in range(args.clusters):
            c = km.cluster_centers_[k]
            steep = np.median(sl[lbl == k]) > 40 if (lbl == k).any() else False
            d = (((lab_lib - c) * w) ** 2).sum(1)
            if steep:
                d = np.where([cat[i] == "Rock" for i in ids], d, np.inf)
            pick.append(ids[int(np.argmin(d))])
        palette = sorted(set(pick))
        materials = np.array([palette.index(pick[k]) for k in lbl], np.uint8).reshape(h_area.shape)
        json.dump({"centres_lab": km.cluster_centers_.round(1).tolist(), "textures": pick}, open(os.path.join(args.out, "clusters.json"), "w"))
    else:
        palette = sorted(set(CLASS_TEXTURE.values()))
        lut = np.array([palette.index(CLASS_TEXTURE[c]) for c in CLASSES], np.uint8)
        materials = lut[cls_area]

    # Trees: one tree every ~3.5 m inside each tree patch, on the cleaned ground.
    rng = np.random.default_rng(7)
    objects = []
    tree_mask = cls_hi == CLASSES.index("tree")
    ys, xs = np.nonzero(tree_mask)
    if len(ys):
        order = rng.permutation(len(ys))
        taken = []
        grid = {}
        cell = 3.5
        for k in order:
            x, y = xs[k] * step, ys[k] * step
            key = (int(x // cell), int(y // cell))
            if any(
                (x - tx) ** 2 + (y - ty) ** 2 < cell**2
                for dx in (-1, 0, 1)
                for dy in (-1, 0, 1)
                for tx, ty in grid.get((key[0] + dx, key[1] + dy), [])
            ):
                continue
            grid.setdefault(key, []).append((x, y))
            taken.append((x, y))
        for i, (x, y) in enumerate(taken, 1):
            mdl, app = TREES[rng.integers(len(TREES))]
            z = float(h_clean[int(round(y / step)), int(round(x / step))])
            objects.append(
                {
                    "bearing": round(float(rng.uniform(0, 6.283)), 4),
                    "scale": round(float(rng.uniform(0.85, 1.2)), 4),
                    "id": i,
                    "model": mdl,
                    "appearance": app,
                    "x": round(x, 3),
                    "y": round(y, 3),
                    "z": round(z, 3),
                }
            )

    # Buildings: listed, ground under them flattened (above), nothing placed.
    lbl, nb = ndi.label(cls_hi == CLASSES.index("building"))
    buildings = []
    for k, sl in enumerate(ndi.find_objects(lbl), 1):
        if sl is None:
            continue
        ys_, xs_ = sl
        area = float((lbl[sl] == k).sum() * step**2)
        buildings.append(
            {
                "x": round((xs_.start + xs_.stop) / 2 * step, 1),
                "y": round((ys_.start + ys_.stop) / 2 * step, 1),
                "w": round((xs_.stop - xs_.start) * step, 1),
                "d": round((ys_.stop - ys_.start) * step, 1),
                "footprint_m2": round(area, 1),
                "height_m": round(float(bump[sl][lbl[sl] == k].max()), 1),
            }
        )

    # Road and river centre lines (hi-res masks -> skeleton -> polylines in metres).
    feats = {"roads": [], "streams": []}
    for kind, cname, min_len, eps in (("roads", "road", 12.0, 1.0), ("streams", "water", 15.0, 1.5)):
        mask = cls_hi == CLASSES.index(cname)
        mask = ndi.binary_closing(mask, iterations=6 if cname == "water" else 3)
        mask = remove_small_objects(mask, int(20 / step**2))
        dist = ndi.distance_transform_edt(mask) * step
        for ln in longest_paths(mask, int(min_len / step)):
            pts = np.array([(c * step, r * step) for r, c in ln])
            length = float(np.hypot(*np.diff(pts, axis=0).T).sum())
            if length < min_len:
                continue
            width = float(np.clip(2 * np.median([dist[r, c] for r, c in ln]), 1.0, 30.0))
            simp = rdp(pts, eps)
            hs = [float(h_clean[int(round(y / step)), int(round(x / step))]) for x, y in simp]
            item = {"length": round(length, 1), "width": round(width, 2), "anchors": [{"x": round(float(x), 2), "y": round(float(y), 2), "h": round(h, 2)} for (x, y), h in zip(simp, hs)]}
            if kind == "streams":
                item["wet"] = wet_steps(pts, h_clean, step)
            feats[kind].append(item)
    feats["buildings"] = buildings

    # The area file.
    tpl = json.load(open(os.path.join(REPO, "docs", "assets", "showcase", "areas", "lsvale.json")))
    area = {k: tpl[k] for k in tpl}
    area.update(
        {
            "name": args.name,
            "tiles": args.tiles,
            "tilesY": args.tiles,
            "heights": base64.b64encode(h_area.astype("<f4").tobytes()).decode(),
            "materials": base64.b64encode(materials.astype(np.uint8).tobytes()).decode(),
            "blend": None,
            "chasm": None,
            "palette": palette,
            "water": water_bodies,
            "lights": [[0, 0]] * (args.tiles * args.tiles),
            "entrances": [],
            "objects": objects,
            "nextObjectId": len(objects) + 1,
            "ambience": [],
            "module": "glbspike",
            "things": [],
            "nextThingId": 1,
            "originals": {"removed": [], "moved": {}, "edited": {}},
            "created": secrets.token_hex(8),
            "underlay": None,
            "band": None,
            "curves": [],
            "nextCurveId": 1,
            "layers": [],
        }
    )
    area["settings"] = dict(tpl["settings"], tag=args.name)
    area["atmosphere"] = json.load(open(os.path.join(REPO, "docs", "assets", "showcase", "areas", "lsplains.json")))["atmosphere"]
    json.dump(area, open(os.path.join(args.out, args.name + ".json"), "w"))
    json.dump(feats, open(os.path.join(args.out, args.name + ".features.json"), "w"), indent=1)

    # Pictures and numbers.
    Image.fromarray(rgb[::-1]).save(os.path.join(args.out, "source_top.png"))
    cm = np.array([CLASS_COLOUR[c] for c in CLASSES], np.uint8)
    Image.fromarray(cm[cls_hi][::-1]).save(os.path.join(args.out, "classes.png"))
    hh = (h_area - h_area.min()) / max(1e-6, float(np.ptp(h_area)))
    Image.fromarray((hh * 255).astype(np.uint8)[::-1]).resize((R, R)).save(os.path.join(args.out, "heights.png"))
    Image.fromarray(np.clip(bump * 60, 0, 255).astype(np.uint8)[::-1]).save(os.path.join(args.out, "bumps.png"))
    stats = {
        "triangles": int(len(tris)),
        "model_bounds": [lo.tolist(), hi.tolist()],
        "metres_per_unit": mpu,
        "area_side_m": side,
        "relief_m": float(np.ptp(h_area)),
        "holes_share": holes,
        "classes_share": {c: round(float((cls_hi == k).mean()), 4) for k, c in enumerate(CLASSES)},
        "palette": palette,
        "trees": len(objects),
        "buildings": len(buildings),
        "roads": len(feats["roads"]),
        "streams": len(feats["streams"]),
        "lakes": len(water_bodies),
    }
    json.dump(stats, open(os.path.join(args.out, "stats.json"), "w"), indent=1)
    print(json.dumps(stats, indent=1))


if __name__ == "__main__":
    main()
