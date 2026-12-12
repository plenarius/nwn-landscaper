# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
"""The round-trip stand-in: a Landscaper area file made into a diorama GLB as Meshy would give one (one mesh, one baked colour
texture with the light in it, cut-away earth sides and a base, trees as lumps in the same mesh, water as a flat surface, no
scale: fitted into 2 units, Y up), so glb_to_area.py's answer can be checked against the area it came from.

    python area_to_glb.py AREA.json TEXTURE_DIR OUT.glb [--px 2048]
"""

import argparse
import base64
import io
import json

import numpy as np
import pygltflib
from PIL import Image
from scipy import ndimage as ndi

SPACING = 0.625


def water_mask(h, bodies):
    ny, nx = h.shape
    wet = np.zeros_like(h, bool)
    level = np.full(h.shape, -np.inf)
    for b in bodies:
        i0, j0, i1, j1 = b.get("bounds") or [0, 0, nx - 1, ny - 1]
        i0, j0 = max(i0, 0), max(j0, 0)
        i1, j1 = min(i1, nx - 1), min(j1, ny - 1)
        sub = h[j0 : j1 + 1, i0 : i1 + 1] < b["level"]
        lbl, _ = ndi.label(sub)
        si, sj = int(b["i"]) - i0, int(b["j"]) - j0
        if not (0 <= sj < sub.shape[0] and 0 <= si < sub.shape[1]) or lbl[sj, si] == 0:
            continue
        m = lbl == lbl[sj, si]
        wet[j0 : j1 + 1, i0 : i1 + 1] |= m
        lv = level[j0 : j1 + 1, i0 : i1 + 1]
        lv[m] = np.maximum(lv[m], b["level"])
    return wet, level


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("area")
    ap.add_argument("textures")
    ap.add_argument("out")
    ap.add_argument("--px", type=int, default=2048)
    args = ap.parse_args()
    a = json.load(open(args.area))
    nx, ny = a["tiles"] * 16 + 1, a["tilesY"] * 16 + 1
    h = np.frombuffer(base64.b64decode(a["heights"]), "<f4").reshape(ny, nx).astype(float)
    mat = np.frombuffer(base64.b64decode(a["materials"]), np.uint8).reshape(ny, nx)
    pal = a["palette"]
    sx, sy = (nx - 1) * SPACING, (ny - 1) * SPACING
    wet, level = water_mask(h, a.get("water") or [])

    # The baked colour: each library texture tiled at 4 m a repeat, the nearest sample's texture per pixel, lit from the
    # north-west as Meshy's bakes are, water a flat green-blue.
    P = args.px
    xs = (np.arange(P) + 0.5) / P * sx
    ys = (1 - (np.arange(P) + 0.5) / P) * sy  # image row 0 is north
    X, Y = np.meshgrid(xs, ys)
    ii = np.clip(np.round(X / SPACING).astype(int), 0, nx - 1)
    jj = np.clip(np.round(Y / SPACING).astype(int), 0, ny - 1)
    img = np.zeros((P, P, 3))
    rep = P / sx * 4.0  # pixels a 4 m repeat
    for k, tid in enumerate(pal):
        sel = mat[jj, ii] == k
        if not sel.any():
            continue
        t = np.asarray(Image.open(f"{args.textures}/{tid}.png").convert("RGB")).astype(float)
        tu = (np.mod(X[sel], 4.0) / 4.0 * (t.shape[1] - 1)).astype(int)
        tv = (np.mod(Y[sel], 4.0) / 4.0 * (t.shape[0] - 1)).astype(int)
        img[sel] = t[tv, tu]
    gy, gx = np.gradient(h, SPACING)
    n = np.dstack([-gx, -gy, np.ones_like(h)])
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    light = np.array([-0.5, 0.5, 0.7])
    light /= np.linalg.norm(light)
    shade = np.clip(0.55 + 0.6 * (n @ light), 0.4, 1.2)
    img *= shade[jj, ii][..., None]
    w = wet[jj, ii]
    img[w] = img[w] * 0.25 + np.array([70, 110, 120]) * 0.75
    img = np.clip(img, 0, 255).astype(np.uint8)

    verts, uvs, faces = [], [], []

    def add(v, uv, f):
        base = sum(len(x) for x in verts)
        verts.append(np.asarray(v, float))
        uvs.append(np.asarray(uv, float))
        faces.append(np.asarray(f, np.int64) + base)

    # Top: the ground, water standing at its level.
    top = np.where(wet, np.maximum(h, level), h)
    I, J = np.meshgrid(np.arange(nx), np.arange(ny))
    v = np.c_[I.ravel() * SPACING, J.ravel() * SPACING, top.ravel()]
    uv = np.c_[I.ravel() / (nx - 1), 1 - J.ravel() / (ny - 1)]
    q = (J[:-1, :-1] * nx + I[:-1, :-1]).ravel()
    f = np.r_[np.c_[q, q + 1, q + nx + 1], np.c_[q, q + nx + 1, q + nx]]
    add(v, uv, f)
    # Trees: a lump (an eight-sided cone) for each tree, in the texture's darkest green corner.
    rng = np.random.default_rng(3)
    tree_uv = (0.0005, 0.9995)  # a pixel we paint dark green
    img[-2:, :2] = (45, 70, 35)
    ntrees = 0
    for o in a.get("objects", []):
        if "tree" not in o["model"].lower():
            continue
        ntrees += 1
        r = rng.uniform(1.8, 2.8) * o.get("scale", 1)
        ht = rng.uniform(4, 7) * o.get("scale", 1)
        z0 = o["z"]
        ring = [(o["x"] + r * np.cos(t), o["y"] + r * np.sin(t), z0 + 1.0) for t in np.linspace(0, 2 * np.pi, 9)[:-1]]
        add(ring + [(o["x"], o["y"], z0 + ht)], [tree_uv] * 9, [(k, (k + 1) % 8, 8) for k in range(8)])
    # Sides and base: cut-away earth, a brown corner of the texture.
    img[-2:, 2:4] = (95, 70, 50)
    earth = (3 / P, 0.9995)
    bottom = h.min() - 8
    edges = [
        [(i, 0) for i in range(nx)],
        [(nx - 1, j) for j in range(ny)],
        [(i, ny - 1) for i in range(nx - 1, -1, -1)],
        [(0, j) for j in range(ny - 1, -1, -1)],
    ]
    for e in edges:
        vv = []
        for i, j in e:
            vv.append((i * SPACING, j * SPACING, top[j, i]))
            vv.append((i * SPACING, j * SPACING, bottom))
        ff = []
        for k in range(len(e) - 1):
            a0, b0, a1, b1 = 2 * k, 2 * k + 1, 2 * k + 2, 2 * k + 3
            ff += [(a0, b0, a1), (a1, b0, b1)]
        add(vv, [earth] * len(vv), ff)
    add([(0, 0, bottom), (sx, 0, bottom), (sx, sy, bottom), (0, sy, bottom)], [earth] * 4, [(0, 2, 1), (0, 3, 2)])

    V = np.concatenate(verts)
    UV = np.concatenate(uvs)
    F = np.concatenate(faces)
    # No scale: centre it and fit its footprint into 2 units, Y up (x east, -z north).
    c = np.array([sx / 2, sy / 2, h.min()])
    s = 2.0 / max(sx, sy)
    V = (V - c) * s
    G = np.c_[V[:, 0], V[:, 2], -V[:, 1]].astype(np.float32)
    UV = UV.astype(np.float32)
    F = F.astype(np.uint32)

    buf = io.BytesIO()
    Image.fromarray(img).save(buf, "PNG")
    png = buf.getvalue()
    blobs = [G.tobytes(), UV.tobytes(), F.tobytes(), png]
    offs = np.cumsum([0] + [len(b) + (-len(b)) % 4 for b in blobs])
    data = b"".join(b + b"\0" * ((-len(b)) % 4) for b in blobs)
    g = pygltflib.GLTF2(
        scenes=[pygltflib.Scene(nodes=[0])],
        nodes=[pygltflib.Node(mesh=0)],
        meshes=[pygltflib.Mesh(primitives=[pygltflib.Primitive(attributes=pygltflib.Attributes(POSITION=0, TEXCOORD_0=1), indices=2, material=0)])],
        materials=[pygltflib.Material(pbrMetallicRoughness=pygltflib.PbrMetallicRoughness(baseColorTexture=pygltflib.TextureInfo(index=0), metallicFactor=0, roughnessFactor=1), doubleSided=True)],
        textures=[pygltflib.Texture(source=0, sampler=0)],
        samplers=[pygltflib.Sampler()],
        images=[pygltflib.Image(bufferView=3, mimeType="image/png")],
        buffers=[pygltflib.Buffer(byteLength=len(data))],
        bufferViews=[pygltflib.BufferView(buffer=0, byteOffset=int(offs[k]), byteLength=len(blobs[k])) for k in range(4)],
        accessors=[
            pygltflib.Accessor(bufferView=0, componentType=5126, count=len(G), type="VEC3", min=G.min(0).tolist(), max=G.max(0).tolist()),
            pygltflib.Accessor(bufferView=1, componentType=5126, count=len(UV), type="VEC2"),
            pygltflib.Accessor(bufferView=2, componentType=5125, count=F.size, type="SCALAR"),
        ],
    )
    g.set_binary_blob(data)
    g.save_binary(args.out)
    Image.fromarray(img).save(args.out.replace(".glb", "_texture.png"))
    print(f"{len(G)} vertices, {len(F)} triangles, {ntrees} trees as lumps, {int(wet.sum())} wet samples")


if __name__ == "__main__":
    main()
