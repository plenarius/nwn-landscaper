# SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
# SPDX-License-Identifier: GPL-3.0-or-later
"""Read a GLB's one textured mesh and take its top surface onto a square grid, as a ray cast straight down from above would:
the highest hit at each grid point, its height, its colour from the base-colour texture, and its triangle's normal.

Spike code (research/glb-terrain): numpy, no renderer. A z-buffer over the triangles' footprints is the same answer as a ray cast
down per grid point, and fast in numpy. glTF is Y up; the grid is x east (+X), y north (-Z), as the Landscaper's.
"""

import io
import sys

import numpy as np
import pygltflib
from PIL import Image

Image.MAX_IMAGE_PIXELS = None


def _accessor(g, blob, idx):
    a = g.accessors[idx]
    bv = g.bufferViews[a.bufferView]
    comps = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a.type]
    dt = {5126: np.float32, 5125: np.uint32, 5123: np.uint16, 5121: np.uint8}[a.componentType]
    start = (bv.byteOffset or 0) + (a.byteOffset or 0)
    stride = bv.byteStride or comps * np.dtype(dt).itemsize
    if stride == comps * np.dtype(dt).itemsize:
        arr = np.frombuffer(blob, dt, a.count * comps, start).reshape(a.count, comps)
    else:
        raw = np.frombuffer(blob, np.uint8, stride * (a.count - 1) + comps * np.dtype(dt).itemsize, start)
        arr = np.lib.stride_tricks.as_strided(raw, (a.count, comps * np.dtype(dt).itemsize), (stride, 1)).copy().view(dt)
    return arr.astype(np.float64 if dt == np.float32 else np.int64)


def _image(g, blob, tex_index):
    if tex_index is None:
        return None
    im = g.images[g.textures[tex_index].source]
    bv = g.bufferViews[im.bufferView]
    return np.asarray(Image.open(io.BytesIO(blob[bv.byteOffset : bv.byteOffset + bv.byteLength])).convert("RGB"))


def _node_matrices(g):
    """World matrix of every node that holds a mesh (column-major glTF matrices, TRS or matrix)."""
    out = []

    def local(n):
        if n.matrix:
            return np.array(n.matrix, float).reshape(4, 4).T
        m = np.eye(4)
        if n.scale:
            m = np.diag([*n.scale, 1.0]) @ m
        if n.rotation:
            x, y, z, w = n.rotation
            r = np.array(
                [
                    [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                    [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                    [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
                ]
            )
            rr = np.eye(4)
            rr[:3, :3] = r
            m = rr @ m
        if n.translation:
            t = np.eye(4)
            t[:3, 3] = n.translation
            m = t @ m
        return m

    def walk(i, parent):
        n = g.nodes[i]
        w = parent @ local(n)
        if n.mesh is not None:
            out.append((n.mesh, w))
        for c in n.children or []:
            walk(c, w)

    scene = g.scenes[g.scene or 0]
    for i in scene.nodes:
        walk(i, np.eye(4))
    return out


def load(path):
    """Every triangle of the GLB in world space: positions (n,3,3) in x east / y north / z up, uvs (n,3,2), and the base-colour
    image of each (one material assumed for the spike: the first textured one)."""
    g = pygltflib.GLTF2().load(path)
    blob = g.binary_blob()
    tris, uvs, image = [], [], None
    for mesh_i, w in _node_matrices(g):
        for p in g.meshes[mesh_i].primitives:
            if p.mode not in (None, 4):
                continue
            pos = _accessor(g, blob, p.attributes.POSITION)
            pos = (np.c_[pos, np.ones(len(pos))] @ w.T)[:, :3]
            idx = _accessor(g, blob, p.indices).ravel() if p.indices is not None else np.arange(len(pos))
            uv = _accessor(g, blob, p.attributes.TEXCOORD_0) if p.attributes.TEXCOORD_0 is not None else np.zeros((len(pos), 2))
            if image is None and p.material is not None:
                pbr = g.materials[p.material].pbrMetallicRoughness
                if pbr and pbr.baseColorTexture:
                    image = _image(g, blob, pbr.baseColorTexture.index)
            # glTF Y up, -Z forward: east = x, north = -z, up = y.
            xyz = np.c_[pos[:, 0], -pos[:, 2], pos[:, 1]]
            tris.append(xyz[idx].reshape(-1, 3, 3))
            uvs.append(uv[idx].reshape(-1, 3, 2))
    return np.concatenate(tris), np.concatenate(uvs), image


def top_surface(tris, uvs, image, x0, y0, size, res, chunk=4_000_000):
    """Rasterise the triangles' footprints onto res x res points covering [x0, x0+size] x [y0, y0+size] (points on both edges,
    row 0 the south edge). Returns height (nan where nothing was hit), rgb (uint8), normal z of the hit triangle, and the hit
    triangle's index."""
    step = size / (res - 1)
    a, b, c = tris[:, 0], tris[:, 1], tris[:, 2]
    # Grid coordinates of the corners.
    ga = (a[:, :2] - [x0, y0]) / step
    gb = (b[:, :2] - [x0, y0]) / step
    gc = (c[:, :2] - [x0, y0]) / step
    lo = np.floor(np.minimum(np.minimum(ga, gb), gc)).astype(np.int64) + 1
    hi = np.floor(np.maximum(np.maximum(ga, gb), gc)).astype(np.int64)
    lo = np.clip(lo, 0, res - 1)
    hi = np.clip(hi, -1, res - 1)
    span = hi - lo + 1
    keep = (span[:, 0] > 0) & (span[:, 1] > 0)
    n = np.cross(b - a, c - a)
    nz = n[:, 2] / np.maximum(np.linalg.norm(n, axis=1), 1e-30)
    zbuf = np.full(res * res, -np.inf)
    win = np.full(res * res, -1, np.int64)
    wb = np.zeros((res * res, 2))
    ids = np.nonzero(keep)[0]
    sx, sy = span[ids, 0], span[ids, 1]
    maxs = int(max(sx.max(initial=0), sy.max(initial=0)))
    for dx in range(maxs):
        for dy in range(maxs):
            sel = ids[(sx > dx) & (sy > dy)]
            for s in range(0, len(sel), chunk):
                t = sel[s : s + chunk]
                px = lo[t, 0] + dx
                py = lo[t, 1] + dy
                p = np.c_[px, py].astype(float)
                v0 = gb[t] - ga[t]
                v1 = gc[t] - ga[t]
                v2 = p - ga[t]
                den = v0[:, 0] * v1[:, 1] - v1[:, 0] * v0[:, 1]
                ok = np.abs(den) > 1e-18
                den = np.where(ok, den, 1)
                l1 = (v2[:, 0] * v1[:, 1] - v1[:, 0] * v2[:, 1]) / den
                l2 = (v0[:, 0] * v2[:, 1] - v2[:, 0] * v0[:, 1]) / den
                l0 = 1 - l1 - l2
                eps = -1e-9
                inside = ok & (l0 >= eps) & (l1 >= eps) & (l2 >= eps)
                t, px, py, l0, l1, l2 = t[inside], px[inside], py[inside], l0[inside], l1[inside], l2[inside]
                if len(t) == 0:
                    continue
                z = l0 * a[t, 2] + l1 * b[t, 2] + l2 * c[t, 2]
                cell = py * res + px
                order = np.lexsort((z, cell))
                cell, z, t, l1, l2 = cell[order], z[order], t[order], l1[order], l2[order]
                last = np.r_[cell[1:] != cell[:-1], True]
                cell, z, t, l1, l2 = cell[last], z[last], t[last], l1[last], l2[last]
                better = z > zbuf[cell]
                cell = cell[better]
                zbuf[cell] = z[better]
                win[cell] = t[better]
                wb[cell] = np.c_[l1[better], l2[better]]
    hit = win >= 0
    height = np.where(hit, zbuf, np.nan).reshape(res, res)
    rgb = np.zeros((res * res, 3), np.uint8)
    normal_z = np.full(res * res, np.nan)
    if hit.any():
        t = win[hit]
        l1, l2 = wb[hit, 0], wb[hit, 1]
        uv = (1 - l1 - l2)[:, None] * uvs[t, 0] + l1[:, None] * uvs[t, 1] + l2[:, None] * uvs[t, 2]
        if image is not None:
            h, w = image.shape[:2]
            u = np.mod(uv[:, 0], 1.0) * (w - 1)
            v = np.mod(uv[:, 1], 1.0) * (h - 1)  # glTF uv: v down from the image's top row
            rgb[hit] = _bilinear(image, u, v)
        normal_z[hit] = nz[t]
    return height, rgb.reshape(res, res, 3), normal_z.reshape(res, res), win.reshape(res, res)


def _bilinear(img, u, v):
    h, w = img.shape[:2]
    u0 = np.floor(u).astype(int)
    v0 = np.floor(v).astype(int)
    u1 = np.minimum(u0 + 1, w - 1)
    v1 = np.minimum(v0 + 1, h - 1)
    fu = (u - u0)[:, None]
    fv = (v - v0)[:, None]
    f = img.astype(float)
    out = (f[v0, u0] * (1 - fu) + f[v0, u1] * fu) * (1 - fv) + (f[v1, u0] * (1 - fu) + f[v1, u1] * fu) * fv
    return np.clip(out + 0.5, 0, 255).astype(np.uint8)


if __name__ == "__main__":
    tris, uvs, image = load(sys.argv[1])
    print(len(tris), "triangles; bounds", tris.reshape(-1, 3).min(0), tris.reshape(-1, 3).max(0))
